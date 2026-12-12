//! Stand-in for a real rust-analyzer used by the integration tests.
//!
//! `FAKE_RA_OUT=<file>`: write that file's bytes verbatim to stdout, then exit.
//! otherwise: echo stdin to stdout verbatim until EOF.

use std::io::{self, Read, Write};

fn main() {
    if let Ok(path) = std::env::var("FAKE_RA_OUT") {
        match std::fs::read(&path) {
            Ok(bytes) => {
                let mut stdout = io::stdout();
                let _ = stdout.write_all(&bytes);
                let _ = stdout.flush();
            }
            Err(e) => eprintln!("fake-server: cannot read {path}: {e}"),
        }
        return;
    }

    let mut stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut buf = [0u8; 8192];
    loop {
        match stdin.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if stdout.write_all(&buf[..n]).is_err() || stdout.flush().is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
