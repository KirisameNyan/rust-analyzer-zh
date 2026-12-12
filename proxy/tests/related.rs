//! §10 `relatedInformation[].message` translation: whole-string rule matching,
//! malformed shapes skipped without panicking, and the ordering that makes the
//! §8.2 note injection immune to being translated.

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
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`" },
    { "id": "label-borrowed-after-move", "pattern": "^value borrowed here after move$",
      "zh": "值在此处被借用，但它此前已被移动" },
    { "id": "label-remove-this-mut", "pattern": "^remove this `(?<a>[^`]+)`$",
      "zh": "移除此处的 ${a}" }
  ],
  "codeAction": []
}"#;

const NOTES: &str = r#"{
  "version": 1,
  "codes": {
    "E0308": { "title": "类型不匹配", "explanation": "表达式的类型与期望的类型不一致。" }
  }
}"#;

const E0308_NOTE: &str = "类型不匹配：表达式的类型与期望的类型不一致。（E0308）";
const BORROWED_ZH: &str = "值在此处被借用，但它此前已被移动";

fn catalog() -> Catalog {
    Catalog::from_value(&serde_json::from_str(CATALOG).expect("fixture json")).expect("fixture")
}

fn notes() -> ErrorNotes {
    ErrorNotes::from_value(&serde_json::from_str(NOTES).expect("fixture json")).expect("fixture")
}

fn framed(body: &str) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

fn publish(diagnostics: &str) -> Vec<u8> {
    framed(&format!(
        r#"{{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{{"uri":"file:///a.rs","diagnostics":[{diagnostics}]}}}}"#
    ))
}

