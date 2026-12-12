//! Error-code notes (`catalog/error-codes-zh.json`, ARCHITECTURE.md §8.1/§8.2).
//!
//! The table maps `E0xxx` to a Chinese title and optional explanation. A note is
//! appended to `relatedInformation` of a diagnostic that carries such a code;
//! `message` itself is never touched here.

use std::collections::HashMap;
use std::path::Path;

use serde_json::{json, Value};

/// Rendered note text per error code, pre-built once at load time.
#[derive(Debug, Default)]
pub struct ErrorNotes {
    notes: HashMap<String, String>,
    /// Entries dropped because they were unusable. Reported once by the caller.
    pub warnings: Vec<String>,
}

impl ErrorNotes {
    pub fn load(path: &Path) -> Result<ErrorNotes, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
        ErrorNotes::from_value(&value)
    }

    pub fn from_value(v: &Value) -> Result<ErrorNotes, String> {
        let Some(codes) = v.get("codes") else {
            return Err("error-code table has no `codes` field".to_string());
        };
        let Value::Object(codes) = codes else {
            return Err("error-code table `codes` must be a JSON object".to_string());
        };
        let mut notes = HashMap::new();
        let mut warnings = Vec::new();
        for (code, entry) in codes {
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty());
            let Some(title) = title else {
                warnings.push(format!("codes.`{code}`: missing non-empty `title`"));
                continue;
            };
            let explanation = entry
                .get("explanation")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|e| !e.is_empty());
            // `<title>：<explanation>（<code>）`, degrading to `<title>（<code>）`.
            let text = match explanation {
                Some(explanation) => format!("{title}：{explanation}（{code}）"),
                None => format!("{title}（{code}）"),
            };
            notes.insert(code.clone(), text);
        }
        Ok(ErrorNotes { notes, warnings })
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn note_for(&self, code: &str) -> Option<&str> {
        self.notes.get(code).map(String::as_str)
    }
}

/// `RA_ZH_ERRCODE_NOTES`: only `0` turns the injection off; anything else, or an
/// unset variable, keeps it on.
pub fn notes_enabled(raw: Option<&str>) -> bool {
    !matches!(raw.map(str::trim), Some("0"))
}

/// The `code` of a diagnostic, in every shape a server has been seen to emit:
/// `"E0308"`, `{"value":"E0308"}`, and an object that also carries `target`
/// (LSP `CodeDescription`). Integer codes are not error codes.
pub fn code_of(diagnostic: &Value) -> Option<String> {
    let code = match diagnostic.get("code")? {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Object(obj) => match obj.get("value")? {
            Value::String(s) => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        },
        _ => None,
    };
    code.filter(|c| !c.is_empty())
}

/// Append `text` as a `relatedInformation` item pointing at this diagnostic's
/// own file (`uri`) and range. Returns true only when an item was appended:
/// an existing identical `message` makes this a no-op (idempotent), and a
/// `relatedInformation` that is present but not an array is left alone.
pub fn append_note(diagnostic: &mut Value, uri: &str, text: &str) -> bool {
    let Some(range) = diagnostic.get("range").filter(|r| r.is_object()).cloned() else {
        return false;
    };
    let item = json!({
        "location": { "uri": uri, "range": range },
        "message": text,
    });
    let Some(obj) = diagnostic.as_object_mut() else {
        return false;
    };
    match obj.get_mut("relatedInformation") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            let duplicate = items
                .iter()
                .any(|i| i.get("message").and_then(Value::as_str) == Some(text));
            if duplicate {
                return false;
            }
            items.push(item);
            return true;
        }
        Some(_) => return false,
    }
    obj.insert("relatedInformation".to_string(), Value::Array(vec![item]));
    true
}
