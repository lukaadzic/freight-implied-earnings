//! JSON written the way Python's `json.dumps` writes it, so the derived files and the dashboard
//! data diff cleanly against the ones the Python pipeline committed.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use crate::data::Result;
use crate::num;

pub type Object = Map<String, Value>;

/// A float as a JSON value. serde_json has no NaN or infinity, so those go through as a marker
/// string that `dumps` writes the way Python does.
pub fn float(x: f64) -> Value {
    match serde_json::Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None if x.is_nan() => Value::String(format!("{MARK}NaN")),
        None if x > 0.0 => Value::String(format!("{MARK}Infinity")),
        None => Value::String(format!("{MARK}-Infinity")),
    }
}

const MARK: char = '\u{0}';

/// `json.dumps(value, indent=2, sort_keys=True)`.
pub fn dumps(value: &Value) -> String {
    let mut out = String::new();
    write(value, Some(0), &mut out);
    out
}

/// `json.dumps(value, separators=(",", ":"))`: no whitespace, keys in insertion order.
pub fn dumps_compact(value: &Value) -> String {
    let mut out = String::new();
    write(value, None, &mut out);
    out
}

pub fn write_file(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, dumps(value) + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

pub fn read_file(path: &Path) -> Result<Value> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `depth` is the indent level when pretty-printing, `None` for compact output.
fn write(value: &Value, depth: Option<usize>, out: &mut String) {
    let separate = |out: &mut String, first: bool| {
        if !first {
            out.push(',');
        }
        if let Some(d) = depth {
            out.push('\n');
            out.push_str(&"  ".repeat(d + 1));
        }
    };
    let close = |out: &mut String, bracket: char| {
        if let Some(d) = depth {
            out.push('\n');
            out.push_str(&"  ".repeat(d));
        }
        out.push(bracket);
    };
    let inner = depth.map(|d| d + 1);
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match n.as_f64() {
            Some(x) if n.is_f64() => out.push_str(&num::repr(x)),
            _ => out.push_str(&n.to_string()),
        },
        Value::String(s) if s.starts_with(MARK) => out.push_str(&s[1..]),
        Value::String(s) => string(s, out),
        Value::Array(items) if items.is_empty() => out.push_str("[]"),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                separate(out, i == 0);
                write(item, inner, out);
            }
            close(out, ']');
        }
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if depth.is_some() {
                entries.sort_by_key(|e| e.0); // sort_keys=True
            }
            out.push('{');
            for (i, (key, item)) in entries.into_iter().enumerate() {
                separate(out, i == 0);
                string(key, out);
                out.push_str(if depth.is_some() { ": " } else { ":" });
                write(item, inner, out);
            }
            close(out, '}');
        }
    }
}

/// Python's default `ensure_ascii=True` escaping.
fn string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_python_dumps() {
        let mut v = json!({"b": [1, 2.0, null], "a": {}, "c": "é", "d": []});
        v["e"] = float(f64::NAN);
        v["f"] = float(1e-05);
        v["g"] = float(f64::NEG_INFINITY);
        let want = "{\n  \"a\": {},\n  \"b\": [\n    1,\n    2.0,\n    null\n  ],\n  \"c\": \"\\u00e9\",\n  \"d\": [],\n  \"e\": NaN,\n  \"f\": 1e-05,\n  \"g\": -Infinity\n}";
        assert_eq!(dumps(&v), want);
    }

    #[test]
    fn compact_keeps_insertion_order() {
        let v = json!({"b": [1, 2.5], "a": {"z": null, "y": "x"}});
        assert_eq!(dumps_compact(&v), r#"{"b":[1,2.5],"a":{"z":null,"y":"x"}}"#);
    }
}
