//! §9 multi-line diagnostic messages: rules match the first line only, the rest
//! of the message is preserved byte for byte.

use std::io::Cursor;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use ra_zh_proxy::errcodes::ErrorNotes;
use ra_zh_proxy::{forward_server_to_client, read_frame, Catalog, Rewriter};

const PROXY: &str = env!("CARGO_BIN_EXE_ra-zh-proxy");
const FAKE_SERVER: &str = env!("CARGO_BIN_EXE_fake-server");

const CATALOG: &str = r#"{
  "version": 1,
  "diagnostic": [
    { "id": "private-field", "pattern": "^field `(?<a>[^`]+)` of struct `(?<b>[^`]+)` is private$",
      "zh": "结构体 `${b}` 的字段 `${a}` 是私有的" },
    { "id": "unused-variable-named", "pattern": "^unused variable: `(?<a>[^`]+)`$",
      "zh": "未使用的变量：`${a}`" },
    { "id": "variable-does-not-need-mut", "pattern": "^variable does not need to be mutable$",
      "zh": "变量不需要 `mut`" },
    { "id": "borrow-mutable-while-immutable", "pattern": "^cannot borrow `(?<a>[^`]+)` as mutable because it is also borrowed as immutable$",
      "zh": "无法可变借用 `${a}`，因为它同时也被不可变借用" },
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`" },
    { "id": "unresolved-import", "pattern": "^unresolved import `(?<a>[^`]+)`$",
      "zh": "无法解析导入 `${a}`" }
  ],
  "codeAction": []
}"#;

const NOTES: &str = r#"{
  "version": 1,
  "codes": {
    "E0308": { "title": "类型不匹配", "explanation": "表达式的类型与期望的类型不一致。" }
  }
}"#;

const E0308_TEXT: &str = "类型不匹配：表达式的类型与期望的类型不一致。（E0308）";

fn catalog() -> Catalog {
    Catalog::from_value(&serde_json::from_str(CATALOG).expect("fixture json")).expect("fixture")
}

fn notes() -> ErrorNotes {
    ErrorNotes::from_value(&serde_json::from_str(NOTES).expect("fixture json")).expect("fixture")
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// One `publishDiagnostics` frame carrying a single diagnostic, JSON-encoded so
/// that a real newline in `message` travels as the two bytes `\n`.
fn diag_frame(message: &str, code: Option<&str>) -> Vec<u8> {
    let mut diagnostic = serde_json::json!({
        "range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 5}},
        "severity": 1,
        "message": message,
    });
    if let Some(code) = code {
        diagnostic["code"] = serde_json::Value::String(code.to_string());
    }
    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": "file:///a.rs", "diagnostics": [diagnostic]},
    });
    framed(&serde_json::to_vec(&body).expect("json"))
}

fn run(input: &[u8], rewriter: &Rewriter) -> Vec<u8> {
    let mut out = Vec::new();
    forward_server_to_client(Cursor::new(input.to_vec()), &mut out, rewriter).expect("pump");
    out
}

fn rewritten_message(output: &[u8]) -> String {
    let mut reader = Cursor::new(output.to_vec());
    let frame = read_frame(&mut reader).expect("frame").expect("one frame");
    let v: serde_json::Value = serde_json::from_slice(&frame.body).expect("json");
    v["params"]["diagnostics"][0]["message"]
        .as_str()
        .expect("message")
        .to_string()
}

/// Everything from the first `\n` on, verbatim.
fn tail_of(message: &str) -> &str {
    &message[message.find('\n').expect("multi-line message")..]
}

fn multiline_rewriter() -> Rewriter {
    Rewriter::new(Some(catalog()), None)
}

#[test]
fn first_line_hit_translates_only_the_first_line() {
    let message =
        "cannot borrow `*v` as mutable because it is also borrowed as immutable\nmutable borrow occurs here\nimmutable borrow later used here";
    let output = run(&diag_frame(message, None), &multiline_rewriter());
    let got = rewritten_message(&output);
    assert_eq!(
        got,
        format!("无法可变借用 `*v`，因为它同时也被不可变借用{}", tail_of(message))
    );
    assert_eq!(
        tail_of(&got),
        tail_of(message),
        "the label lines must be byte-identical to the original tail"
    );
    assert!(!got.contains("cannot borrow"));
}

#[test]
fn unknown_first_line_leaves_the_whole_frame_untouched() {
    let message = "duplicate definitions with name `foo`\nfirst definition\nsecond definition here";
    let input = diag_frame(message, None);
    let output = run(&input, &multiline_rewriter());
    assert_eq!(output, input, "a miss must relay the original bytes");
}

#[test]
fn empty_first_line_is_never_replaced() {
    // The second line alone would match `unresolved-import`: only the (empty)
    // first line may be inspected, so nothing is rewritten.
    let message = "\nunresolved import `std::foo`";
    let input = diag_frame(message, None);
    let output = run(&input, &multiline_rewriter());
    assert_eq!(output, input);
    // A message that is nothing but a newline is left alone too.
    let input = diag_frame("\n", None);
    assert_eq!(run(&input, &multiline_rewriter()), input);
}

