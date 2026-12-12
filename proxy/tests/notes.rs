//! §8.2 error-code note injection (`RA_ZH_ERRCODES` / `RA_ZH_ERRCODE_NOTES`).

use std::io::Cursor;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use ra_zh_proxy::errcodes::{code_of, notes_enabled, ErrorNotes};
use ra_zh_proxy::{forward_server_to_client, read_frame, Catalog, Rewriter};

const PROXY: &str = env!("CARGO_BIN_EXE_ra-zh-proxy");
const FAKE_SERVER: &str = env!("CARGO_BIN_EXE_fake-server");

const CATALOG: &str = r#"{
  "version": 1,
  "diagnostic": [
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`" }
  ],
  "codeAction": []
}"#;

const NOTES: &str = r#"{
  "version": 1,
  "codes": {
    "E0308": { "title": "类型不匹配", "explanation": "表达式的类型与期望的类型不一致。" },
    "E0004": { "title": "模式匹配不完整" }
  }
}"#;

const E0308_TEXT: &str = "类型不匹配：表达式的类型与期望的类型不一致。（E0308）";
const E0004_TEXT: &str = "模式匹配不完整（E0004）";

fn notes() -> ErrorNotes {
    ErrorNotes::from_value(&serde_json::from_str(NOTES).expect("fixture json")).expect("fixture")
}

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
        "ra-zh-proxy-notes-{}-{}-{}",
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

fn publish(uri: &str, diagnostic: &str) -> Vec<u8> {
    framed(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":"{uri}","diagnostics":[{diagnostic}]}}}}"#
    ))
}

/// A plain message no catalog rule matches, so only the notes path is active.
fn plain_diagnostic(code: &str) -> String {
    format!(
        r#"{{"range":{{"start":{{"line":3,"character":7}},"end":{{"line":3,"character":11}}}},"severity":1,"message":"expected `u32`, found `String`","code":{code}}}"#
    )
}

// ---------------------------------------------------------------------------
// `code` extraction (three shapes)
// ---------------------------------------------------------------------------

#[test]
fn code_is_extracted_from_all_three_shapes() {
    let string = serde_json::json!({ "code": "E0308" });
    let value = serde_json::json!({ "code": { "value": "E0308" } });
    let target = serde_json::json!({ "code": { "value": "E0308", "target": "file:///a.rs" } });
    assert_eq!(code_of(&string).as_deref(), Some("E0308"));
    assert_eq!(code_of(&value).as_deref(), Some("E0308"));
    assert_eq!(code_of(&target).as_deref(), Some("E0308"));

    assert_eq!(code_of(&serde_json::json!({ "message": "x" })), None);
    assert_eq!(code_of(&serde_json::json!({ "code": null })), None);
    assert_eq!(code_of(&serde_json::json!({ "code": 308 })), None);
    assert_eq!(code_of(&serde_json::json!({ "code": { "href": "x" } })), None);
}

#[test]
fn string_code_appends_related_information() {
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(Some(notes()));
    let got = bodies(&run_server_stream(&input, &rewriter));
    assert_eq!(got.len(), 1);

    let v: serde_json::Value = serde_json::from_str(&got[0]).expect("json");
    let diag = &v["params"]["diagnostics"][0];
    assert_eq!(diag["message"], "类型不匹配：期望 `u32`，实际是 `String`");
    let related = diag["relatedInformation"].as_array().expect("array");
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["message"], E0308_TEXT);
    assert_eq!(related[0]["location"]["uri"], "file:///a.rs");
    assert_eq!(
        related[0]["location"]["range"]["start"],
        serde_json::json!({ "line": 3, "character": 7 })
    );
    assert_eq!(
        related[0]["location"]["range"]["end"],
        serde_json::json!({ "line": 3, "character": 11 })
    );
}

#[test]
fn object_value_code_appends_related_information() {
    let input = publish("file:///b.rs", &plain_diagnostic(r#"{"value":"E0308"}"#));
    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    let got = bodies(&run_server_stream(&input, &rewriter));
    let v: serde_json::Value = serde_json::from_str(&got[0]).expect("json");
    let diag = &v["params"]["diagnostics"][0];
    // No message catalog here: the message must survive verbatim.
    assert_eq!(diag["message"], "expected `u32`, found `String`");
    assert_eq!(diag["relatedInformation"][0]["message"], E0308_TEXT);
    assert_eq!(diag["relatedInformation"][0]["location"]["uri"], "file:///b.rs");
}

#[test]
fn target_carrying_code_appends_related_information() {
    let input = publish(
        "file:///c.rs",
        &plain_diagnostic(r#"{"value":"E0308","target":"https://doc.rust-lang.org/E0308"}"#),
    );
    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    let got = bodies(&run_server_stream(&input, &rewriter));
    assert!(got[0].contains(E0308_TEXT), "{}", got[0]);
    assert!(got[0].contains("file:///c.rs"), "{}", got[0]);
}

#[test]
fn missing_explanation_degrades_to_title_and_code() {
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0004""#));
    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    let got = bodies(&run_server_stream(&input, &rewriter));
    let v: serde_json::Value = serde_json::from_str(&got[0]).expect("json");
    let message = &v["params"]["diagnostics"][0]["relatedInformation"][0]["message"];
    assert_eq!(message, E0004_TEXT);
    assert!(
        !message.as_str().expect("str").contains('：'),
        "no explanation means no colon separator: {message}"
    );
}

// ---------------------------------------------------------------------------
// Byte-for-byte passthrough when nothing is injected
// ---------------------------------------------------------------------------

#[test]
fn without_a_table_the_frame_is_byte_identical() {
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(None);
    let output = run_server_stream(&input, &rewriter);
    // The catalog rewrites `message`, but no note is ever added.
    assert!(!String::from_utf8_lossy(&output).contains("relatedInformation"));

    // Table present but the code is unknown: nothing at all changes.
    let unknown = publish("file:///a.rs", &plain_diagnostic(r#""E9999""#));
    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    assert_eq!(run_server_stream(&unknown, &rewriter), unknown);
}

#[test]
fn diagnostic_without_code_is_byte_identical() {
    let input = publish(
        "file:///a.rs",
        r#"{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"expected `u32`, found `String`"}"#,
    );
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(Some(notes()));
    let output = run_server_stream(&input, &rewriter);
    let got = bodies(&output);
    assert!(!got[0].contains("relatedInformation"), "{}", got[0]);

    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    assert_eq!(run_server_stream(&input, &rewriter), input);
}

#[test]
fn injection_is_idempotent() {
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let rewriter = Rewriter::new(None, None).with_notes(Some(notes()));
    let once = run_server_stream(&input, &rewriter);
    let once_body = bodies(&once).remove(0);
    assert_eq!(once_body.matches("类型不匹配").count(), 1, "{once_body}");

    // Re-publishing the already-annotated diagnostic changes nothing.
    let again_input = framed(&once_body);
    assert_eq!(run_server_stream(&again_input, &rewriter), again_input);

    // Pre-existing relatedInformation with other text is appended to, not replaced.
    let existing = publish(
        "file:///a.rs",
        r#"{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"expected `u32`, found `String`","code":"E0308","relatedInformation":[{"location":{"uri":"file:///a.rs","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}},"message":"原有说明"}]}"#,
    );
    let got = bodies(&run_server_stream(&existing, &rewriter)).remove(0);
    let v: serde_json::Value = serde_json::from_str(&got).expect("json");
    let related = v["params"]["diagnostics"][0]["relatedInformation"]
        .as_array()
        .expect("array");
    assert_eq!(related.len(), 2, "{got}");
    assert_eq!(related[0]["message"], "原有说明");
    assert_eq!(related[1]["message"], E0308_TEXT);
}

#[test]
fn only_zero_disables_notes() {
    assert!(!notes_enabled(Some("0")));
    assert!(!notes_enabled(Some(" 0 ")));
    assert!(notes_enabled(Some("1")));
    assert!(notes_enabled(Some("false")));
    assert!(notes_enabled(Some("")));
    assert!(notes_enabled(None));
}

#[test]
fn unusable_entries_warn_without_killing_the_table() {
    let value = serde_json::json!({
        "version": 1,
        "codes": {
            "E0308": { "title": "类型不匹配", "explanation": "不一致。" },
            "E0004": { "title": "" },
        }
    });
    let notes = ErrorNotes::from_value(&value).expect("loadable");
    assert_eq!(notes.warnings.len(), 1);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes.note_for("E0308"), Some("类型不匹配：不一致。（E0308）"));
    assert_eq!(notes.note_for("E0004"), None);
}

// ---------------------------------------------------------------------------
// Real process: proxy + fake server + a hand-written table
// ---------------------------------------------------------------------------

fn proxy_env(dir: &PathBuf, notes_path: Option<&PathBuf>) -> Command {
    let mut command = Command::new(PROXY);
    command
        .env("RA_ZH_SERVER", FAKE_SERVER)
        .env_remove("RA_ZH_DISABLE")
        .env_remove("RA_ZH_UNKNOWN_LOG")
        .env_remove("RA_ZH_ERRCODE_NOTES")
        .env_remove("RA_ZH_ERRCODES")
        .env_remove("FAKE_RA_OUT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let catalog = dir.join("zh-CN.json");
    std::fs::write(&catalog, CATALOG).expect("write catalog");
    command.env("RA_ZH_CATALOG", &catalog);
    if let Some(path) = notes_path {
        command.env("RA_ZH_ERRCODES", path);
    }
    command
}

fn run_scripted(mut command: Command, server_output: &[u8], dir: &PathBuf) -> std::process::Output {
    let script = dir.join("server-output.bin");
    std::fs::write(&script, server_output).expect("write script");
    command.env("FAKE_RA_OUT", &script);
    let mut child = command.spawn().expect("spawn proxy");
    drop(child.stdin.take());
    child.wait_with_output().expect("proxy output")
}

#[test]
fn process_injects_the_note_and_keeps_the_chinese_message() {
    let dir = temp_dir("process");
    let notes_path = dir.join("error-codes-zh.json");
    std::fs::write(&notes_path, NOTES).expect("write notes");

    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let output = run_scripted(proxy_env(&dir, Some(&notes_path)), &input, &dir);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);

    let got = String::from_utf8(output.stdout).expect("utf8");
    assert!(got.contains("类型不匹配：期望 `u32`，实际是 `String`"), "{got}");
    assert!(!got.contains("expected `u32`"), "{got}");
    assert!(got.contains(E0308_TEXT), "{got}");
    assert!(got.contains(r#""uri":"file:///a.rs""#), "{got}");
}

#[test]
fn process_notes_off_flag_keeps_the_frame_byte_identical() {
    let dir = temp_dir("process-off");
    let notes_path = dir.join("error-codes-zh.json");
    std::fs::write(&notes_path, NOTES).expect("write notes");

    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let mut command = proxy_env(&dir, Some(&notes_path));
    command.env("RA_ZH_ERRCODE_NOTES", "0");
    let output = run_scripted(command, &input, &dir);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);
    assert!(!String::from_utf8_lossy(&output.stdout).contains("relatedInformation"));
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("ra-zh-proxy[notes]:"),
        "notes are read at all only when enabled"
    );
}

#[test]
fn process_missing_table_warns_once_and_never_rewrites() {
    let dir = temp_dir("process-missing");
    let missing = dir.join("nope.json");
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));

    let mut command = proxy_env(&dir, None);
    command.env("RA_ZH_ERRCODES", &missing);
    let mut child = command
        .env("FAKE_RA_OUT", {
            let script = dir.join("server-output.bin");
            std::fs::write(&script, &input).expect("write script");
            script
        })
        .spawn()
        .expect("spawn proxy");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("proxy output");

    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let notes_warnings: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("ra-zh-proxy[notes]:"))
        .collect();
    assert_eq!(notes_warnings.len(), 1, "{stderr}");
    // The message is still translated; only the note is missing.
    let got = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(got.contains("类型不匹配：期望 `u32`，实际是 `String`"), "{got}");
    assert!(!got.contains("relatedInformation"), "{got}");
}

#[test]
fn process_default_lookup_finds_the_table_next_to_the_binary() {
    let dir = temp_dir("process-default");
    let exe_dir = PathBuf::from(PROXY).parent().map(PathBuf::from).expect("exe dir");
    let catalog_dir = exe_dir.join("catalog");
    let created = std::fs::create_dir_all(&catalog_dir).is_ok();
    let table = catalog_dir.join("error-codes-zh.json");
    let wrote = created && std::fs::write(&table, NOTES).is_ok();
    if !wrote {
        eprintln!("skipping: cannot write {} (read-only target dir)", table.display());
        return;
    }

    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));
    let output = run_scripted(proxy_env(&dir, None), &input, &dir);
    let got = String::from_utf8_lossy(&output.stdout).to_string();
    let _ = std::fs::remove_file(&table);
    let _ = std::fs::remove_dir(&catalog_dir);
    assert!(got.contains(E0308_TEXT), "{got}");
}

#[test]
fn a_grown_body_is_reframed_with_the_matching_content_length() {
    let dir = temp_dir("process-framing");
    let notes_path = dir.join("error-codes-zh.json");
    std::fs::write(&notes_path, NOTES).expect("write notes");
    let input = publish("file:///a.rs", &plain_diagnostic(r#""E0308""#));

    let output = run_scripted(proxy_env(&dir, Some(&notes_path)), &input, &dir);
    let mut reader = Cursor::new(output.stdout);
    let frame = read_frame(&mut reader).expect("frame").expect("one frame");
    assert_eq!(
        frame.content_length(),
        Some(frame.body.len()),
        "Content-Length must match the rewritten body"
    );
    assert!(frame.body.len() > input.len() - 20, "body grew with the note");
    assert!(
        serde_json::from_slice::<serde_json::Value>(&frame.body).is_ok(),
        "reframed body must stay valid JSON"
    );
}
