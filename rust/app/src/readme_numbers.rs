//! Every README number is an allowed constant or traces to a derived JSON at displayed precision.

use std::path::Path;

use serde_json::Value;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// Non-result constants. Anything else in the README must come from the derived JSON files.
const ALLOWED: &[(f64, &str)] = &[
    (2018.0, "COSCO sample start (2018 Q3)"),
    (
        2020.0,
        "Maersk sample start (2020 Q4); start of the excluded window",
    ),
    (2021.0, "freight spike year"),
    (2022.0, "freight spike year; end of the excluded window"),
    (3.0, "quarter number (Q3); 3-print lag robustness"),
    (4.0, "quarter number (Q4)"),
    (5.0, "cutoff, trading days before results"),
    (1.0, "cutoff robustness; alpha 1.0"),
    (2.0, "cutoff robustness; 2 TEU per FFE"),
    (10.0, "cutoff robustness; H.10 series name"),
    (6.0, "freight lags"),
    (9.0, "lag robustness"),
    (8.0, "burn-in quarters"),
    (25.0, "bps cost per side"),
    (150.0, "case-study sample threshold"),
    (200.0, "placebo draws"),
    (10000.0, "bootstrap resamples"),
    (1e-6, "Yahoo re-fetch float noise"),
    (0.001, "p-value threshold in the results table"),
    (
        11.0,
        "robustness configs including the headline (checked below)",
    ),
    (95.0, "confidence level in percent"),
];

fn leaves(node: &Value, out: &mut Vec<f64>) {
    match node {
        Value::Object(map) => map.values().for_each(|v| leaves(v, out)),
        Value::Array(items) => items.iter().for_each(|v| leaves(v, out)),
        Value::Number(n) => out.extend(n.as_f64()),
        _ => {}
    }
}

/// Drops every `open ... close` span, `close` included; an unclosed span runs to the end.
fn strip_spans(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(open) {
        out.push_str(&rest[..i]);
        let after = &rest[i + open.len()..];
        rest = after.find(close).map_or("", |j| &after[j + close.len()..]);
    }
    out + rest
}

/// `\d{4}-\d{2}(-\d{2})?`: ISO dates and months, which are not results.
fn strip_dates(text: &str) -> String {
    let b = text.as_bytes();
    let digits =
        |at: usize, n: usize| at + n <= b.len() && b[at..at + n].iter().all(u8::is_ascii_digit);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if digits(i, 4) && b.get(i + 4) == Some(&b'-') && digits(i + 5, 2) {
            i += 7;
            if b.get(i) == Some(&b'-') && digits(i + 1, 2) {
                i += 3;
            }
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).expect("only ASCII was removed")
}

/// `\d+(?:\.\d+)?(?:e-?\d+)?` over the prose, with code, pictures, badges and link targets removed.
fn readme_numbers(text: &str) -> Vec<String> {
    let text = strip_spans(text, "```", "```"); // code and Mermaid blocks
    let text = strip_spans(&text, "<picture>", "</picture>");
    let text: String = text
        .split_inclusive('\n')
        .map(|line| if line.starts_with("[![") { "\n" } else { line }) // badge and screenshot lines
        .collect();
    let text = strip_spans(&text, "](", ")"); // link targets
    let text = strip_spans(&text, "`", "`"); // inline code
    let text = strip_dates(&text)
        .replace("Apache-2.0", "")
        .replace(',', "");

    let b = text.as_bytes();
    let run = |mut at: usize| {
        while at < b.len() && b[at].is_ascii_digit() {
            at += 1;
        }
        at
    };
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut end = run(i);
        if b.get(end) == Some(&b'.') && b.get(end + 1).is_some_and(u8::is_ascii_digit) {
            end = run(end + 1);
        }
        if b.get(end) == Some(&b'e') {
            let sign = usize::from(b.get(end + 1) == Some(&b'-'));
            if b.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) {
                end = run(end + 1 + sign);
            }
        }
        tokens.push(text[i..end].to_string());
        i = end;
    }
    tokens
}

/// Python's `round(x, places)`: the decimal nearest the binary value, ties to even.
fn round(x: f64, places: usize) -> f64 {
    format!("{x:.places$}")
        .parse()
        .expect("a formatted float parses")
}

#[test]
fn every_readme_number_is_traceable() {
    let derived = Path::new(ROOT).join("research/data/derived");
    let files = [
        "accuracy.json",
        "backtest_summary.json",
        "robustness.json",
        "mechanism.json",
    ];
    let docs: Vec<Value> = files
        .iter()
        .map(|f| crate::json::read_file(&derived.join(f)).expect("derived outputs are committed"))
        .collect();
    assert_eq!(docs[2]["configs"].as_array().map(Vec::len), Some(11));
    let mut pool = Vec::new();
    for doc in &docs {
        leaves(doc, &mut pool);
    }
    let pool: Vec<f64> = pool
        .iter()
        .flat_map(|x| [x.abs(), x.abs() * 100.0])
        .collect();

    let readme = std::fs::read_to_string(Path::new(ROOT).join("README.md")).expect("README.md");
    let untraced: Vec<String> = readme_numbers(&readme)
        .into_iter()
        .filter(|token| {
            let places = token.split_once('.').map_or(0, |(_, frac)| frac.len());
            let value: f64 = token.parse().expect("tokens are numbers");
            !ALLOWED.iter().any(|&(allowed, _)| allowed == value)
                && !pool.iter().any(|&x| round(x, places) == value)
        })
        .collect();
    assert!(
        untraced.is_empty(),
        "README numbers with no source: {untraced:?}"
    );
}

#[test]
fn tokenizer_matches_the_python_regex() {
    let text = "a 1,234 b 3.5e-6 c `9` d [x](http://7) e 2024-01-31 f 12.x g 4e h 2025-03";
    assert_eq!(readme_numbers(text), ["1234", "3.5e-6", "12", "4"]);
}
