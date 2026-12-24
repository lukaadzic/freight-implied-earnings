//! Loaders for the raw downloads and the hand-verified fundamentals, mirroring
//! `fundamentals.py`, `freight.py` and `market.py`.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::date::Date;
use crate::num;

pub type Result<T> = std::result::Result<T, String>;

pub const RAW_DIR: &str = "research/data/raw";
pub const FUNDAMENTALS_DIR: &str = "research/data/fundamentals";
pub const FREIGHT_SERIES: &str = "PCU483111483111";

/// carrier -> (Yahoo symbol, quote currency), in `market.LISTINGS` order.
pub const LISTINGS: [(&str, &str, &str); 4] = [
    ("maersk", "MAERSK-B.CO", "DKK"),
    ("hapag-lloyd", "HLAG.DE", "EUR"),
    ("zim", "ZIM", "USD"),
    ("cosco", "1919.HK", "HKD"),
];

/// currency -> (FRED series, true when it quotes units of currency per USD).
const FX_SERIES: [(&str, &str, bool); 4] = [
    ("DKK", "DEXDNUS", true),
    ("EUR", "DEXUSEU", false),
    ("CNY", "DEXCHUS", true),
    ("HKD", "DEXHKUS", true),
];

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

pub struct Fx {
    pub currency: &'static str,
    pub date: Date,
    pub usd_per_unit: f64,
}

/// USD per one unit of currency. FRED's "." missing markers are dropped, not filled.
pub fn load_fx(raw: &Path) -> Result<Vec<Fx>> {
    let mut out = Vec::new();
    for (currency, series, per_usd) in FX_SERIES {
        let path = raw.join("fx").join(format!("{series}.csv"));
        for line in read(&path)?.lines().skip(1) {
            let Some((date, rate)) = line.split_once(',') else {
                continue;
            };
            let Ok(rate) = rate.trim().parse::<f64>() else {
                continue;
            };
            if rate.is_nan() {
                continue;
            }
            let date = Date::parse(date)
                .ok_or_else(|| format!("{}: bad date {date:?}", path.display()))?;
            let usd_per_unit = if per_usd { 1.0 / rate } else { rate };
            out.push(Fx {
                currency,
                date,
                usd_per_unit,
            });
        }
    }
    Ok(out)
}

#[derive(Clone, Copy)]
pub struct Price {
    pub carrier: &'static str,
    pub date: Date,
    pub adj_close_usd: f64,
}

/// Adjusted closes in USD. Each close uses the same-day FX rate, else the most recent earlier one,
/// never a later one, so it is not lookahead. Days with no close are absent, not filled.
pub fn load_prices(raw: &Path, fx: &[Fx]) -> Result<Vec<Price>> {
    let mut out = Vec::new();
    for (carrier, symbol, currency) in LISTINGS {
        let path = raw.join("prices").join(format!("{symbol}.json"));
        let chart = read_json(&path)?;
        let result = &chart["chart"]["result"][0];
        let bad = || format!("{}: unexpected chart layout", path.display());
        let offset = result["meta"]["gmtoffset"].as_i64().ok_or_else(bad)?;
        let stamps = result["timestamp"].as_array().ok_or_else(bad)?;
        let closes = result["indicators"]["adjclose"][0]["adjclose"]
            .as_array()
            .ok_or_else(bad)?;
        let mut days: Vec<(Date, f64)> = Vec::new();
        for (stamp, close) in stamps.iter().zip(closes) {
            let Some(close) = close.as_f64() else {
                continue;
            };
            days.push((
                Date::from_unix(stamp.as_i64().ok_or_else(bad)?, offset),
                close,
            ));
        }
        days.sort_by_key(|d| d.0);
        let mut rates: Vec<(Date, f64)> = fx
            .iter()
            .filter(|r| r.currency == currency)
            .map(|r| (r.date, r.usd_per_unit))
            .collect();
        rates.sort_by_key(|r| r.0);
        for (date, close) in days {
            // pandas merge_asof, direction backward: the last rate dated on or before the close
            let rate = if currency == "USD" {
                1.0
            } else {
                match rates.partition_point(|r| r.0 <= date) {
                    0 => continue,
                    i => rates[i - 1].1,
                }
            };
            out.push(Price {
                carrier,
                date,
                adj_close_usd: close * rate,
            });
        }
    }
    out.sort_by(|a, b| (a.carrier, a.date).cmp(&(b.carrier, b.date)));
    if let Some(w) = out
        .windows(2)
        .find(|w| (w[0].carrier, w[0].date) == (w[1].carrier, w[1].date))
    {
        return Err(format!(
            "prices: duplicate rows for {} {}",
            w[0].carrier, w[0].date
        ));
    }
    Ok(out)
}

pub struct Freight {
    pub obs_date: Date,
    pub pub_date: Date,
    pub value: f64,
}