#[test]
fn crlf_first_line_keeps_its_crlf() {
    let message = "variable does not need to be mutable\r\n`#[warn(unused_mut)]` (part of `#[warn(unused)]`) on by default";
    let output = run(&diag_frame(message, None), &multiline_rewriter());
    let got = rewritten_message(&output);
    assert_eq!(
        got,
        "变量不需要 `mut`\r\n`#[warn(unused_mut)]` (part of `#[warn(unused)]`) on by default"
    );
    assert_eq!(tail_of(&got), tail_of(message));
    assert!(
        !got.replace("\r\n", "").contains('\n'),
        "every LF must still be part of a CRLF: {got:?}"
    );
    assert!(got.contains("\r\n`#[warn(unused_mut)]`"), "{got:?}");
    assert_eq!(got.matches('\n').count(), 1);
}

#[test]
fn multiline_message_and_error_code_note_both_apply() {
    let message = "expected `u32`, found `String`\nnote: expected due to this";
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(Some(notes()));
    let output = run(&diag_frame(message, Some("E0308")), &rewriter);
    let got = rewritten_message(&output);
    assert_eq!(got, format!("类型不匹配：期望 `u32`，实际是 `String`{}", tail_of(message)));

    let mut reader = Cursor::new(output);
    let frame = read_frame(&mut reader).expect("frame").expect("one frame");
    let v: serde_json::Value = serde_json::from_slice(&frame.body).expect("json");
    let related = v["params"]["diagnostics"][0]["relatedInformation"]
        .as_array()
        .expect("relatedInformation appended");
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["message"].as_str(), Some(E0308_TEXT));
    assert_eq!(related[0]["location"]["uri"].as_str(), Some("file:///a.rs"));
}

#[test]
fn single_line_behaviour_is_unchanged() {
    let hit = diag_frame("unresolved import `std::foo`", None);
    let got = rewritten_message(&run(&hit, &multiline_rewriter()));
    assert_eq!(got, "无法解析导入 `std::foo`");

    // A trailing CR on a single-line message stays, exactly as before §9.
    let hit = diag_frame("unresolved import `std::foo`\r", None);
    let got = rewritten_message(&run(&hit, &multiline_rewriter()));
    assert_eq!(got, "无法解析导入 `std::foo`\r");

    let miss = diag_frame("Loading proc-macro server", None);
    assert_eq!(run(&miss, &multiline_rewriter()), miss);
}

// ---------------------------------------------------------------------------
// Process level: the real `catalog/zh-CN.json` with the four messages a real
// rust-analyzer was observed to send.
// ---------------------------------------------------------------------------

fn real_catalog() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("catalog")
        .join("zh-CN.json")
}

fn temp_dir() -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("ra-zh-proxy-multiline-{}-{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn real_samples_are_rewritten_by_the_proxy_binary() {
    let samples = [
        "field `hidden` of struct `Inner` is private\nprivate field",
        "unused variable: `unused_variable`\n`#[warn(unused_variables)]` (part of `#[warn(unused)]`) on by default",
        "variable does not need to be mutable\n`#[warn(unused_mut)]` (part of `#[warn(unused)]`) on by default",
        "cannot borrow `*v` as mutable because it is also borrowed as immutable\nmutable borrow occurs here\nimmutable borrow later used here",
    ];
    let mut server_output = Vec::new();
    for sample in samples {
        server_output.extend_from_slice(&diag_frame(sample, None));
    }
    let dir = temp_dir();
    let script = dir.join("server-output.bin");
    std::fs::write(&script, &server_output).expect("write script");

    let mut child = Command::new(PROXY)
        .env("RA_ZH_SERVER", FAKE_SERVER)
        .env("RA_ZH_CATALOG", real_catalog())
        .env("FAKE_RA_OUT", &script)
        .env("RA_ZH_ERRCODE_NOTES", "0")
        .env_remove("RA_ZH_DISABLE")
        .env_remove("RA_ZH_UNKNOWN_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn proxy");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("proxy output");
    assert!(output.status.success(), "proxy exit: {:?}", output.status);

    let mut reader = Cursor::new(output.stdout);
    let mut got = Vec::new();
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        let v: serde_json::Value = serde_json::from_slice(&frame.body).expect("json");
        got.push(
            v["params"]["diagnostics"][0]["message"]
                .as_str()
                .expect("message")
                .to_string(),
        );
    }
    assert_eq!(got.len(), samples.len());
    for (before, after) in samples.iter().zip(got.iter()) {
        println!("before: {before:?}\nafter:  {after:?}\n");
        assert_eq!(tail_of(after), tail_of(before), "{after:?}");
        assert_ne!(after, before, "the first line was not rewritten: {after:?}");
    }
    // Every one of the four samples must carry Chinese text on its first line.
    for after in &got {
        let first = after.split('\n').next().expect("first line");
        assert!(
            first.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "first line not translated: {after:?}"
        );
    }
}
