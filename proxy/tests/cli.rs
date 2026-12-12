//! §12: command-line passthrough to the real rust-analyzer.
//!
//! The official `rust-lang.rust-analyzer` extension runs `<server.path> --version`
//! before starting the server and requires exit code 0, so an argument vector
//! must never be treated as a normal LSP launch.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use ra_zh_proxy::{
    default_extension_roots, resolve_forward_server, scan_extension_root, version_of_extension_dir,
    ServerSource, SIDECAR_FILE,
};

const PROXY: &str = env!("CARGO_BIN_EXE_ra-zh-proxy");
const FAKE_SERVER: &str = env!("CARGO_BIN_EXE_fake-server");

fn temp_dir(tag: &str) -> PathBuf {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "ra-zh-proxy-cli-{}-{}-{}",
        std::process::id(),
        tag,
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

/// Write an executable through a temporary name and a rename: the final path is
/// never open for writing, so a concurrently forking test thread cannot make a
/// later exec of it fail with `ETXTBSY`.
fn install_executable(body: &str, path: &Path) -> PathBuf {
    let staging = path.with_extension("staging");
    std::fs::write(&staging, body).expect("write staging file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))
            .expect("chmod staging file");
    }
    std::fs::rename(&staging, path).expect("publish executable");
    path.to_path_buf()
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    install_executable(body, &dir.join(name))
}

/// An extension-layout directory: `<root>/rust-lang.rust-analyzer-<ver>-linux-x64/server/rust-analyzer`.
fn make_extension(root: &Path, name: &str, executable: bool) -> PathBuf {
    let server_dir = root.join(name).join("server");
    std::fs::create_dir_all(&server_dir).expect("extension dir");
    let server = server_dir.join("rust-analyzer");
    let body = "#!/bin/sh\nexit 0\n";
    std::fs::write(&server, body).expect("write server");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(&server, std::fs::Permissions::from_mode(mode))
            .expect("chmod server");
    }
    server
}

/// Copy the proxy binary into `dir` so that `dir` becomes "the directory the
/// proxy lives in" — the place the sidecar file is looked up.
fn proxy_in(dir: &Path) -> PathBuf {
    let staging = dir.join("ra-zh-proxy.staging");
    std::fs::copy(PROXY, &staging).expect("copy proxy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))
            .expect("chmod proxy");
    }
    let copy = dir.join("ra-zh-proxy");
    std::fs::rename(&staging, &copy).expect("publish proxy copy");
    copy
}

fn os_args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

// --- process level: argument passthrough, exit codes, streams --------------

#[test]
fn forward_transmits_arguments_verbatim_and_exits_zero() {
    let dir = temp_dir("verbatim");
    let args_out = dir.join("args.txt");
    // One argv element per line, so an argument containing a space stays one line.
    let script = write_script(
        &dir,
        "ra.sh",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ARGS_OUT\"\nexit 0\n",
    );

    let output = Command::new(PROXY)
        .env("RA_ZH_SERVER", &script)
        .env("ARGS_OUT", &args_out)
        .env_remove("RA_ZH_CATALOG")
        .args(["--version", "--help", "a b"])
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");

    assert!(
        output.status.success(),
        "child exited 0, so the proxy must exit 0: {:?} / {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let recorded = std::fs::read_to_string(&args_out).expect("args captured");
    assert_eq!(
        recorded, "--version\n--help\na b\n",
        "arguments must reach the server verbatim and in order"
    );
}

#[test]
fn forward_transmits_stdout_and_exit_code_zero() {
    let dir = temp_dir("stdout");
    let script = write_script(
        &dir,
        "ra.sh",
        "#!/bin/sh\nprintf 'rust-analyzer 0.3.3146-standalone\\n'\nexit 0\n",
    );

    let output = Command::new(PROXY)
        .env("RA_ZH_SERVER", &script)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");

    assert_eq!(output.status.code(), Some(0), "{:?}", output.status);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "rust-analyzer 0.3.3146-standalone\n",
        "forward mode must not touch the child's stdout bytes"
    );
}

