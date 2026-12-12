use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ra_zh_proxy::{
    forward_client_to_server, forward_server_to_client, read_frame, Catalog, Rewriter, UnknownLog,
};

const CATALOG: &str = r#"{
  "version": 1,
  "diagnostic": [
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`", "note": "E0308" },
    { "id": "unresolved-import", "pattern": "^unresolved import `(?<a>[^`]+)`$",
      "zh": "无法解析导入 `${a}`" }
  ],
  "codeAction": [
    { "id": "replace-with", "pattern": "^Replace `(?<a>[^`]+)` with `(?<b>[^`]+)`$",
      "zh": "用 `${b}` 替换 `${a}`" }
  ]
}"#;

fn catalog() -> Catalog {
    Catalog::from_value(&serde_json::from_str(CATALOG).expect("fixture json")).expect("fixture")
}

fn framed(body: &str) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "ra-zh-proxy-test-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn run_server_stream(input: &[u8], rewriter: &Rewriter) -> Vec<u8> {
    let mut out = Vec::new();
    forward_server_to_client(Cursor::new(input.to_vec()), &mut out, rewriter).expect("pump");
    out
}

fn bodies(output: &[u8]) -> Vec<String> {
    let mut reader = Cursor::new(output.to_vec());
    let mut out = Vec::new();
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        out.push(String::from_utf8(frame.body).expect("utf8 body"));
    }
    out
}

#[test]
fn publish_diagnostics_message_is_translated() {
    let input = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"severity":1,"message":"expected `u32`, found `String`","code":"E0308"}]}}"#,
    );
    let output = run_server_stream(&input, &Rewriter::new(Some(catalog()), None));
    let got = bodies(&output);
    assert_eq!(got.len(), 1);
    assert!(
        got[0].contains("类型不匹配：期望 `u32`，实际是 `String`"),
        "{}",
        got[0]
    );
    assert!(got[0].contains(r#""code":"E0308""#));
    assert!(!got[0].contains("expected `u32`"));
}

#[test]
fn non_matching_message_is_forwarded_byte_for_byte() {
    let input = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"message":"duplicate definitions with name `foo`","severity":1}]}}"#,
    );
    let output = run_server_stream(&input, &Rewriter::new(Some(catalog()), None));
    assert_eq!(output, input);
}

#[test]
fn partially_matching_diagnostics_reserialize_only_the_frame() {
    let first = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"message":"unresolved import `std::foo`"}]}}"#,
    );
    let second = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///b.rs","diagnostics":[]}}"#,
    );
    let mut input = first.clone();
    input.extend_from_slice(&second);

    let output = run_server_stream(&input, &Rewriter::new(Some(catalog()), None));
    assert!(String::from_utf8_lossy(&output).contains("无法解析导入 `std::foo`"));
    assert!(
        output.ends_with(&second),
        "the untouched frame must be byte-identical"
    );
}

#[test]
fn show_message_is_translated_only_on_a_hit() {
    let hit = framed(
        r#"{"jsonrpc":"2.0","method":"window/showMessage","params":{"type":1,"message":"unresolved import `x`"}}"#,
    );
    let miss = framed(
        r#"{"jsonrpc":"2.0","method":"window/showMessage","params":{"type":3,"message":"Loading proc-macro server"}}"#,
    );
    let output = run_server_stream(&hit, &Rewriter::new(Some(catalog()), None));
    assert!(String::from_utf8_lossy(&output).contains("无法解析导入 `x`"));
    let untouched = run_server_stream(&miss, &Rewriter::new(Some(catalog()), None));
    assert_eq!(untouched, miss);
}

