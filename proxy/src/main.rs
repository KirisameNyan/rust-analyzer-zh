use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

use ra_zh_proxy::{
    errcodes, forward_client_to_server, forward_server_to_client, Catalog, ErrorNotes, Rewriter,
    UnknownLog,
};

fn main() {
    std::process::exit(run());
}

fn run() -> i32 {
    // §12.2: any argument (the official extension probes `<path> --version`)
    // means pure passthrough to the real rust-analyzer.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        return ra_zh_proxy::forward_mode(&args);
    }

    let server = match std::env::var("RA_ZH_SERVER") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            eprintln!("ra-zh-proxy: RA_ZH_SERVER is not set; refusing to start");
            return 2;
        }
    };

    let disabled = std::env::var("RA_ZH_DISABLE")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    let rewriter = Arc::new(if disabled {
        Rewriter::passthrough()
    } else {
        build_rewriter()
    });

    let mut command = Command::new(&server);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            eprintln!("ra-zh-proxy: cannot start `{server}`: {e}");
            return 3;
        }
    };

    let (child_stdin, child_stdout) = match (child.stdin.take(), child.stdout.take()) {
        (Some(stdin), Some(stdout)) => (stdin, stdout),
        _ => {
            eprintln!("ra-zh-proxy: cannot pipe into `{server}`");
            let _ = child.kill();
            let _ = child.wait();
            return 4;
        }
    };

    let upstream_rewriter = Arc::clone(&rewriter);
    std::thread::spawn(move || {
        // Dropping the writer on EOF closes the child's stdin.
        let _ = forward_client_to_server(io::stdin(), child_stdin, &upstream_rewriter);
    });

    let _ = forward_server_to_client(child_stdout, io::stdout(), &rewriter);

    let _ = child.kill();
    let _ = child.wait();
    0
}

fn build_rewriter() -> Rewriter {
    let catalog = match resolve_catalog_path() {
        Some(path) => match Catalog::load(&path) {
            Ok(catalog) => {
                if !catalog.warnings.is_empty() {
                    eprintln!(
                        "ra-zh-proxy: catalog `{}` skipped {} unusable rule(s): {}",
                        path.display(),
                        catalog.warnings.len(),
                        catalog.warnings.join("; ")
                    );
                }
                Some(catalog)
            }
            Err(e) => {
                eprintln!("ra-zh-proxy: catalog unusable, pure passthrough: {e}");
                None
            }
        },
        None => {
            eprintln!("ra-zh-proxy: no catalog found, pure passthrough");
            None
        }
    };

    let unknown_log = std::env::var("RA_ZH_UNKNOWN_LOG")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .map(|p| UnknownLog::open(PathBuf::from(p)));

    let notes = if errcodes::notes_enabled(std::env::var("RA_ZH_ERRCODE_NOTES").ok().as_deref()) {
        load_error_notes()
    } else {
        None
    };

    Rewriter::new(catalog, unknown_log).with_notes(notes)
}

/// §8.2: the notes table is optional. An unreadable table is one warning and no
/// injection — never a reason to stop or to relay differently.
fn load_error_notes() -> Option<ErrorNotes> {
    let Some(path) = resolve_errcodes_path() else {
        eprintln!("ra-zh-proxy[notes]: no error-code notes table found; injection off");
        return None;
    };
    match ErrorNotes::load(&path) {
        Ok(notes) => {
            if !notes.warnings.is_empty() {
                eprintln!(
                    "ra-zh-proxy[notes]: `{}` skipped {} unusable entr(ies): {}",
                    path.display(),
                    notes.warnings.len(),
                    notes.warnings.join("; ")
                );
            }
            Some(notes)
        }
        Err(e) => {
            eprintln!("ra-zh-proxy[notes]: notes table unusable, injection off: {e}");
            None
        }
    }
}

fn resolve_errcodes_path() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("RA_ZH_ERRCODES") {
        if !raw.trim().is_empty() {
            // Explicitly asked for: no fallback to the default search.
            return Some(PathBuf::from(raw));
        }
    }
    default_errcodes_paths().into_iter().find(|p| p.is_file())
}

fn default_errcodes_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("catalog").join("error-codes-zh.json"));
            paths.push(dir.join("..").join("catalog").join("error-codes-zh.json"));
        }
    }
    paths
}

fn resolve_catalog_path() -> Option<PathBuf> {
    if let Ok(raw) = std::env::var("RA_ZH_CATALOG") {
        if !raw.trim().is_empty() {
            // A path the user asked for is reported as-is so that a missing
            // file produces one warning instead of silently falling back.
            return Some(PathBuf::from(raw));
        }
    }
    default_catalog_paths().into_iter().find(|p| p.is_file())
}

fn default_catalog_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            paths.push(dir.join("catalog").join("zh-CN.json"));
            paths.push(dir.join("..").join("catalog").join("zh-CN.json"));
        }
    }
    paths
}
