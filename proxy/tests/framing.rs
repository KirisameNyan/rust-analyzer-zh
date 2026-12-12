use std::io::{self, Cursor, Read};

use ra_zh_proxy::{
    forward_client_to_server, forward_server_to_client, read_frame, write_frame, Frame, Rewriter,
};

struct Chunked {
    data: Vec<u8>,
    pos: usize,
    chunk: usize,
}

impl Read for Chunked {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.data.len() {
            return Ok(0);
        }
        let n = buf.len().min(self.chunk).min(self.data.len() - self.pos);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

fn read_all(data: &[u8], chunk: usize) -> Vec<Frame> {
    let mut reader = Chunked {
        data: data.to_vec(),
        pos: 0,
        chunk,
    };
    let mut frames = Vec::new();
    while let Some(frame) = read_frame(&mut reader).expect("read_frame") {
        frames.push(frame);
    }
    frames
}

fn write_all_frames(frames: &[Frame]) -> Vec<u8> {
    let mut out = Vec::new();
    for frame in frames {
        write_frame(&mut out, frame).expect("write_frame");
    }
    out
}

#[test]
fn single_frame_roundtrip_is_byte_identical() {
    let original = framed(br#"{"jsonrpc":"2.0","id":1,"result":null}"#);
    let frames = read_all(&original, 4096);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].content_length(), Some(frames[0].body.len()));
    assert_eq!(write_all_frames(&frames), original);
}

#[test]
fn many_frames_in_one_read_block() {
    let a = framed(br#"{"a":1}"#);
    let b = framed(br#"{"b":{"deep":[1,2,3]}}"#);
    let c = framed(b"");
    let mut stream = Vec::new();
    stream.extend_from_slice(&a);
    stream.extend_from_slice(&b);
    stream.extend_from_slice(&c);

    let frames = read_all(&stream, stream.len());
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].body, br#"{"a":1}"#);
    assert_eq!(frames[1].body, br#"{"b":{"deep":[1,2,3]}}"#);
    assert_eq!(frames[2].body, b"");
    assert_eq!(write_all_frames(&frames), stream);
}

#[test]
fn one_frame_split_across_read_blocks() {
    let stream = framed(b"{\"m\":\"\xe8\xaf\x8a\xe6\x96\xad\"}");
    for chunk in [1, 2, 3, 7, 13, 64] {
        let frames = read_all(&stream, chunk);
        assert_eq!(frames.len(), 1, "chunk size {chunk}");
        assert_eq!(frames[0].body, b"{\"m\":\"\xe8\xaf\x8a\xe6\x96\xad\"}");
        assert_eq!(write_all_frames(&frames), stream, "chunk size {chunk}");
    }
}

#[test]
fn header_without_content_length_is_not_swallowed() {
    let stream = b"X-Weird: 1\r\n\r\n".to_vec();
    let frames = read_all(&stream, 4096);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].content_length(), None);
    assert_eq!(write_all_frames(&frames), stream);
}

#[test]
fn truncated_body_at_eof_keeps_partial_bytes() {
    let stream = b"Content-Length: 10\r\n\r\nabc".to_vec();
    let frames = read_all(&stream, 4096);
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].body, b"abc");
}

#[test]
fn rebuilt_header_updates_only_content_length() {
    let original = b"Content-Length: 2\r\nX-Foo: bar\r\nContent-Type: application/vscode-jsonrpc\r\n\r\n{}".to_vec();
    let mut frames = read_all(&original, 4096);
    let rewritten = frames.remove(0).with_body(b"hello".to_vec());
    let bytes = write_all_frames(&[rewritten]);
    assert!(bytes.starts_with(b"Content-Length: 5\r\nX-Foo: bar\r\n"));
    assert!(bytes.ends_with(b"\r\n\r\nhello"));
    assert!(String::from_utf8_lossy(&bytes).contains("Content-Type: application/vscode-jsonrpc"));
}

#[test]
fn malformed_json_body_is_forwarded_untouched() {
    let mut stream = framed(b"this is not json {{{");
    stream.extend_from_slice(&framed(b"\xff\xfe\x00binary"));
    let mut out = Vec::new();
    forward_server_to_client(Cursor::new(stream.clone()), &mut out, &Rewriter::passthrough())
        .expect("pump");
    assert_eq!(out, stream);
}

#[test]
fn unknown_method_and_garbage_frames_survive_the_pumps() {
    let mut stream = framed(br#"{"jsonrpc":"2.0","method":"$/progress","params":{"token":1}}"#);
    stream.extend_from_slice(b"Content-Length: not-a-number\r\n\r\n{}");
    stream.extend_from_slice(&framed(br#"{"jsonrpc":"2.0","id":9,"error":{"code":-1,"message":"x"}}"#));

    let mut out = Vec::new();
    forward_server_to_client(Cursor::new(stream.clone()), &mut out, &Rewriter::passthrough())
        .expect("pump");
    assert_eq!(out, stream);

    let mut upstream = Vec::new();
    let mut client = framed(br#"{"jsonrpc":"2.0","method":"textDocument/codeAction","id":3}"#);
    client.extend_from_slice(&framed(b"garbage"));
    let mut seen = Vec::new();
    forward_client_to_server(
        Cursor::new(client.clone()),
        &mut seen,
        &Rewriter::passthrough(),
    )
    .expect("pump");
    assert_eq!(seen, client);
    forward_server_to_client(Cursor::new(client), &mut upstream, &Rewriter::passthrough())
        .expect("pump");
    assert_eq!(upstream, seen);
}