/// First published value per observation month, dated by the vintage that first carried it.
/// ALFRED's earliest vintage is a backfill of history, not a release, so observations first seen
/// there are dropped.
pub fn load_freight(raw: &Path) -> Result<Vec<Freight>> {
    let path = raw.join("freight").join(format!("{FREIGHT_SERIES}.json"));
    if !path.exists() {
        return Err(format!(
            "no freight vintages in {}; run `make data`",
            raw.join("freight").display()
        ));
    }
    let doc = read_json(&path)?;
    let bad = || format!("{}: unexpected observations layout", path.display());
    let mut rows = Vec::new();
    for obs in doc["observations"].as_array().ok_or_else(bad)? {
        let value = obs["value"].as_str().ok_or_else(bad)?;
        if value == "." {
            continue;
        }
        let date = |key: &str| obs[key].as_str().and_then(Date::parse).ok_or_else(bad);
        let value = value
            .parse::<f64>()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        rows.push(Freight {
            obs_date: date("date")?,
            pub_date: date("realtime_start")?,
            value,
        });
    }
    rows.sort_by_key(|r| (r.obs_date, r.pub_date));
    rows.dedup_by_key(|r| r.obs_date);
    if let Some(first) = rows.iter().map(|r| r.pub_date).min() {
        rows.retain(|r| r.pub_date > first);
    }
    Ok(rows)
}

pub struct Fundamental {
    pub carrier: String,
    pub fiscal_period_end: Date,
    pub report_date: Date,
    pub revenue_usd: f64,
    pub volume_teu: f64,
}

const RAW_COLUMNS: [&str; 11] = [
    "carrier",
    "fiscal_period_end",
    "report_date",
    "revenue_basis",
    "revenue_local",
    "ebit_local",
    "volume",
    "volume_unit",
    "reported_currency",
    "source_url",
    "note",
];

fn number(s: &str) -> std::result::Result<f64, std::num::ParseFloatError> {
    if s.is_empty() {
        Ok(f64::NAN)
    } else {
        s.parse()
    }
}

/// Every `*.csv` in the fundamentals folder, sorted by carrier and period. Each non-USD row is
/// converted at the simple average of the daily rates over its fiscal quarter.
pub fn load_fundamentals(fx: &[Fx], dir: &Path) -> Result<Vec<Fundamental>> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "csv"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(format!("no fundamentals CSVs in {}", dir.display()));
    }
    let mut out = Vec::new();
    for path in files {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut reader = csv::Reader::from_path(&path).map_err(|e| format!("{name}: {e}"))?;
        let header: Vec<String> = reader
            .headers()
            .map_err(|e| format!("{name}: {e}"))?
            .iter()
            .map(String::from)
            .collect();
        if header != RAW_COLUMNS {
            return Err(format!(
                "{name}: columns must be {RAW_COLUMNS:?}, got {header:?}"
            ));
        }
        let mut seen = Vec::new();
        for (i, record) in reader.records().enumerate() {
            let record = record.map_err(|e| format!("{name}: {e}"))?;
            let row = i + 2; // 1-based, after the header line
            let field = |c: usize| record.get(c).unwrap_or("").trim();
            let fail = |message: &str| Err(format!("{name} row {row}: {message}"));
            for (c, column) in RAW_COLUMNS.iter().enumerate() {
                if [0, 1, 2, 3, 8, 9].contains(&c) && field(c).is_empty() {
                    return fail(&format!("{column} is empty"));
                }
            }
            if field(0) != stem {
                return fail(&format!("carrier must equal the file name {stem:?}"));
            }
            if !["segment", "group"].contains(&field(3)) {
                return fail("revenue_basis must be segment or group");
            }
            let date = |c: usize| {
                Date::parse(field(c)).ok_or_else(|| format!("{name}: bad date {:?}", field(c)))
            };
            let (end, report) = (date(1)?, date(2)?);
            let parsed = (number(field(4)), number(field(6)));
            let (Ok(revenue_local), Ok(volume)) = parsed else {
                return Err(format!("{name}: unable to parse a number in row {row}"));
            };
            if report <= end {
                return fail("report_date must follow period end");
            }
            if revenue_local <= 0.0 {
                return fail("revenue must be positive");
            }
            if seen.contains(&end) {
                return fail("duplicate carrier and period");
            }
            seen.push(end);
            let unit = field(7);
            let per_unit = match unit {
                "TEU" => 1.0,
                "FFE" => 2.0,
                "" if volume.is_nan() => f64::NAN,
                _ => return fail("volume_unit must be TEU or FFE"),
            };
            let currency = field(8);
            let fx_rate = if currency == "USD" {
                1.0
            } else {
                let rates: Vec<f64> = fx
                    .iter()
                    .filter(|r| r.currency == currency && r.date.quarter() == end.quarter())
                    .map(|r| r.usd_per_unit)
                    .collect();
                if rates.is_empty() {
                    return Err(format!(
                        "no {currency} fx rates in the quarter ending {end}"
                    ));
                }
                num::mean(&rates)
            };
            out.push(Fundamental {
                carrier: stem.clone(),
                fiscal_period_end: end,
                report_date: report,
                revenue_usd: revenue_local * 1e6 * fx_rate,
                volume_teu: volume * per_unit,
            });
        }
    }
    out.sort_by(|a, b| (&a.carrier, a.fiscal_period_end).cmp(&(&b.carrier, b.fiscal_period_end)));
    Ok(out)
}