#[test]
fn code_action_titles_are_translated_only_for_tracked_ids() {
    let client_request = framed(
        r#"{"jsonrpc":"2.0","id":7,"method":"textDocument/codeAction","params":{"textDocument":{"uri":"file:///a.rs"},"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"context":{"diagnostics":[]}}}"#,
    );
    let response = framed(
        r#"{"jsonrpc":"2.0","id":7,"result":[{"title":"Replace `let x: u32` with `let x: i32`","kind":"quickfix","edit":{"changes":{}}},{"title":"Unrelated command","kind":"refactor","command":{"title":"Unrelated command","command":"x"}}]}"#,
    );

    let rewriter = Rewriter::new(Some(catalog()), None);
    let mut forwarded = Vec::new();
    forward_client_to_server(Cursor::new(client_request.clone()), &mut forwarded, &rewriter)
        .expect("pump");
    assert_eq!(forwarded, client_request, "client side is never rewritten");

    let output = run_server_stream(&response, &rewriter);
    let got = bodies(&output);
    assert!(got[0].contains("用 `let x: i32` 替换 `let x: u32`"), "{}", got[0]);
    assert!(got[0].contains(r#""title":"Unrelated command""#));

    // The id is consumed: an identical response arriving later is untouched.
    let again = run_server_stream(&response, &rewriter);
    assert_eq!(again, response);
}

#[test]
fn untracked_code_action_response_is_untouched() {
    let response = framed(
        r#"{"jsonrpc":"2.0","id":42,"result":[{"title":"Replace `a` with `b`","kind":"quickfix"}]}"#,
    );
    let output = run_server_stream(&response, &Rewriter::new(Some(catalog()), None));
    assert_eq!(output, response);
}

#[test]
fn disable_mode_is_pure_passthrough() {
    let input = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":2},"end":{"line":1,"character":5}},"message":"expected `u32`, found `String`"}]}}"#,
    );
    // `RA_ZH_DISABLE=1` builds exactly this rewriter: no catalog, no log.
    let output = run_server_stream(&input, &Rewriter::passthrough());
    assert_eq!(output, input);
}

#[test]
fn broken_catalog_is_rejected_but_a_bad_rule_only_warns() {
    let dir = temp_dir("catalog");
    let broken = dir.join("broken.json");
    std::fs::write(&broken, b"{ not json").expect("write");
    assert!(Catalog::load(&broken).is_err());

    let wrong_type = dir.join("wrong-type.json");
    std::fs::write(&wrong_type, br#"{"version":1,"diagnostic":"nope"}"#).expect("write");
    assert!(Catalog::load(&wrong_type).is_err());

    let partial = dir.join("partial.json");
    std::fs::write(
        &partial,
        r#"{"version":1,"diagnostic":[{"id":"bad","pattern":"(","zh":"坏的"},{"id":"ok","pattern":"^boom$","zh":"炸了"}],"codeAction":[]}"#
            .as_bytes(),
    )
    .expect("write");
    let catalog = Catalog::load(&partial).expect("loadable");
    assert_eq!(catalog.warnings.len(), 1);
    assert_eq!(catalog.diagnostic.len(), 1);
    assert_eq!(catalog.code_action.len(), 0);
}

#[test]
fn unknown_log_appends_jsonl_and_dedups_by_content_hash() {
    let dir = temp_dir("unknown-log");
    let log = dir.join("unknown.jsonl");
    let mut input = framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"duplicate definitions with name `foo`"}]}}"#,
    );
    input.extend_from_slice(&framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"duplicate definitions with name `foo`"}]}}"#,
    ));
    input.extend_from_slice(&framed(
        r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"mismatched closing delimiter"}]}}"#,
    ));

    let rewriter = Rewriter::new(Some(catalog()), Some(UnknownLog::open(log.clone())));
    let output = run_server_stream(&input, &rewriter);
    assert_eq!(output, input, "unknown messages are not rewritten");

    let text = std::fs::read_to_string(&log).expect("log exists");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    for line in &lines {
        let v: serde_json::Value = serde_json::from_str(line).expect("jsonl");
        assert_eq!(v["kind"], "diagnostic");
        assert!(v["hash"].as_str().map(|h| h.len() == 16).unwrap_or(false));
        assert!(v["text"].as_str().is_some());
    }

    // A fresh process preloads the hashes and writes nothing new.
    let rewriter = Rewriter::new(Some(catalog()), Some(UnknownLog::open(log.clone())));
    run_server_stream(&input, &rewriter);
    let again = std::fs::read_to_string(&log).expect("log exists");
    assert_eq!(again, text);
}

#[test]
fn code_action_misses_are_logged_too() {
    let dir = temp_dir("unknown-codeaction");
    let log = dir.join("unknown.jsonl");
    let request = framed(r#"{"jsonrpc":"2.0","id":"ca-1","method":"textDocument/codeAction","params":{}}"#);
    let response = framed(
        r#"{"jsonrpc":"2.0","id":"ca-1","result":[{"title":"Add `mut` to `x`","kind":"quickfix"}]}"#,
    );
    let rewriter = Rewriter::new(Some(catalog()), Some(UnknownLog::open(log.clone())));
    let mut forwarded = Vec::new();
    forward_client_to_server(Cursor::new(request), &mut forwarded, &rewriter).expect("pump");
    let output = run_server_stream(&response, &rewriter);
    assert_eq!(output, response);
    let text = std::fs::read_to_string(&log).expect("log exists");
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains("codeAction"));
}
