//! §11: every line of a multi-line diagnostic `message` is matched on its own;
//! hits are replaced, misses and all line separators are kept byte for byte.

use std::io::Cursor;

use ra_zh_proxy::{forward_server_to_client, read_frame, translate_message, Catalog, Rewriter};

const CATALOG: &str = r#"{
  "version": 1,
  "diagnostic": [
    { "id": "private-field", "pattern": "^field `(?<a>[^`]+)` of struct `(?<b>[^`]+)` is private$",
      "zh": "结构体 `${b}` 的字段 `${a}` 是私有的" },
    { "id": "label-private-field-bare", "pattern": "^private field$", "zh": "私有字段" },
    { "id": "unresolved-import", "pattern": "^unresolved import `(?<a>[^`]+)`$",
      "zh": "无法解析导入 `${a}`" },
    { "id": "label-mutable-borrow-occurs-here", "pattern": "^mutable borrow occurs here$",
      "zh": "此处发生可变借用" },
    { "id": "label-immutable-borrow-later-used-here", "pattern": "^immutable borrow later used here$",
      "zh": "不可变借用在此处之后仍被使用" }
  ],
  "codeAction": []
}"#;

fn catalog() -> Catalog {
    Catalog::from_value(&serde_json::from_str(CATALOG).expect("fixture json")).expect("fixture")
}

/// §11 at rule level: the whole message in, the whole message out.
fn per_line(message: &str) -> Option<String> {
    translate_message(&catalog().diagnostic, message)
}

fn framed(body: &str) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

fn diag_frame(message: &str) -> Vec<u8> {
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": "file:///a.rs", "diagnostics": [{
            "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 3}},
            "message": message,
        }]},
    });
    framed(&serde_json::to_string(&body).expect("json"))
}

fn run(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let rewriter = Rewriter::new(Some(catalog()), None);
    forward_server_to_client(Cursor::new(input.to_vec()), &mut out, &rewriter).expect("pump");
    out
}

#[test]
fn middle_line_hits_while_first_and_last_miss() {
    let message = "duplicate definitions with name `foo`\nprivate field\nsecond definition here";
    assert_eq!(
        per_line(message).expect("the middle line hits"),
        "duplicate definitions with name `foo`\n私有字段\nsecond definition here"
    );
}

#[test]
fn first_and_last_lines_both_hit() {
    let message = "unresolved import `std::foo`\nnote: not translated\nprivate field";
    assert_eq!(
        per_line(message).expect("first and last line hit"),
        "无法解析导入 `std::foo`\nnote: not translated\n私有字段"
    );
}

#[test]
fn every_line_of_a_three_label_message_hits() {
    let message = "field `hidden` of struct `Inner` is private\nprivate field\nmutable borrow occurs here";
    assert_eq!(
        per_line(message).expect("all three lines hit"),
        "结构体 `Inner` 的字段 `hidden` 是私有的\n私有字段\n此处发生可变借用"
    );
}

#[test]
fn a_message_ending_in_a_newline_keeps_its_empty_tail_line() {
    let message = "private field\n";
    let got = per_line(message).expect("hit");
    assert_eq!(got, "私有字段\n");
    assert_eq!(got.split('\n').count(), message.split('\n').count());
    assert!(got.ends_with('\n'));
    assert_eq!(got.matches('\n').count(), 1, "no separator added or lost");

    // Two trailing newlines keep both, so the empty tail lines stay empty.
    assert_eq!(per_line("private field\n\n").expect("hit"), "私有字段\n\n");
}

#[test]
fn crlf_multiline_keeps_every_carriage_return() {
    let message = "private field\r\nplain middle\r\nmutable borrow occurs here\r\n";
    let got = per_line(message).expect("hit");
    assert_eq!(got, "私有字段\r\nplain middle\r\n此处发生可变借用\r\n");
    assert!(
        !got.replace("\r\n", "").contains('\n'),
        "every LF must still be part of a CRLF: {got:?}"
    );
    assert_eq!(got.matches('\n').count(), 3);
}

#[test]
fn empty_and_cr_only_lines_are_skipped_but_preserved() {
    assert_eq!(
        per_line("private field\n\n\nmutable borrow occurs here").expect("hit"),
        "私有字段\n\n\n此处发生可变借用"
    );
    // An empty leading line is skipped, so a later line may still hit.
    assert_eq!(
        per_line("\nprivate field").expect("second line hits"),
        "\n私有字段"
    );
    // A line that is nothing but `\r` is an empty line under CRLF.
    assert_eq!(
        per_line("private field\r\n\r\nplain").expect("hit"),
        "私有字段\r\n\r\nplain"
    );
    // Nothing but empty lines: no line hits.
    assert_eq!(per_line("\n\n"), None);
    assert_eq!(per_line("\n\r\n"), None);
    assert_eq!(per_line(""), None);
}

#[test]
fn a_message_whose_lines_all_miss_relays_the_frame_byte_for_byte() {
    let input = diag_frame("duplicate definitions with name `foo`\nfirst definition\nsecond definition here");
    assert_eq!(run(&input), input, "a miss must relay the original bytes");
    assert_eq!(per_line("duplicate definitions with name `foo`\nfirst definition"), None);
}

#[test]
fn translating_an_already_translated_message_is_a_no_op() {
    let message = "field `hidden` of struct `Inner` is private\r\nprivate field\r\nplain tail\n";
    let first = per_line(message).expect("hit");
    assert_eq!(
        first,
        "结构体 `Inner` 的字段 `hidden` 是私有的\r\n私有字段\r\nplain tail\n"
    );
    assert_eq!(per_line(&first), None, "the Chinese text must match no rule");
    // A single untouched line likewise stays untouched on a second pass.
    assert_eq!(per_line("private field"), Some("私有字段".to_string()));
    assert_eq!(per_line("私有字段"), None);
}

#[test]
fn frame_level_every_hit_line_is_rewritten_in_place() {
    let message = "unresolved import `std::foo`\nprivate field";
    let output = run(&diag_frame(message));
    let mut reader = Cursor::new(output);
    let frame = read_frame(&mut reader).expect("frame").expect("one frame");
    let v: serde_json::Value = serde_json::from_slice(&frame.body).expect("json");
    assert_eq!(
        v["params"]["diagnostics"][0]["message"].as_str(),
        Some("无法解析导入 `std::foo`\n私有字段")
    );
}