fn run(input: &[u8], rewriter: &Rewriter) -> Vec<u8> {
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

fn only_body(output: &[u8]) -> serde_json::Value {
    let bodies = bodies(output);
    assert_eq!(bodies.len(), 1, "one frame in, one frame out");
    serde_json::from_str(&bodies[0]).expect("json body")
}

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "ra-zh-proxy-related-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

// ---------------------------------------------------------------------------
// A hit rewrites the element, everything else in it survives
// ---------------------------------------------------------------------------

#[test]
fn related_message_hit_is_translated_and_location_kept() {
    let input = publish(
        r#"{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"severity":1,"message":"expected `u32`, found `String`","relatedInformation":[{"location":{"uri":"file:///b.rs","range":{"start":{"line":9,"character":4},"end":{"line":9,"character":8}}},"message":"value borrowed here after move"}]}"#,
    );
    let v = only_body(&run(&input, &Rewriter::new(Some(catalog()), None)));
    let diag = &v["params"]["diagnostics"][0];
    assert_eq!(diag["relatedInformation"][0]["message"], BORROWED_ZH);
    assert_eq!(
        diag["relatedInformation"][0]["location"]["uri"],
        "file:///b.rs"
    );
    assert_eq!(
        diag["relatedInformation"][0]["location"]["range"]["start"],
        serde_json::json!({ "line": 9, "character": 4 })
    );
    assert_eq!(diag["message"], "类型不匹配：期望 `u32`，实际是 `String`");
}

#[test]
fn related_message_is_matched_whole_not_first_line() {
    // §10.1: no §9 first-line logic. A multi-line label matches no rule, so the
    // element keeps its exact original text.
    let body = r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"message":"plain","relatedInformation":[{"location":{"uri":"file:///a.rs","range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}}},"message":"value borrowed here after move\nsecond line"}]}]}}"#;
    let input = framed(body);
    let out = run(&input, &Rewriter::new(Some(catalog()), None));
    assert_eq!(out, input, "a miss leaves the frame byte identical");
}

// ---------------------------------------------------------------------------
// Misses and malformed shapes
// ---------------------------------------------------------------------------

#[test]
fn unmatched_related_message_is_byte_identical() {
    let body = r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"message":"no rule for this one","relatedInformation":[{"location":{"uri":"file:///a.rs","range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}}},"message":"original diagnostic"}]}]}}"#;
    let input = framed(body);
    let out = run(&input, &Rewriter::new(Some(catalog()), None));
    assert_eq!(out, input, "nothing rewritten => original header+body bytes");
}

#[test]
fn malformed_related_information_is_skipped_without_panicking() {
    // (raw `relatedInformation`, expected value after the pass)
    let cases: [(&str, serde_json::Value); 8] = [
        ("null", serde_json::Value::Null),
        (r#""not an array""#, serde_json::json!("not an array")),
        (
            r#"{"message":"value borrowed here after move"}"#,
            serde_json::json!({ "message": "value borrowed here after move" }),
        ),
        ("42", serde_json::json!(42)),
        (
            r#"[null,"value borrowed here after move",42,[]]"#,
            serde_json::json!([null, "value borrowed here after move", 42, []]),
        ),
        (
            r#"[{"location":{"uri":"file:///a.rs"}}]"#,
            serde_json::json!([{ "location": { "uri": "file:///a.rs" } }]),
        ),
        (
            r#"[{"message":null},{"message":7},{"message":["x"]},{"message":{}}]"#,
            serde_json::json!([
                { "message": null },
                { "message": 7 },
                { "message": ["x"] },
                { "message": {} }
            ]),
        ),
        // one usable element mixed with unusable ones
        (
            r#"[null,{"message":"value borrowed here after move"},{"location":{}}]"#,
            serde_json::json!([
                null,
                { "message": BORROWED_ZH },
                { "location": {} }
            ]),
        ),
    ];
    for (case, expected) in cases {
        let diagnostic = format!(
            r#"{{"range":{{"start":{{"line":1,"character":0}},"end":{{"line":1,"character":3}}}},"message":"no rule for this one","relatedInformation":{case}}}"#
        );
        let input = publish(&diagnostic);
        let out = run(&input, &Rewriter::new(Some(catalog()), None));
        let v = only_body(&out);
        let diag = &v["params"]["diagnostics"][0];
        assert_eq!(diag["range"]["start"]["line"], 1, "case {case}");
        assert_eq!(diag["message"], "no rule for this one", "case {case}");
        assert_eq!(diag["relatedInformation"], expected, "case {case}");
    }
}

// ---------------------------------------------------------------------------
// §10.2 ordering: translate related labels, then append our own note
// ---------------------------------------------------------------------------

#[test]
fn related_translation_happens_before_note_injection() {
    let input = publish(
        r#"{"range":{"start":{"line":3,"character":7},"end":{"line":3,"character":11}},"severity":1,"message":"expected `u32`, found `String`","code":"E0308","relatedInformation":[{"location":{"uri":"file:///b.rs","range":{"start":{"line":9,"character":4},"end":{"line":9,"character":8}}},"message":"value borrowed here after move"}]}"#,
    );
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(Some(notes()));
    let v = only_body(&run(&input, &rewriter));
    let related = v["params"]["diagnostics"][0]["relatedInformation"]
        .as_array()
        .expect("array");
    assert_eq!(related.len(), 2, "one translated label + one appended note");
    assert_eq!(related[0]["message"], BORROWED_ZH, "label first, translated");
    assert_eq!(related[1]["message"], E0308_NOTE, "note appended after it");
    assert_eq!(related[1]["location"]["uri"], "file:///a.rs");
    // The appended note is ours: it must not have been pushed through the rules.
    assert!(
        !related[1]["message"].as_str().expect("str").contains("（E0308）类型"),
        "note text untouched"
    );
}

#[test]
fn repeated_pass_is_idempotent() {
    let input = publish(
        r#"{"range":{"start":{"line":3,"character":7},"end":{"line":3,"character":11}},"severity":1,"message":"expected `u32`, found `String`","code":"E0308","relatedInformation":[{"location":{"uri":"file:///b.rs","range":{"start":{"line":9,"character":4},"end":{"line":9,"character":8}}},"message":"value borrowed here after move"}]}"#,
    );
    let rewriter = Rewriter::new(Some(catalog()), None).with_notes(Some(notes()));
    let once = run(&input, &rewriter);
    let twice = run(&once, &rewriter);
    assert_eq!(once, twice, "second pass changes nothing, adds nothing");
    let v = only_body(&twice);
    assert_eq!(
        v["params"]["diagnostics"][0]["relatedInformation"]
            .as_array()
            .expect("array")
            .len(),
        2,
        "no duplicated note"
    );
}

#[test]
fn only_the_hit_diagnostic_is_reserialized() {
    let body = r#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}},"message":"untouched one","relatedInformation":[{"location":{"uri":"file:///a.rs","range":{"start":{"line":1,"character":0},"end":{"line":1,"character":3}}},"message":"also untouched"}]},{"range":{"start":{"line":2,"character":0},"end":{"line":2,"character":3}},"message":"untouched two","relatedInformation":[{"location":{"uri":"file:///a.rs","range":{"start":{"line":2,"character":0},"end":{"line":2,"character":3}}},"message":"remove this `mut`"}]}]}}"#;
    let v = only_body(&run(&framed(body), &Rewriter::new(Some(catalog()), None)));
    let diags = v["params"]["diagnostics"].as_array().expect("array");
    assert_eq!(diags[0]["relatedInformation"][0]["message"], "also untouched");
    assert_eq!(diags[1]["relatedInformation"][0]["message"], "移除此处的 mut");
    assert_eq!(diags[0]["message"], "untouched one", "no note, no code");
}

// ---------------------------------------------------------------------------
// Process level: the same ordering through the real binary
// ---------------------------------------------------------------------------

#[test]
fn process_translates_related_and_appends_the_note_after_it() {
    let dir = temp_dir("process");
    let catalog_path = dir.join("zh-CN.json");
    std::fs::write(&catalog_path, CATALOG).expect("write catalog");
    let notes_path = dir.join("error-codes-zh.json");
    std::fs::write(&notes_path, NOTES).expect("write notes");

    let input = publish(
        r#"{"range":{"start":{"line":3,"character":7},"end":{"line":3,"character":11}},"severity":1,"message":"expected `u32`, found `String`","code":"E0308","relatedInformation":[{"location":{"uri":"file:///b.rs","range":{"start":{"line":9,"character":4},"end":{"line":9,"character":8}}},"message":"value borrowed here after move"}]}"#,
    );
    let script = dir.join("server-output.bin");
    std::fs::write(&script, &input).expect("write script");

    let mut command = Command::new(PROXY);
    command
        .env("RA_ZH_SERVER", FAKE_SERVER)
        .env("FAKE_RA_OUT", &script)
        .env("RA_ZH_CATALOG", &catalog_path)
        .env("RA_ZH_ERRCODES", &notes_path)
        .env_remove("RA_ZH_DISABLE")
        .env_remove("RA_ZH_ERRCODE_NOTES")
        .env_remove("RA_ZH_UNKNOWN_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn proxy");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("proxy output");
    assert!(output.status.success(), "proxy exit: {:?}", output.status);

    let v = only_body(&output.stdout);
    let related = v["params"]["diagnostics"][0]["relatedInformation"]
        .as_array()
        .expect("array");
    assert_eq!(related[0]["message"], BORROWED_ZH);
    assert_eq!(related[1]["message"], E0308_NOTE);
    let raw = String::from_utf8(output.stdout).expect("utf8");
    let label_at = raw.find(BORROWED_ZH).expect("label present");
    let note_at = raw.find(E0308_NOTE).expect("note present");
    assert!(label_at < note_at, "translated label precedes our note");
}
