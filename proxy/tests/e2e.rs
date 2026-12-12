use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

const PROXY: &str = env!("CARGO_BIN_EXE_ra-zh-proxy");
const FAKE_SERVER: &str = env!("CARGO_BIN_EXE_fake-server");

const CATALOG: &str = r#"{
  "version": 1,
  "diagnostic": [
    { "id": "type-mismatch", "pattern": "^expected `(?<a>[^`]+)`, found `(?<b>[^`]+)`$",
      "zh": "类型不匹配：期望 `${a}`，实际是 `${b}`", "note": "E0308" }
  ],
  "codeAction": [
    { "id": "replace-with", "pattern": "^Replace `(?<a>[^`]+)` with `(?<b>[^`]+)`$",
      "zh": "用 `${b}` 替换 `${a}`" }
  ]
}"#;

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "ra-zh-proxy-e2e-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

fn catalog_file(dir: &PathBuf) -> PathBuf {
    let path = dir.join("zh-CN.json");
    std::fs::write(&path, CATALOG).expect("write catalog");
    path
}

fn proxy_command(catalog: Option<&PathBuf>) -> Command {
    let mut command = Command::new(PROXY);
    command
        .env("RA_ZH_SERVER", FAKE_SERVER)
        .env_remove("RA_ZH_DISABLE")
        .env_remove("RA_ZH_CATALOG")
        .env_remove("RA_ZH_UNKNOWN_LOG")
        .env_remove("FAKE_RA_OUT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = catalog {
        command.env("RA_ZH_CATALOG", path);
    }
    command
}

fn run_echo(mut command: Command, payload: &[u8]) -> Output {
    let mut child = command.spawn().expect("spawn proxy");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(payload).expect("write payload");
    drop(stdin);
    child.wait_with_output().expect("proxy output")
}

fn run_scripted(command: Command, server_output: &[u8], dir: &PathBuf) -> Output {
    let script = dir.join("server-output.bin");
    std::fs::write(&script, server_output).expect("write script");
    let mut command = command;
    command.env("FAKE_RA_OUT", &script);
    let mut child = command.spawn().expect("spawn proxy");
    drop(child.stdin.take());
    child.wait_with_output().expect("proxy output")
}

#[test]
fn pipeline_forwards_unmatched_bytes_verbatim() {
    let dir = temp_dir("pass");
    let catalog = catalog_file(&dir);

    let mut payload = framed(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#);
    payload.extend_from_slice(&framed(
        br#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"duplicate definitions with name `foo`","severity":1}]}}"#,
    ));
    payload.extend_from_slice(&framed(br#"{"jsonrpc":"2.0","method":"$/progress","params":{"token":"t","value":{}}}"#));
    payload.extend_from_slice(&framed(b"garbage that is not json"));
    payload.extend_from_slice(&framed(br#"{"jsonrpc":"2.0","id":2,"result":null}"#));

    let output = run_echo(proxy_command(Some(&catalog)), &payload);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);
    assert_eq!(
        output.stdout, payload,
        "the whole client<->server round trip must be byte-identical"
    );
}

#[test]
fn pipeline_rewrites_diagnostics_and_keeps_other_frames() {
    let dir = temp_dir("rewrite");
    let catalog = catalog_file(&dir);

    let hit = framed(
        br#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":2,"character":4},"end":{"line":2,"character":8}},"severity":1,"message":"expected `u32`, found `String`","code":"E0308"}]}}"#,
    );
    let untouched = framed(
        br#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///b.rs","diagnostics":[]}}"#,
    );
    let mut server_output = hit.clone();
    server_output.extend_from_slice(&untouched);

    let output = run_scripted(proxy_command(Some(&catalog)), &server_output, &dir);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);
    let text = String::from_utf8(output.stdout.clone()).expect("utf8");
    assert!(
        text.contains("类型不匹配：期望 `u32`，实际是 `String`"),
        "{text}"
    );
    assert!(!text.contains("expected `u32`"), "{text}");
    assert!(
        output.stdout.ends_with(&untouched),
        "unmatched frame must stay byte-identical"
    );
}

#[test]
fn pipeline_disable_flag_passes_everything_through() {
    let dir = temp_dir("disable");
    let catalog = catalog_file(&dir);
    let diag = framed(
        br#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"expected `u32`, found `String`"}]}}"#,
    );

    let mut command = proxy_command(Some(&catalog));
    command.env("RA_ZH_DISABLE", "1");
    let output = run_scripted(command, &diag, &dir);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);
    assert_eq!(output.stdout, diag, "RA_ZH_DISABLE=1 must not rewrite");
}

#[test]
fn missing_catalog_warns_once_and_passes_through() {
    let diag = framed(
        br#"{"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":"file:///a.rs","diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"message":"expected `u32`, found `String`"}]}}"#,
    );
    // No RA_ZH_CATALOG and no catalog next to the test binary.
    let output = run_echo(proxy_command(None), &diag);
    assert!(output.status.success(), "proxy exit: {:?}", output.status);
    assert_eq!(output.stdout, diag);

    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let warnings: Vec<&str> = stderr
        .lines()
        .filter(|l| l.contains("ra-zh-proxy:"))
        .collect();
    assert_eq!(warnings.len(), 1, "expected exactly one warning, got {stderr:?}");
    assert!(
        warnings[0].contains("passthrough"),
        "warning should say it degrades to passthrough: {stderr:?}"
    );
}

#[test]
fn proxy_reports_missing_server_without_panicking() {
    let output = Command::new(PROXY)
        .env("RA_ZH_SERVER", "/nonexistent/rust-analyzer-xyz")
        .env_remove("RA_ZH_DISABLE")
        .env_remove("RA_ZH_CATALOG")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot start"), "{stderr}");

    let output = Command::new(PROXY)
        .env_remove("RA_ZH_SERVER")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("RA_ZH_SERVER is not set"));
}
