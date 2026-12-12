//! Framing + dictionary-driven rewriting for the rust-analyzer-zh LSP proxy.
//!
//! The proxy is a pure byte relay with four narrow rewrite points
//! (`publishDiagnostics` messages and their `relatedInformation[].message`,
//! `codeAction` result titles, `window/showMessage.message`). Any frame that is
//! not actually rewritten is forwarded with its original header and body bytes:
//! nothing is re-serialized.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use regex::{Captures, Regex};
use serde_json::Value;

pub mod errcodes;

pub use errcodes::ErrorNotes;

const MAX_HEADER_BYTES: usize = 64 * 1024;

// ---------------------------------------------------------------------------
// Framing
// ---------------------------------------------------------------------------

/// One LSP frame, kept as the exact bytes that arrived.
#[derive(Debug, Clone)]
pub struct Frame {
    pub header: Vec<u8>,
    pub body: Vec<u8>,
}

impl Frame {
    pub fn content_length(&self) -> Option<usize> {
        content_length(&self.header)
    }

    /// Rebuild the frame around a new body. Only `Content-Length` changes; every
    /// other header byte is preserved in place and order.
    pub fn with_body(&self, body: Vec<u8>) -> Frame {
        let header = match replace_content_length(&self.header, body.len()) {
            Some(h) => h,
            None => synthesise_header(&self.header, body.len()),
        };
        Frame { header, body }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.header.len() + self.body.len());
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&self.body);
        out
    }
}

fn trim_ascii(s: &[u8]) -> &[u8] {
    let mut start = 0;
    while start < s.len() && s[start].is_ascii_whitespace() {
        start += 1;
    }
    let mut end = s.len();
    while end > start && s[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    &s[start..end]
}

/// `Content-Length` of a raw header block, if present and well formed.
pub fn content_length(header: &[u8]) -> Option<usize> {
    for line in header.split(|&b| b == b'\n') {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        if !trim_ascii(&line[..colon]).eq_ignore_ascii_case(b"content-length") {
            continue;
        }
        let value = trim_ascii(&line[colon + 1..]);
        if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
            return None;
        }
        return std::str::from_utf8(value)
            .ok()
            .and_then(|s| s.parse::<usize>().ok());
    }
    None
}

/// Byte-surgery on the `Content-Length` value digits only.
fn replace_content_length(header: &[u8], new_len: usize) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    while pos < header.len() {
        let line_end = match header[pos..].iter().position(|&b| b == b'\n') {
            Some(i) => pos + i + 1,
            None => header.len(),
        };
        let line = &header[pos..line_end];
        if let Some(colon) = line.iter().position(|&b| b == b':') {
            if trim_ascii(&line[..colon]).eq_ignore_ascii_case(b"content-length") {
                let rest = &line[colon + 1..];
                let start = rest.iter().position(|b| !b.is_ascii_whitespace())?;
                let mut end = start;
                while end < rest.len() && rest[end].is_ascii_digit() {
                    end += 1;
                }
                if end == start {
                    return None;
                }
                let mut out = Vec::with_capacity(header.len() + 8);
                out.extend_from_slice(&header[..pos + colon + 1 + start]);
                out.extend_from_slice(new_len.to_string().as_bytes());
                out.extend_from_slice(&header[pos + colon + 1 + end..]);
                return Some(out);
            }
        }
        pos = line_end;
    }
    None
}

/// Last resort for a header block that carries no usable `Content-Length`.
fn synthesise_header(header: &[u8], new_len: usize) -> Vec<u8> {
    let keep = if header.ends_with(b"\r\n\r\n") {
        header.len() - 4
    } else if header.ends_with(b"\n\n") {
        header.len() - 2
    } else {
        header.len()
    };
    let mut out = header[..keep].to_vec();
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"Content-Length: ");
    out.extend_from_slice(new_len.to_string().as_bytes());
    out.extend_from_slice(b"\r\n\r\n");
    out
}

