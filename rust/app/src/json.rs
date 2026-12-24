//! JSON written the way Python's `json.dumps(obj, indent=2, sort_keys=True)` writes it, so the
//! derived files diff cleanly against the ones the Python pipeline committed.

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

pub fn dumps(value: &Value) -> String {
    let mut out = String::new();
    write(value, 0, &mut out);
    out
}

pub fn write_file(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, dumps(value) + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

fn write(value: &Value, depth: usize, out: &mut String) {
    let pad = |depth: usize| "  ".repeat(depth);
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
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad(depth + 1));
                write(item, depth + 1, out);
            }
            out.push('\n');
            out.push_str(&pad(depth));
            out.push(']');
        }
        Value::Object(map) if map.is_empty() => out.push_str("{}"),
        Value::Object(map) => {
            // serde_json's Map is a BTreeMap here, so keys come out sorted like sort_keys=True
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                out.push_str(if i == 0 { "\n" } else { ",\n" });
                out.push_str(&pad(depth + 1));
                string(key, out);
                out.push_str(": ");
                write(item, depth + 1, out);
            }
            out.push('\n');
            out.push_str(&pad(depth));
            out.push('}');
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
}
