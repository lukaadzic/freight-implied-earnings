//! Write dashboard/src/data.json from research/data/derived. Mirrors `export.py`.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::data::Result;
use crate::date::Date;
use crate::json::{self, float};
use crate::{model, table};

const OUT: &str = "dashboard/src/data.json";
const MODELS: [&str; 3] = ["dl", "naive", "seasonal"];

/// Round floats to 6 significant digits.
fn compact(value: Value) -> Value {
    match value {
        Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(f64::NAN);
            // float(f"{x:.6g}"); Rust's exact formatting also rounds ties to even
            float(format!("{x:.5e}").parse().unwrap_or(x))
        }
        Value::Array(items) => Value::Array(items.into_iter().map(compact).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, compact(v))).collect())
        }
        other => other,
    }
}

fn read_json(name: &str) -> Result<Value> {
    let path = Path::new(table::DERIVED_DIR).join(name);
    if path.exists() {
        json::read_file(&path)
    } else {
        Ok(Value::Null)
    }
}

/// A derived CSV as rows keyed by column name.
fn read_csv(name: &str) -> Result<Vec<HashMap<String, String>>> {
    let path = Path::new(table::DERIVED_DIR).join(format!("{name}.csv"));
    let err = |e: csv::Error| format!("{}: {e}", path.display());
    let mut reader = csv::Reader::from_path(&path).map_err(err)?;
    reader.deserialize().map(|r| r.map_err(err)).collect()
}

fn cell<T: std::str::FromStr>(row: &HashMap<String, String>, column: &str) -> Result<T> {
    row.get(column)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("bad or missing {column} in {row:?}"))
}

fn date(row: &HashMap<String, String>, column: &str) -> Result<Date> {
    row.get(column)
        .and_then(|v| Date::parse(v))
        .ok_or_else(|| format!("bad or missing {column} in {row:?}"))
}

fn carrier_block(
    carrier: &str,
    panel: &[HashMap<String, String>],
    nowcasts: &[model::Nowcast],
) -> Result<Value> {
    let mut actual = Vec::new();
    for row in panel
        .iter()
        .filter(|r| r.get("carrier").is_some_and(|c| c == carrier))
    {
        actual.push((
            date(row, "fiscal_period_end")?,
            cell::<f64>(row, "revenue_usd")?,
            cell::<f64>(row, "rate_per_teu_usd")?,
        ));
    }
    actual.sort_by_key(|a| a.0);
    // the pivot: one row per period, null (pandas NaN) where a model has no nowcast
    let mut oos: BTreeMap<Date, HashMap<&str, (f64, f64)>> = BTreeMap::new();
    for n in nowcasts.iter().filter(|n| n.carrier == carrier) {
        oos.entry(n.fiscal_period_end)
            .or_default()
            .insert(n.model, (n.revenue_pred_usd, n.rate_per_teu_pred_usd));
    }
    let column = |m: &str, pick: fn(&(f64, f64)) -> f64| -> Value {
        oos.values()
            .map(|p| p.get(m).map_or(Value::Null, |v| float(pick(v))))
            .collect()
    };
    let mut block = json!({"period": oos.keys().map(|d| d.to_string()).collect::<Vec<_>>()});
    for m in MODELS {
        block[format!("revenue_{m}")] = column(m, |p| p.0);
    }
    for m in MODELS {
        block[format!("rate_{m}")] = column(m, |p| p.1);
    }
    Ok(json!({
        "id": carrier,
        "actual": {
            "period": actual.iter().map(|a| a.0.to_string()).collect::<Vec<_>>(),
            "revenue": actual.iter().map(|a| float(a.1)).collect::<Vec<_>>(),
            "rate": actual.iter().map(|a| float(a.2)).collect::<Vec<_>>(),
        },
        "oos": block,
    }))
}

pub fn run() -> Result<()> {
    let panel = read_csv("panel")?;
    let nowcasts = model::read_table()?;
    let book = read_csv("backtest")?;
    let accuracy = read_json("accuracy.json")?;
    let mut carriers: Vec<&str> = nowcasts.iter().map(|n| n.carrier.as_str()).collect();
    carriers.sort();
    carriers.dedup();
    let blocks: Vec<Value> = carriers
        .iter()
        .map(|c| carrier_block(c, &panel, &nowcasts))
        .collect::<Result<_>>()?;
    let entries = book
        .iter()
        .map(|r| date(r, "entry_date"))
        .collect::<Result<Vec<_>>>()?;
    let exits = book
        .iter()
        .map(|r| date(r, "exit_date"))
        .collect::<Result<Vec<_>>>()?;
    let mut backtest = read_json("backtest_summary.json")?;
    backtest["first_entry"] = json!(entries.iter().min().map(Date::to_string));
    backtest["last_exit"] = json!(exits.iter().max().map(Date::to_string));
    let data = json!({
        "sample": accuracy["sample"],
        "carriers": blocks,
        "accuracy": {"revenue": accuracy["revenue"], "rate_per_teu": accuracy["rate_per_teu"]},
        "backtest": backtest,
        "robustness": read_json("robustness.json")?,
        "mechanism": read_json("mechanism.json")?,
    });
    let text = json::dumps_compact(&compact(data)) + "\n";
    let parent = Path::new(OUT).parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    std::fs::write(OUT, &text).map_err(|e| format!("{OUT}: {e}"))?;
    println!("wrote {OUT} ({} bytes)", text.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_rounds_like_python_6g() {
        // float(f"{x:.6g}") in Python, ties to even included
        let v = compact(json!([0.123456789, 1234565.0, 1234575.0, 25, 1e-07]));
        assert_eq!(
            json::dumps_compact(&v),
            "[0.123457,1234560.0,1234580.0,25,1e-07]"
        );
    }
}