#[test]
fn forward_propagates_nonzero_exit_code() {
    let dir = temp_dir("nonzero");
    let script = write_script(
        &dir,
        "ra.sh",
        "#!/bin/sh\necho 'boom' >&2\nexit 7\n",
    );

    let output = Command::new(PROXY)
        .env("RA_ZH_SERVER", &script)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");

    assert_eq!(
        output.status.code(),
        Some(7),
        "a non-zero child exit code must never be masked: {:?}",
        output.status
    );
    assert_eq!(String::from_utf8_lossy(&output.stderr), "boom\n");
}

#[test]
fn sidecar_file_next_to_exe_is_used_when_env_is_absent() {
    let dir = temp_dir("sidecar");
    let args_out = dir.join("args.txt");
    let script = write_script(
        &dir,
        "real-ra.sh",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$ARGS_OUT\"\nexit 0\n",
    );
    let proxy = proxy_in(&dir);
    // §12.3: the first line of the sidecar file is the server path.
    std::fs::write(
        dir.join(SIDECAR_FILE),
        format!("{}\n", script.display()),
    )
    .expect("write sidecar");

    let output = Command::new(&proxy)
        .env_remove("RA_ZH_SERVER")
        .env("ARGS_OUT", &args_out)
        // A home without any extension, so only the sidecar can answer.
        .env("HOME", &dir)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&args_out).expect("args captured"),
        "--version\n"
    );
}

#[test]
fn forward_without_any_server_reports_and_exits_one() {
    let dir = temp_dir("noserver");
    let proxy = proxy_in(&dir);

    let output = Command::new(&proxy)
        .env_remove("RA_ZH_SERVER")
        .env("HOME", &dir)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");

    assert_eq!(output.status.code(), Some(1), "{:?}", output.status);
    assert!(
        output.stdout.is_empty(),
        "nothing may be written to stdout: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no real rust-analyzer found"), "{stderr}");
}

#[test]
fn no_arguments_keeps_the_legacy_proxy_behaviour() {
    // No argument + no RA_ZH_SERVER stays the old error path (exit 2), even
    // though this machine has an official extension the scan could find.
    let output = Command::new(PROXY)
        .env_remove("RA_ZH_SERVER")
        .stdin(Stdio::null())
        .output()
        .expect("spawn proxy");
    assert_eq!(output.status.code(), Some(2), "{:?}", output.status);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("RA_ZH_SERVER is not set"), "{stderr}");

    // No argument + RA_ZH_SERVER still runs the LSP proxy byte-for-byte.
    let frame = {
        let body = br#"{"jsonrpc":"2.0","method":"$/progress","params":{"token":"t"}}"#;
        let mut v = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        v.extend_from_slice(body);
        v
    };
    let mut child = Command::new(PROXY)
        .env("RA_ZH_SERVER", FAKE_SERVER)
        .env_remove("RA_ZH_CATALOG")
        .env_remove("RA_ZH_DISABLE")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn proxy");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(&frame).expect("write frame");
    drop(stdin);
    let output: Output = child.wait_with_output().expect("proxy output");
    assert!(output.status.success(), "{:?}", output.status);
    assert_eq!(output.stdout, frame, "must not be rewritten without args");
}

// --- unit level: §12.3 resolution order -----------------------------------

#[test]
fn env_value_wins_over_sidecar_and_scan() {
    let dir = temp_dir("order");
    let env_server = write_script(&dir, "env-ra.sh", "#!/bin/sh\nexit 0\n");
    let sidecar_server = write_script(&dir, "sidecar-ra.sh", "#!/bin/sh\nexit 0\n");
    std::fs::write(
        dir.join(SIDECAR_FILE),
        format!("{}\n", sidecar_server.display()),
    )
    .expect("write sidecar");

    let resolution = resolve_forward_server(
        Some(env_server.to_str().unwrap()),
        Some(&dir),
        &[dir.clone()],
    );
    assert_eq!(resolution.source, ServerSource::Env);
    assert_eq!(resolution.path.as_deref(), Some(env_server.as_path()));
}