fn read_byte<R: Read>(r: &mut R) -> io::Result<Option<u8>> {
    let mut buf = [0u8; 1];
    loop {
        match r.read(&mut buf) {
            Ok(0) => return Ok(None),
            Ok(_) => return Ok(Some(buf[0])),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

fn read_exactly<R: Read>(r: &mut R, n: usize) -> io::Result<Vec<u8>> {
    let mut out = vec![0u8; n];
    let mut filled = 0;
    while filled < n {
        match r.read(&mut out[filled..]) {
            Ok(0) => break,
            Ok(k) => filled += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    out.truncate(filled);
    Ok(out)
}

/// Read one frame. `Ok(None)` means a clean end of stream.
///
/// A malformed or truncated frame is still returned (header and whatever body
/// bytes arrived) so that no bytes are ever swallowed.
pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Option<Frame>> {
    let mut header = Vec::new();
    loop {
        match read_byte(r)? {
            None => {
                if header.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(Frame {
                    header,
                    body: Vec::new(),
                }));
            }
            Some(b) => {
                header.push(b);
                if header.ends_with(b"\r\n\r\n") || header.ends_with(b"\n\n") {
                    break;
                }
                if header.len() > MAX_HEADER_BYTES {
                    break;
                }
            }
        }
    }
    let len = content_length(&header).unwrap_or(0);
    let body = read_exactly(r, len)?;
    Ok(Some(Frame { header, body }))
}

pub fn write_frame<W: Write>(w: &mut W, f: &Frame) -> io::Result<()> {
    w.write_all(&f.header)?;
    w.write_all(&f.body)
}

// ---------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct Rule {
    pub id: String,
    pub zh: String,
    pub re: Regex,
}

#[derive(Debug, Default)]
pub struct Catalog {
    pub diagnostic: Vec<Rule>,
    pub code_action: Vec<Rule>,
    /// Rules dropped because the pattern was invalid or referenced a capture
    /// group that does not exist. Reported once by the caller.
    pub warnings: Vec<String>,
}

impl Catalog {
    pub fn empty() -> Catalog {
        Catalog::default()
    }

    pub fn load(path: &Path) -> Result<Catalog, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
        Catalog::from_value(&value)
    }

    pub fn from_value(v: &Value) -> Result<Catalog, String> {
        if !v.is_object() {
            return Err("catalog root is not a JSON object".to_string());
        }
        let mut warnings = Vec::new();
        let diagnostic = parse_rules(v, "diagnostic", &mut warnings)?;
        let code_action = parse_rules(v, "codeAction", &mut warnings)?;
        Ok(Catalog {
            diagnostic,
            code_action,
            warnings,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.diagnostic.is_empty() && self.code_action.is_empty()
    }
}

fn parse_rules(v: &Value, field: &str, warnings: &mut Vec<String>) -> Result<Vec<Rule>, String> {
    let items = match v.get(field) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(format!("catalog field `{field}` must be an array")),
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            warnings.push(format!("{field}[{idx}]: missing string `id`"));
            continue;
        };
        let Some(pattern) = item.get("pattern").and_then(Value::as_str) else {
            warnings.push(format!("{field}[{idx}] `{id}`: missing string `pattern`"));
            continue;
        };
        let Some(zh) = item.get("zh").and_then(Value::as_str) else {
            warnings.push(format!("{field}[{idx}] `{id}`: missing string `zh`"));
            continue;
        };
        let re = match Regex::new(pattern) {
            Ok(re) => re,
            Err(e) => {
                warnings.push(format!("{field}[{idx}] `{id}`: bad pattern: {e}"));
                continue;
            }
        };
        let names: Vec<&str> = re.capture_names().flatten().collect();
        let missing = placeholders(zh)
            .into_iter()
            .find(|ph| !names.contains(&ph.as_str()));
        if let Some(ph) = missing {
            warnings.push(format!(
                "{field}[{idx}] `{id}`: placeholder ${{{ph}}} has no capture group"
            ));
            continue;
        }
        out.push(Rule {
            id: id.to_string(),
            zh: zh.to_string(),
            re,
        });
    }
    Ok(out)
}

fn placeholders(template: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(i) = rest.find("${") {
        let after = &rest[i + 2..];
        match after.find('}') {
            Some(j) => {
                out.push(after[..j].to_string());
                rest = &after[j + 1..];
            }
            None => break,
        }
    }
    out
}

fn expand(template: &str, caps: &Captures<'_>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        match after.find('}') {
            Some(j) => {
                let name = &after[..j];
                match caps.name(name) {
                    Some(m) => out.push_str(m.as_str()),
                    None => out.push_str(&rest[i..i + 3 + j]),
                }
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// First matching rule wins; the match must cover the whole string, matching
/// the contract's "patterns are fully anchored" requirement.
pub fn translate(rules: &[Rule], text: &str) -> Option<String> {
    for rule in rules {
        let Some(caps) = rule.re.captures(text) else {
            continue;
        };
        let Some(m) = caps.get(0) else { continue };
        if m.start() != 0 || m.end() != text.len() {
            continue;
        }
        return Some(expand(&rule.zh, &caps));
    }
    None
}

/// §11 (supersedes §9.1): a `publishDiagnostics` message is often multi-line —
/// the rustc sentence, then one or more span labels that the catalog can
/// translate too. Every line is matched on its own under the fully anchored
/// rules; a hit replaces its line, a miss keeps that line byte for byte.
/// Splitting on `\n` and rejoining with `\n` preserves the separators exactly,
/// including the empty trailing line of a message ending in `\n`. A `\r` ending
/// a line is not part of the matched text but is put back, so CRLF never
/// degrades to LF. Empty lines (also bare `\r`) are never matched, and a
/// message where no line hits is left untouched so the frame relays as-is.
pub fn translate_message(rules: &[Rule], message: &str) -> Option<String> {
    let mut out = String::with_capacity(message.len());
    let mut changed = false;
    for (i, line) in message.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (text, cr) = match line.strip_suffix('\r') {
            Some(text) => (text, true),
            None => (line, false),
        };
        match if text.is_empty() { None } else { translate(rules, text) } {
            Some(zh) => {
                changed = true;
                out.push_str(&zh);
                if cr {
                    out.push('\r');
                }
            }
            None => out.push_str(line),
        }
    }
    changed.then_some(out)
}

/// §10: `relatedInformation[].message` is translated as a whole string — these
/// are single span labels (`value borrowed here after move`, `original
/// diagnostic`), so §9's line rule (revised to per-line by §11) is deliberately
/// not applied here.
/// Anything that is not an array of objects carrying a string `message`
/// (`null`, another type, non-object elements, missing or non-string `message`)
/// is skipped element by element; the rest of the diagnostic is untouched.
/// A miss leaves the element exactly as it was.
pub fn translate_related(rules: &[Rule], diagnostic: &mut Value) -> bool {
    let Some(items) = diagnostic
        .get_mut("relatedInformation")
        .and_then(Value::as_array_mut)
    else {
        return false;
    };
    let mut changed = false;
    for item in items.iter_mut() {
        let Some(message) = item.get("message").and_then(Value::as_str) else {
            continue;
        };
        let Some(zh) = translate(rules, message) else {
            continue;
        };
        if let Some(obj) = item.as_object_mut() {
            obj.insert("message".to_string(), Value::String(zh));
            changed = true;
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// Unknown-message log
// ---------------------------------------------------------------------------

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// JSONL sink for messages no rule matched, de-duplicated by content hash.
/// Hashes already present in the file are preloaded so restarts do not repeat.
pub struct UnknownLog {
    path: PathBuf,
    seen: HashSet<u64>,
}

impl UnknownLog {
    pub fn open(path: impl Into<PathBuf>) -> UnknownLog {
        let path = path.into();
        let mut seen = HashSet::new();
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.lines() {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    if let Some(h) = v.get("hash").and_then(Value::as_str) {
                        if let Ok(h) = u64::from_str_radix(h, 16) {
                            seen.insert(h);
                        }
                    }
                }
            }
        }
        UnknownLog { path, seen }
    }

    pub fn record(&mut self, kind: &str, text: &str) -> io::Result<()> {
        let hash = fnv1a(text.as_bytes());
        if !self.seen.insert(hash) {
            return Ok(());
        }
        let mut line = serde_json::to_vec(&serde_json::json!({
            "kind": kind,
            "hash": format!("{hash:016x}"),
            "text": text,
        }))
        .map_err(|e| io::Error::new(ErrorKind::Other, e))?;
        line.push(b'\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(&line)?;
        file.flush()
    }
}

// ---------------------------------------------------------------------------
// Rewriting
// ---------------------------------------------------------------------------

fn id_key(v: &Value) -> Option<String> {
    match v.get("id")? {
        Value::Number(n) => Some(format!("n:{n}")),
        Value::String(s) => Some(format!("s:{s}")),
        _ => None,
    }
}

pub struct Rewriter {
    catalog: Option<Catalog>,
    notes: Option<errcodes::ErrorNotes>,
    unknown_log: Option<Mutex<UnknownLog>>,
    pending_code_actions: Mutex<HashSet<String>>,
}

impl Rewriter {
    pub fn new(catalog: Option<Catalog>, unknown_log: Option<UnknownLog>) -> Rewriter {
        Rewriter {
            catalog,
            notes: None,
            unknown_log: unknown_log.map(Mutex::new),
            pending_code_actions: Mutex::new(HashSet::new()),
        }
    }

    /// Error-code notes (`RA_ZH_ERRCODES`); independent of the message catalog.
    pub fn with_notes(mut self, notes: Option<errcodes::ErrorNotes>) -> Rewriter {
        self.notes = notes;
        self
    }

    /// `RA_ZH_DISABLE=1`: no catalog, no log, no rewriting.
    pub fn passthrough() -> Rewriter {
        Rewriter::new(None, None)
    }

    /// Client -> server: remember `textDocument/codeAction` request ids so the
    /// matching response can be recognised. Bytes are never modified.
    pub fn note_request(&self, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else {
            return;
        };
        if v.get("method").and_then(Value::as_str) != Some("textDocument/codeAction") {
            return;
        }
        if let Some(key) = id_key(&v) {
            if let Ok(mut pending) = self.pending_code_actions.lock() {
                pending.insert(key);
            }
        }
    }

    /// Server -> client: `Some(new_body)` only when something was rewritten.
    pub fn rewrite(&self, body: &[u8]) -> Option<Vec<u8>> {
        if self.catalog.is_none() && self.notes.is_none() {
            return None;
        }
        let mut value: Value = serde_json::from_slice(body).ok()?;
        if !self.apply(&mut value) {
            return None;
        }
        serde_json::to_vec(&value).ok()
    }

    fn apply(&self, v: &mut Value) -> bool {
        if v.get("method").is_none()
            && v.get("id").is_some()
            && (v.get("result").is_some() || v.get("error").is_some())
        {
            let Some(catalog) = self.catalog.as_ref() else {
                return false;
            };
            return self.apply_response(v, catalog);
        }

        let method = match v.get("method").and_then(Value::as_str) {
            Some(m) => m.to_string(),
            None => return false,
        };
        match method.as_str() {
            "textDocument/publishDiagnostics" => self.apply_diagnostics(v),
            // `window/showMessage` has no dictionary of its own in the
            // contract; the message-shaped rules are the diagnostic ones.
            // Whole-string matching stays here: §9's first-line rule is scoped
            // to `publishDiagnostics`.
            "window/showMessage" => {
                let Some(catalog) = self.catalog.as_ref() else {
                    return false;
                };
                let Some(message) = v
                    .get("params")
                    .and_then(|params| params.get("message"))
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                else {
                    return false;
                };
                match translate(&catalog.diagnostic, &message) {
                    Some(zh) => match v.get_mut("params").and_then(|p| p.as_object_mut()) {
                        Some(params) => {
                            params.insert("message".to_string(), Value::String(zh));
                            true
                        }
                        None => false,
                    },
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// `message` + `relatedInformation[].message` rewriting (catalog) and
    /// error-code note injection (§8.2) are independent: either may be active on
    /// its own. §10 fixes the order inside one diagnostic — translate the
    /// related labels first, inject our own note second, so the note we append is
    /// never fed back through the rules.
    fn apply_diagnostics(&self, v: &mut Value) -> bool {
        let uri = v
            .get("params")
            .and_then(|params| params.get("uri"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let Some(Value::Array(diagnostics)) = v
            .get_mut("params")
            .and_then(|params| params.get_mut("diagnostics"))
        else {
            return false;
        };
        let mut changed = false;
        for diagnostic in diagnostics.iter_mut() {
            if let Some(catalog) = self.catalog.as_ref() {
                if let Some(message) = diagnostic
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                {
                    match translate_message(&catalog.diagnostic, &message) {
                        Some(zh) => {
                            if let Some(obj) = diagnostic.as_object_mut() {
                                obj.insert("message".to_string(), Value::String(zh));
                                changed = true;
                            }
                        }
                        None => self.log_unknown("diagnostic", &message),
                    }
                }
                if translate_related(&catalog.diagnostic, diagnostic) {
                    changed = true;
                }
            }
            let (Some(notes), Some(uri)) = (self.notes.as_ref(), uri.as_deref()) else {
                continue;
            };
            let Some(code) = errcodes::code_of(diagnostic) else {
                continue;
            };
            let Some(text) = notes.note_for(&code) else {
                continue;
            };
            if errcodes::append_note(diagnostic, uri, text) {
                changed = true;
            }
        }
        changed
    }

    fn apply_response(&self, v: &mut Value, catalog: &Catalog) -> bool {
        let Some(key) = id_key(v) else { return false };
        let tracked = match self.pending_code_actions.lock() {
            Ok(mut pending) => pending.remove(&key),
            Err(_) => false,
        };
        if !tracked {
            return false;
        }
        let Some(Value::Array(items)) = v.get_mut("result") else {
            return false;
        };
        let mut changed = false;
        for item in items.iter_mut() {
            let Some(title) = item.get("title").and_then(Value::as_str).map(str::to_owned) else {
                continue;
            };
            match translate(&catalog.code_action, &title) {
                Some(zh) => {
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("title".to_string(), Value::String(zh));
                        changed = true;
                    }
                }
                None => self.log_unknown("codeAction", &title),
            }
        }
        changed
    }

    fn log_unknown(&self, kind: &str, text: &str) {
        let Some(log) = self.unknown_log.as_ref() else {
            return;
        };
        if let Ok(mut log) = log.lock() {
            if let Err(e) = log.record(kind, text) {
                eprintln!("ra-zh-proxy: RA_ZH_UNKNOWN_LOG is not writable: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pumps
// ---------------------------------------------------------------------------

/// Client -> its stdout are never rewritten; this direction only records ids.
pub fn forward_client_to_server<R: Read, W: Write>(
    input: R,
    output: W,
    rewriter: &Rewriter,
) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut writer = BufWriter::new(output);
    while let Some(frame) = read_frame(&mut reader)? {
        rewriter.note_request(&frame.body);
        write_frame(&mut writer, &frame)?;
        writer.flush()?;
    }
    writer.flush()
}

pub fn forward_server_to_client<R: Read, W: Write>(
    input: R,
    output: W,
    rewriter: &Rewriter,
) -> io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut writer = BufWriter::new(output);
    while let Some(frame) = read_frame(&mut reader)? {
        let frame = match rewriter.rewrite(&frame.body) {
            Some(body) => frame.with_body(body),
            None => frame,
        };
        write_frame(&mut writer, &frame)?;
        writer.flush()?;
    }
    writer.flush()
}

// ---------------------------------------------------------------------------
// §12: command-line passthrough
//
// The official `rust-lang.rust-analyzer` extension runs `<server.path> --version`
// (through `execFile`, merged with `server.extraEnv`) and refuses to start the
// server unless that exits 0. Any non-empty argument vector therefore turns the
// proxy into a plain exec relay: the arguments go to the real rust-analyzer
// untouched, all three standard streams pass through, and the child's exit code
// is the proxy's exit code. No framing, no catalog, no rewriting.
// ---------------------------------------------------------------------------

/// Sidecar file next to the proxy executable: first line is the real server path.
pub const SIDECAR_FILE: &str = "ra-zh-server.txt";

const EXTENSION_DIR_PREFIX: &str = "rust-lang.rust-analyzer-";

/// Where a forwarded server path came from, for the stderr report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerSource {
    Env,
    Sidecar,
    ExtensionScan,
}

impl ServerSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ServerSource::Env => "RA_ZH_SERVER",
            ServerSource::Sidecar => SIDECAR_FILE,
            ServerSource::ExtensionScan => "installed rust-lang.rust-analyzer extension",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Resolution {
    pub path: Option<PathBuf>,
    pub source: ServerSource,
    /// Non-fatal problems (unusable sidecar content, empty file, ...).
    pub warnings: Vec<String>,
}

pub fn sidecar_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join(SIDECAR_FILE)
}

/// First non-empty line of the sidecar file. Unreadable file or empty content
/// yields `None` — a sidecar that cannot be used is skipped, never fatal.
pub fn read_sidecar(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// A candidate must exist, be a regular file, and be executable (unix bit).
/// Anything else is skipped instead of being handed to `Command::spawn`.
pub fn is_usable_server(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    true
}

/// Numeric version of `rust-lang.rust-analyzer-0.3.3146-linux-x64` -> `[0,3,3146]`.
/// A name without a leading numeric version part yields `None` (skipped), which
/// is also what keeps `rust-lang.rust-analyzer-zh.rust-analyzer-zh-0.1.0` out.
pub fn version_of_extension_dir(name: &str) -> Option<Vec<u64>> {
    let rest = name.strip_prefix(EXTENSION_DIR_PREFIX)?;
    let version: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let parts: Vec<u64> = version
        .split('.')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<u64>>>()?;
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

fn version_greater(a: &[u64], b: &[u64]) -> bool {
    let len = a.len().max(b.len());
    for i in 0..len {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// Highest-version rust-analyzer under one `.../extensions` directory.
/// Missing directory, unreadable directory, undecodable entry names and
/// non-executable candidates are all skipped — this never panics.
pub fn scan_extension_root(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<(Vec<u64>, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(version) = version_of_extension_dir(name) else {
            continue;
        };
        let candidate = entry.path().join("server").join("rust-analyzer");
        if !is_usable_server(&candidate) {
            continue;
        }
        if best
            .as_ref()
            .map_or(true, |(best_version, _)| version_greater(&version, best_version))
        {
            best = Some((version, candidate));
        }
    }
    best.map(|(_, path)| path)
}

pub fn scan_extension_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    roots.iter().find_map(|root| scan_extension_root(root))
}

/// `$HOME/.vscode/extensions` and `$HOME/.vscode-server/extensions`.
pub fn default_extension_roots(home: Option<&Path>) -> Vec<PathBuf> {
    match home {
        Some(home) => vec![
            home.join(".vscode").join("extensions"),
            home.join(".vscode-server").join("extensions"),
        ],
        None => Vec::new(),
    }
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// §12.3 resolution order: `RA_ZH_SERVER` -> `<exe_dir>/ra-zh-server.txt` ->
/// highest-version installed official extension.
pub fn resolve_forward_server(
    env_value: Option<&str>,
    exe_dir: Option<&Path>,
    extension_roots: &[PathBuf],
) -> Resolution {
    let mut warnings = Vec::new();

    if let Some(raw) = env_value.filter(|v| !v.trim().is_empty()) {
        let path = PathBuf::from(raw.trim());
        return Resolution {
            path: Some(path),
            source: ServerSource::Env,
            warnings,
        };
    }

    if let Some(dir) = exe_dir {
        let sidecar = sidecar_path(dir);
        if let Some(line) = read_sidecar(&sidecar) {
            let path = PathBuf::from(&line);
            if is_usable_server(&path) {
                return Resolution {
                    path: Some(path),
                    source: ServerSource::Sidecar,
                    warnings,
                };
            }
            warnings.push(format!(
                "`{}` names `{line}`, which is not an executable file; falling back to the extension scan",
                sidecar.display()
            ));
        }
    }

    Resolution {
        path: scan_extension_roots(extension_roots),
        source: ServerSource::ExtensionScan,
        warnings,
    }
}

/// Forward mode entry point: resolve, exec, relay. Returns the exit code.
pub fn forward_mode(args: &[OsString]) -> i32 {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let env_value = std::env::var("RA_ZH_SERVER").ok();
    let roots = default_extension_roots(home_dir().as_deref());

    let resolution = resolve_forward_server(env_value.as_deref(), exe_dir.as_deref(), &roots);
    for warning in &resolution.warnings {
        eprintln!("ra-zh-proxy: {warning}");
    }

    let Some(server) = resolution.path else {
        eprintln!(
            "ra-zh-proxy: no real rust-analyzer found for argument passthrough \
             (tried RA_ZH_SERVER, `{SIDECAR_FILE}` next to the proxy, and the installed \
             rust-lang.rust-analyzer extension); refusing to run `{}`",
            args.join(OsStr::new(" ")).to_string_lossy()
        );
        return 1;
    };

    match Command::new(&server).args(args).status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("ra-zh-proxy: cannot start `{}`: {e}", server.display());
            1
        }
    }
}
