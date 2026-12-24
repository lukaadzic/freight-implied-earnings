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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    /// A scratch directory per test, removed on drop so a failing assert cleans up too.
    struct Tmp(PathBuf);

    impl Tmp {
        fn new(test: &str) -> Tmp {
            let dir = std::env::temp_dir().join(format!("nowcast-{}-{test}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }

        fn write(&self, rel: &str, body: &str) {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    fn err<T>(r: Result<T>) -> String {
        r.err().expect("expected an error")
    }

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs()
    }

    // fundamentals.py

    const HEADER: &str = "carrier,fiscal_period_end,report_date,revenue_basis,revenue_local,\
                          ebit_local,volume,volume_unit,reported_currency,source_url,note";
    const URL: &str = "https://example.com/q";
    const OK: &str = "ACME,2025-03-31,2025-05-15,group,1000,100,10,TEU,USD,https://example.com/q,";

    fn q2() -> String {
        OK.replace("03-31", "06-30").replace("05-15", "08-15")
    }

    /// Q1 2025 EUR mean is (1.00 + 1.10 + 1.20) / 3 = 1.10. The rows on 2024-12-31 and
    /// 2025-04-01 sit just outside the quarter and must be ignored.
    fn fx() -> Vec<Fx> {
        [
            ("2024-12-31", 9.0),
            ("2025-01-02", 1.00),
            ("2025-02-14", 1.10),
            ("2025-03-31", 1.20),
            ("2025-04-01", 9.0),
            ("2025-06-30", 9.0),
        ]
        .into_iter()
        .map(|(date, usd_per_unit)| Fx {
            currency: "EUR",
            date: d(date),
            usd_per_unit,
        })
        .collect()
    }

    fn write_csv(tmp: &Tmp, name: &str, rows: &[&str]) {
        tmp.write(
            &format!("{name}.csv"),
            &format!("{HEADER}\n{}\n", rows.join("\n")),
        );
    }

    fn load(tmp: &Tmp, rows: &[&str]) -> Result<Vec<Fundamental>> {
        write_csv(tmp, "ACME", rows);
        load_fundamentals(&fx(), &tmp.0)
    }

    #[test]
    fn usd_passthrough() {
        let tmp = Tmp::new("usd_passthrough");
        let row = &load(&tmp, &[OK]).unwrap()[0];
        assert_eq!(row.revenue_usd, 1000e6);
        assert_eq!(row.volume_teu, 10.0);
        assert_eq!(row.report_date, d("2025-05-15"));
    }

    #[test]
    fn eur_uses_quarter_average() {
        let tmp = Tmp::new("eur_uses_quarter_average");
        let row = &load(&tmp, &[&OK.replace("USD", "EUR")]).unwrap()[0];
        assert!(approx(row.revenue_usd, 1000e6 * 1.10));
    }

    #[test]
    fn quarter_ending_on_the_30th_excludes_previous_quarter_end() {
        let tmp = Tmp::new("quarter_ending_on_the_30th");
        let row = &load(&tmp, &[&q2().replace("USD", "EUR")]).unwrap()[0];
        assert!(approx(row.revenue_usd, 1000e6 * 9.0));
    }

    #[test]
    fn ffe_doubles_to_teu() {
        let tmp = Tmp::new("ffe_doubles_to_teu");
        let rows = load(&tmp, &[&OK.replace("TEU", "FFE")]).unwrap();
        assert_eq!(rows[0].volume_teu, 20.0);
    }

    #[test]
    fn missing_stays_nan() {
        let tmp = Tmp::new("missing_stays_nan");
        let row = format!("ACME,2025-03-31,2025-05-15,group,1000,,,,USD,{URL},");
        let row = &load(&tmp, &[&row]).unwrap()[0];
        assert!(row.volume_teu.is_nan());
        assert_eq!(row.revenue_usd, 1000e6);
    }

    #[test]
    fn sorted_across_files() {
        let tmp = Tmp::new("sorted_across_files");
        write_csv(&tmp, "ACME", &[&q2(), OK]);
        write_csv(&tmp, "BETA", &[&OK.replace("ACME", "BETA")]);
        let out = load_fundamentals(&fx(), &tmp.0).unwrap();
        let keys: Vec<(&str, u32)> = out
            .iter()
            .map(|r| (r.carrier.as_str(), r.fiscal_period_end.ymd().1))
            .collect();
        assert_eq!(keys, [("ACME", 3), ("ACME", 6), ("BETA", 3)]);
    }

    #[test]
    fn row_errors() {
        let tmp = Tmp::new("row_errors");
        let cases = [
            (
                OK.replace("2025-05-15", "2025-03-31"),
                "ACME.csv row 2: report_date",
            ),
            (
                OK.replace("2025-05-15", "2025-01-15"),
                "ACME.csv row 2: report_date",
            ),
            (
                OK.replace(",1000,", ",0,"),
                "ACME.csv row 2: revenue must be positive",
            ),
            (
                OK.replace(",1000,", ",-5,"),
                "ACME.csv row 2: revenue must be positive",
            ),
            (OK.replace(URL, ""), "ACME.csv row 2: source_url is empty"),
            (OK.replace("TEU", "BOX"), "ACME.csv row 2: volume_unit"),
            (
                OK.replace("group", "total"),
                "ACME.csv row 2: revenue_basis",
            ),
            (
                OK.replace("ACME", "OTHER"),
                "ACME.csv row 2: carrier must equal",
            ),
            (OK.replace("2025-03-31", "March"), "ACME.csv: "),
            (OK.replace(",1000,", ",lots,"), "ACME.csv: "),
        ];
        for (row, message) in cases {
            let e = err(load(&tmp, &[&row]));
            assert!(e.contains(message), "{row}: {e}");
        }
    }

    #[test]
    fn duplicate_period_reports_second_row() {
        let tmp = Tmp::new("duplicate_period_reports_second_row");
        assert!(err(load(&tmp, &[OK, OK])).contains("ACME.csv row 3: duplicate"));
    }

    #[test]
    fn error_row_counts_from_header() {
        let tmp = Tmp::new("error_row_counts_from_header");
        let bad = q2().replace(",1000,", ",0,");
        let e = err(load(&tmp, &[OK, &bad]));
        assert!(
            e.contains("ACME.csv row 3: revenue must be positive"),
            "{e}"
        );
    }

    #[test]
    fn wrong_columns() {
        let tmp = Tmp::new("wrong_columns");
        for header in [
            HEADER.replace(",note", ""),
            HEADER.replace("ebit_local,volume", "volume,ebit_local"),
        ] {
            tmp.write("ACME.csv", &format!("{header}\n{OK}\n"));
            let e = err(load_fundamentals(&fx(), &tmp.0));
            assert!(e.contains("ACME.csv: columns must be"), "{e}");
        }
    }

    #[test]
    fn missing_fx_raises() {
        let tmp = Tmp::new("missing_fx_raises");
        let q3 = OK
            .replace("USD", "EUR")
            .replace("03-31", "09-30")
            .replace("05-15", "11-15");
        for (row, message) in [
            (q3, "2025-09-30"),
            (OK.replace("USD", "KRW"), "no KRW fx rates"),
        ] {
            let e = err(load(&tmp, &[&row]));
            assert!(e.contains(message), "{e}");
        }
    }

    #[test]
    fn empty_directory_raises() {
        let tmp = Tmp::new("empty_directory_raises");
        assert!(err(load_fundamentals(&fx(), &tmp.0)).contains("no fundamentals CSVs"));
    }

    // freight.py

    /// 2015-01-20 is the backfill vintage. Jan is revised on 2015-05-14; Mar is missing.
    fn freight_raw(test: &str) -> Tmp {
        let tmp = Tmp::new(test);
        let obs: Vec<Value> = [
            ("2015-01-20", "2014-12-01", "100.0"),
            ("2015-02-13", "2015-01-01", "101.0"),
            ("2015-05-14", "2015-01-01", "99.0"),
            ("2015-03-17", "2015-02-01", "102.0"),
            ("2015-04-15", "2015-03-01", "."),
            ("2015-05-14", "2015-04-01", "104.0"),
        ]
        .into_iter()
        .map(|(rs, date, value)| {
            json!({"realtime_start": rs, "realtime_end": "9999-12-31", "date": date, "value": value})
        })
        .collect();
        tmp.write(
            &format!("freight/{FREIGHT_SERIES}.json"),
            &json!({ "observations": obs }).to_string(),
        );
        tmp
    }

    #[test]
    fn first_release_wins_over_revision() {
        let raw = freight_raw("first_release_wins_over_revision");
        let rows = load_freight(&raw.0).unwrap();
        let jan = rows.iter().find(|r| r.obs_date == d("2015-01-01")).unwrap();
        assert_eq!(jan.value, 101.0);
        assert_eq!(jan.pub_date, d("2015-02-13"));
    }

    #[test]
    fn backfill_vintage_dropped() {
        let raw = freight_raw("backfill_vintage_dropped");
        let rows = load_freight(&raw.0).unwrap();
        assert!(rows.iter().all(|r| r.obs_date != d("2014-12-01")));
    }

    #[test]
    fn pub_date_not_before_obs_date() {
        let raw = freight_raw("pub_date_not_before_obs_date");
        assert!(
            load_freight(&raw.0)
                .unwrap()
                .iter()
                .all(|r| r.pub_date >= r.obs_date)
        );
    }

    #[test]
    fn monthly_spacing_and_gap_left_unfilled() {
        // the gap count itself is computed by `nowcast freight` from first, last and row count
        let raw = freight_raw("monthly_spacing_and_gap_left_unfilled");
        let dates: Vec<Date> = load_freight(&raw.0)
            .unwrap()
            .iter()
            .map(|r| r.obs_date)
            .collect();
        assert_eq!(dates, [d("2015-01-01"), d("2015-02-01"), d("2015-04-01")]);
        assert!(dates.iter().all(|d| d.ymd().2 == 1));
    }

    // market.py

    const DAY: i64 = 86_400;
    const MON: i64 = 1_740_960_000; // 2025-03-03 00:00 UTC, a Monday

    /// One FRED csv per configured series; `series` overrides the body by series id.
    fn write_fx(tmp: &Tmp, series: &[(&str, &str)]) {
        for (_, sid, _) in FX_SERIES {
            let body = series
                .iter()
                .find(|s| s.0 == sid)
                .map_or("2025-03-03,1.0\n", |s| s.1);
            tmp.write(
                &format!("fx/{sid}.csv"),
                &format!("observation_date,{sid}\n{body}"),
            );
        }
    }

    /// Yahoo-shaped chart json with one bar per weekday starting 2025-03-03.
    fn write_prices(tmp: &Tmp, symbol: &str, closes: &[Option<f64>], offset: i64) {
        let stamps: Vec<i64> = (0..closes.len() as i64)
            .map(|i| MON + i * DAY - offset)
            .collect();
        let result = json!({
            "meta": {"gmtoffset": offset},
            "timestamp": stamps,
            "indicators": {
                "adjclose": [{"adjclose": closes}],
                "quote": [{"volume": vec![100; closes.len()]}],
            },
        });
        tmp.write(
            &format!("prices/{symbol}.json"),
            &json!({"chart": {"result": [result]}}).to_string(),
        );
    }

    /// `load_prices` always reads every listing, so the others get a one-bar file.
    fn write_other_prices(tmp: &Tmp, except: &str) {
        for (_, symbol, _) in LISTINGS {
            if symbol != except {
                write_prices(tmp, symbol, &[Some(1.0)], 0);
            }
        }
    }

    fn carrier<'a>(out: &'a [Price], name: &str) -> Vec<&'a Price> {
        out.iter().filter(|p| p.carrier == name).collect()
    }

    #[test]
    fn load_fx_inverts_per_usd_series_and_keeps_usd_per_unit_series() {
        let tmp = Tmp::new("load_fx_inverts");
        write_fx(
            &tmp,
            &[
                ("DEXDNUS", "2025-03-03,8.0\n"),
                ("DEXUSEU", "2025-03-03,1.25\n"),
            ],
        );
        let fx = load_fx(&tmp.0).unwrap();
        let rate = |c: &str| fx.iter().find(|r| r.currency == c).unwrap().usd_per_unit;
        assert!(approx(rate("DKK"), 0.125));
        assert!(approx(rate("EUR"), 1.25));
        let mut currencies: Vec<&str> = fx.iter().map(|r| r.currency).collect();
        currencies.sort_unstable();
        assert_eq!(currencies, ["CNY", "DKK", "EUR", "HKD"]);
    }

    #[test]
    fn load_fx_drops_missing_markers_without_filling() {
        let tmp = Tmp::new("load_fx_drops_missing_markers");
        write_fx(
            &tmp,
            &[("DEXHKUS", "2025-03-03,7.8\n2025-03-04,.\n2025-03-05,7.9\n")],
        );
        let fx = load_fx(&tmp.0).unwrap();
        let hkd: Vec<&Fx> = fx.iter().filter(|r| r.currency == "HKD").collect();
        let dates: Vec<Date> = hkd.iter().map(|r| r.date).collect();
        assert_eq!(dates, [d("2025-03-03"), d("2025-03-05")]);
        assert!(hkd.iter().all(|r| !r.usd_per_unit.is_nan()));
    }

    #[test]
    fn load_prices_converts_same_day_and_falls_back_to_earlier_fx_only() {
        // EUR rate exists on Mar 3 and Mar 5; Mar 4 must use Mar 3, never Mar 5
        let tmp = Tmp::new("load_prices_converts_same_day");
        write_fx(&tmp, &[("DEXUSEU", "2025-03-03,1.0\n2025-03-05,2.0\n")]);
        write_prices(&tmp, "HLAG.DE", &[Some(10.0); 3], 0);
        write_other_prices(&tmp, "HLAG.DE");
        let out = load_prices(&tmp.0, &load_fx(&tmp.0).unwrap()).unwrap();
        let usd: Vec<f64> = carrier(&out, "hapag-lloyd")
            .iter()
            .map(|p| p.adj_close_usd)
            .collect();
        assert_eq!(usd, [10.0, 10.0, 20.0]);
    }

    #[test]
    fn load_prices_drops_days_before_first_fx_rather_than_using_a_later_one() {
        let tmp = Tmp::new("load_prices_drops_days_before_first_fx");
        write_fx(&tmp, &[("DEXUSEU", "2025-03-04,1.0\n")]);
        write_prices(&tmp, "HLAG.DE", &[Some(10.0); 2], 0);
        write_other_prices(&tmp, "HLAG.DE");
        let out = load_prices(&tmp.0, &load_fx(&tmp.0).unwrap()).unwrap();
        let dates: Vec<Date> = carrier(&out, "hapag-lloyd")
            .iter()
            .map(|p| p.date)
            .collect();
        assert_eq!(dates, [d("2025-03-04")]);
    }

    #[test]
    fn load_prices_uses_local_trading_date_and_skips_missing_closes() {
        let tmp = Tmp::new("load_prices_uses_local_trading_date");
        write_fx(&tmp, &[]);
        // HK is UTC+8, so bars stamped the previous UTC day map to the local date; null closes drop
        write_prices(&tmp, "1919.HK", &[Some(100.0), None, Some(300.0)], 8 * 3600);
        write_other_prices(&tmp, "1919.HK");
        let out = load_prices(&tmp.0, &load_fx(&tmp.0).unwrap()).unwrap();
        let dates: Vec<Date> = carrier(&out, "cosco").iter().map(|p| p.date).collect();
        assert_eq!(dates, [d("2025-03-03"), d("2025-03-05")]);
    }

    #[test]
    fn load_prices_leaves_usd_untouched() {
        let tmp = Tmp::new("load_prices_leaves_usd_untouched");
        write_fx(&tmp, &[]);
        write_prices(&tmp, "ZIM", &[Some(20.0), Some(21.0)], 0);
        write_other_prices(&tmp, "ZIM");
        let out = load_prices(&tmp.0, &load_fx(&tmp.0).unwrap()).unwrap();
        let usd: Vec<f64> = carrier(&out, "zim")
            .iter()
            .map(|p| p.adj_close_usd)
            .collect();
        assert_eq!(usd, [20.0, 21.0]);
    }
}