#[test]
fn sidecar_first_line_is_used_when_env_is_absent() {
    let dir = temp_dir("sidecar-unit");
    let server = write_script(&dir, "ra.sh", "#!/bin/sh\nexit 0\n");
    std::fs::write(
        dir.join(SIDECAR_FILE),
        format!("\n  {}  \r\nsecond line ignored\n", server.display()),
    )
    .expect("write sidecar");

    let resolution = resolve_forward_server(None, Some(&dir), &[]);
    assert_eq!(resolution.source, ServerSource::Sidecar);
    assert_eq!(resolution.path.as_deref(), Some(server.as_path()));
    assert!(resolution.warnings.is_empty(), "{:?}", resolution.warnings);
}

#[test]
fn unusable_sidecar_path_is_skipped_then_scan_wins() {
    let dir = temp_dir("badsidecar");
    let ext_root = dir.join("extensions");
    let scanned = make_extension(&ext_root, "rust-lang.rust-analyzer-0.3.3146-linux-x64", true);
    std::fs::write(dir.join(SIDECAR_FILE), "/nonexistent/rust-analyzer\n").expect("sidecar");

    let resolution = resolve_forward_server(None, Some(&dir), &[ext_root]);
    assert_eq!(resolution.source, ServerSource::ExtensionScan);
    assert_eq!(resolution.path.as_deref(), Some(scanned.as_path()));
    assert_eq!(resolution.warnings.len(), 1, "{:?}", resolution.warnings);
    assert!(
        resolution.warnings[0].contains("/nonexistent/rust-analyzer"),
        "{:?}",
        resolution.warnings
    );
}

#[test]
fn scan_picks_the_highest_version_numerically() {
    let dir = temp_dir("scan");
    let root = dir.join("extensions");
    // 3146 > 999 numerically, although "0.3.999" sorts higher as text.
    make_extension(&root, "rust-lang.rust-analyzer-0.3.999-linux-x64", true);
    let newest = make_extension(&root, "rust-lang.rust-analyzer-0.3.3146-linux-x64", true);
    make_extension(&root, "rust-lang.rust-analyzer-0.2.2000-linux-x64", true);
    // Look-alike names that must never be selected.
    make_extension(&root, "rust-lang.rust-analyzer-zh.rust-analyzer-zh-0.1.0", true);
    make_extension(&root, "rust-analyzer-zh.rust-analyzer-zh-0.1.0", true);

    assert_eq!(scan_extension_root(&root).as_deref(), Some(newest.as_path()));
    assert_eq!(
        version_of_extension_dir("rust-lang.rust-analyzer-0.3.3146-linux-x64"),
        Some(vec![0, 3, 3146])
    );
    assert_eq!(
        version_of_extension_dir("rust-lang.rust-analyzer-zh.rust-analyzer-zh-0.1.0"),
        None
    );
    assert_eq!(version_of_extension_dir("unrelated-0.1.0"), None);
}

#[test]
fn scan_skips_missing_dirs_and_non_executable_paths_without_panicking() {
    let dir = temp_dir("skip");
    let root = dir.join("extensions");
    // Present, but the `server/rust-analyzer` entry is not executable.
    make_extension(&root, "rust-lang.rust-analyzer-0.3.3146-linux-x64", false);
    // Present, with a directory where the binary should be.
    let hollow = root.join("rust-lang.rust-analyzer-0.3.5000-linux-x64").join("server");
    std::fs::create_dir_all(hollow.join("rust-analyzer")).expect("hollow dir");

    assert_eq!(scan_extension_root(&root), None);
    assert_eq!(scan_extension_root(&dir.join("does-not-exist")), None);
    assert_eq!(scan_extension_root(&dir.join(SIDECAR_FILE)), None);
    assert_eq!(scan_extension_root(Path::new("/proc/1/definitely-not-a-dir")), None);

    let resolution = resolve_forward_server(None, None, &[dir.join("does-not-exist")]);
    assert_eq!(resolution.path, None);
    assert_eq!(resolution.source, ServerSource::ExtensionScan);
}

#[test]
fn extension_roots_cover_local_and_remote_layouts() {
    let roots = default_extension_roots(Some(Path::new("/home/u")));
    assert_eq!(
        roots,
        vec![
            PathBuf::from("/home/u/.vscode/extensions"),
            PathBuf::from("/home/u/.vscode-server/extensions"),
        ]
    );
    assert!(default_extension_roots(None).is_empty());
}
