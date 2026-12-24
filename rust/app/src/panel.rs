//! One row per carrier-quarter: rate per TEU and the freight index as known at the cutoff.
//! Mirrors `panel.py`.

use std::path::Path;

use crate::data::{self, Freight, Fundamental, Price, Result};
use crate::date::Date;
use crate::table::Table;

pub struct PanelRow {
    pub carrier: String,
    pub fiscal_period_end: Date,
    pub report_date: Date,
    pub cutoff_date: Date,
    pub rate_per_teu_usd: f64,
    pub revenue_usd: f64,
    pub volume_teu: f64,
    pub freight_lags: Vec<f64>,
}

/// docs/decisions.md: "COSCO enters the rate-per-TEU model from 2018 Q3 onward."
const MODEL_START: [(&str, (i32, u32, u32)); 1] = [("cosco", (2018, 9, 30))];

pub struct Inputs {
    pub fundamentals: Vec<Fundamental>,
    pub freight: Vec<Freight>,
    pub prices: Vec<Price>,
}

impl Inputs {
    pub fn load() -> Result<Inputs> {
        let raw = Path::new(data::RAW_DIR);
        let fx = data::load_fx(raw)?;
        Ok(Inputs {
            fundamentals: data::load_fundamentals(&fx, Path::new(data::FUNDAMENTALS_DIR))?,
            freight: data::load_freight(raw)?,
            prices: data::load_prices(raw, &fx)?,
        })
    }
}

/// Rows keep only freight observations published by the cutoff, `cutoff_days` trading days
/// before report_date on the carrier's own exchange (see `trading_cutoff`).
pub fn build(cutoff_days: u32, max_lag_periods: usize, inputs: &Inputs) -> Vec<PanelRow> {
    let mut newest_first: Vec<&Freight> = inputs.freight.iter().collect();
    newest_first.sort_by_key(|o| std::cmp::Reverse(o.obs_date));

    let mut rows = Vec::new();
    for f in &inputs.fundamentals {
        if f.revenue_usd.is_nan() || f.volume_teu.is_nan() || f.volume_teu == 0.0 {
            continue;
        }
        let starts_later = MODEL_START
            .iter()
            .any(|&(c, (y, m, d))| f.carrier == c && f.fiscal_period_end < Date::from_ymd(y, m, d));
        if starts_later {
            continue;
        }
        let cutoff = trading_cutoff(&f.carrier, f.report_date, cutoff_days, &inputs.prices);
        let freight_lags: Vec<f64> = newest_first
            .iter()
            .filter(|o| o.pub_date <= cutoff)
            .take(max_lag_periods)
            .map(|o| o.value)
            .collect();
        if freight_lags.len() < max_lag_periods {
            continue; // short history pads with NaN, and those rows are dropped
        }
        rows.push(PanelRow {
            carrier: f.carrier.clone(),
            fiscal_period_end: f.fiscal_period_end,
            report_date: f.report_date,
            cutoff_date: cutoff,
            rate_per_teu_usd: f.revenue_usd / f.volume_teu,
            revenue_usd: f.revenue_usd,
            volume_teu: f.volume_teu,
            freight_lags,
        });
    }
    rows.sort_by(|a, b| (&a.carrier, a.fiscal_period_end).cmp(&(&b.carrier, b.fiscal_period_end)));
    rows
}

/// The `cutoff_days`-th trading day before `report`, on the carrier's exchange. A listing's
/// trading days are the dates it has a close, so exchange holidays are skipped without a
/// calendar. Where that history doesn't cover the window, weekdays stand in.
pub fn trading_cutoff(carrier: &str, report: Date, cutoff_days: u32, prices: &[Price]) -> Date {
    let n = cutoff_days as usize;
    let days: Vec<Date> = prices
        .iter()
        .filter(|p| p.carrier == carrier)
        .map(|p| p.date)
        .collect();
    let before = days.partition_point(|d| *d < report); // trading days strictly before
    match days.last() {
        Some(&last) if before >= n && last >= report => days[before - n],
        _ => report.minus_weekdays(cutoff_days),
    }
}

pub fn table(rows: &[PanelRow], max_lag_periods: usize) -> Table {
    let mut header: Vec<String> = [
        "carrier",
        "fiscal_period_end",
        "report_date",
        "cutoff_date",
        "rate_per_teu_usd",
        "revenue_usd",
        "volume_teu",
    ]
    .map(String::from)
    .to_vec();
    header.extend((0..max_lag_periods).map(|i| format!("freight_lag_{i}")));
    let mut t = Table::new(header);
    for r in rows {
        let mut cells = vec![
            r.carrier.clone(),
            r.fiscal_period_end.to_string(),
            r.report_date.to_string(),
            r.cutoff_date.to_string(),
        ];
        cells.extend([r.rate_per_teu_usd, r.revenue_usd, r.volume_teu].map(crate::table::float));
        cells.extend(r.freight_lags.iter().map(|&v| crate::table::float(v)));
        t.push(cells);
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    /// Monthly values 100, 101, ... each published 20 days after the month starts.
    fn freight_frame() -> Vec<Freight> {
        (0..36)
            .map(|i| {
                let obs = Date::from_ymd(2019 + i / 12, i as u32 % 12 + 1, 1);
                Freight {
                    obs_date: obs,
                    pub_date: Date(obs.0 + 20),
                    value: 100.0 + f64::from(i),
                }
            })
            .collect()
    }

    /// freight_frame, except July 2020's print (value 118) is published on `day`.
    fn freight_published_on(day: &str) -> Vec<Freight> {
        let mut freight = freight_frame();
        for o in &mut freight {
            if o.obs_date == d("2020-07-01") {
                o.pub_date = d(day);
            }
        }
        freight
    }

    fn fundamental(
        carrier: &str,
        end: &str,
        report: &str,
        revenue_usd: f64,
        volume_teu: f64,
    ) -> Fundamental {
        Fundamental {
            carrier: carrier.to_string(),
            fiscal_period_end: d(end),
            report_date: d(report),
            revenue_usd,
            volume_teu,
        }
    }

    fn maersk() -> Fundamental {
        fundamental("maersk", "2020-06-30", "2020-08-06", 1000.0, 100.0)
    }

    /// One close per weekday from start to end, except the given exchange holidays.
    fn closes(carrier: &'static str, start: &str, end: &str, holidays: &[&str]) -> Vec<Price> {
        (d(start).0..=d(end).0)
            .map(Date)
            .filter(|day| day.is_weekday() && !holidays.iter().any(|h| d(h) == *day))
            .map(|date| Price {
                carrier,
                date,
                adj_close_usd: 1.0,
            })
            .collect()
    }

    // a carrier with no closes falls back to weekdays; the calendar tests pass their own prices
    fn inputs(fundamentals: Vec<Fundamental>, freight: Vec<Freight>) -> Inputs {
        Inputs {
            fundamentals,
            freight,
            prices: Vec::new(),
        }
    }

    #[test]
    fn row_has_rate_targets_and_lags_known_at_cutoff() {
        let panel = build(5, 3, &inputs(vec![maersk()], freight_frame()));
        let row = &panel[0];
        // cutoff is 2020-07-30; June's obs (index 17) is published 2020-06-21, July's on 2020-07-21
        assert_eq!(row.cutoff_date, d("2020-07-30"));
        assert_eq!(row.rate_per_teu_usd, 10.0);
        assert_eq!((row.revenue_usd, row.volume_teu), (1000.0, 100.0));
        assert_eq!(row.freight_lags, [118.0, 117.0, 116.0]);
    }

    #[test]
    fn cutoff_counts_business_days() {
        let monday = fundamental("maersk", "2020-06-30", "2020-08-10", 1000.0, 100.0);
        let panel = build(1, 1, &inputs(vec![monday], freight_frame()));
        assert_eq!(panel[0].cutoff_date, d("2020-08-07"));
    }

    #[test]
    fn observation_published_after_cutoff_never_reaches_features() {
        let freight = freight_frame();
        let before = &build(5, 2, &inputs(vec![maersk()], freight_frame()))[0];
        let latest = freight
            .iter()
            .rfind(|o| o.pub_date <= before.cutoff_date)
            .unwrap();
        // every print slides later, so the newest one lands the day after the cutoff
        let shift = before.cutoff_date.0 + 1 - latest.pub_date.0;
        let late = freight
            .iter()
            .map(|o| Freight {
                pub_date: Date(o.pub_date.0 + shift),
                ..*o
            })
            .collect();
        let after = &build(5, 2, &inputs(vec![maersk()], late))[0];
        assert_eq!(before.freight_lags[0], latest.value);
        assert_eq!(after.freight_lags[0], before.freight_lags[1]);
        assert!(!after.freight_lags.contains(&latest.value));
    }

    #[test]
    fn every_lag_comes_from_an_observation_published_by_the_cutoff() {
        let freight = freight_frame();
        let fundamentals = vec![
            maersk(),
            fundamental("maersk", "2020-09-30", "2020-11-05", 1100.0, 100.0),
        ];
        let panel = build(5, 4, &inputs(fundamentals, freight_frame()));
        assert_eq!(panel.len(), 2);
        for row in &panel {
            let used: Vec<&Freight> = freight
                .iter()
                .filter(|o| row.freight_lags.contains(&o.value))
                .collect();
            assert_eq!(used.len(), 4);
            assert!(used.iter().all(|o| o.pub_date <= row.cutoff_date));
        }
    }

    #[test]
    fn rows_without_enough_published_history_are_dropped() {
        // the 2019-04-23 cutoff sees four observations: Jan to Apr, published on the 21st of each month
        let fundamentals = || {
            vec![
                fundamental("maersk", "2019-03-31", "2019-04-30", 1000.0, 100.0),
                maersk(),
            ]
        };
        assert_eq!(
            build(5, 4, &inputs(fundamentals(), freight_frame())).len(),
            2
        );
        let panel = build(5, 5, &inputs(fundamentals(), freight_frame()));
        let ends: Vec<Date> = panel.iter().map(|r| r.fiscal_period_end).collect();
        assert_eq!(ends, [d("2020-06-30")]);
    }

    #[test]
    fn cosco_rows_before_2018q3_are_dropped() {
        let fundamentals = vec![
            fundamental("cosco", "2018-06-30", "2020-08-06", 1000.0, 100.0),
            fundamental("cosco", "2018-09-30", "2020-08-06", 1000.0, 100.0),
            fundamental("maersk", "2018-06-30", "2020-08-06", 1000.0, 100.0),
        ];
        let panel = build(5, 2, &inputs(fundamentals, freight_frame()));
        let kept: Vec<(&str, Date)> = panel
            .iter()
            .map(|r| (r.carrier.as_str(), r.fiscal_period_end))
            .collect();
        assert_eq!(
            kept,
            [("cosco", d("2018-09-30")), ("maersk", d("2018-06-30"))]
        );
    }

    #[test]
    fn rows_with_missing_revenue_or_volume_are_dropped() {
        // NaN is how the loader marks a missing value
        for (revenue, volume) in [(1000.0, f64::NAN), (f64::NAN, 100.0), (1000.0, 0.0)] {
            let bad = fundamental("maersk", "2020-03-31", "2020-05-07", revenue, volume);
            let panel = build(5, 2, &inputs(vec![bad, maersk()], freight_frame()));
            let ends: Vec<Date> = panel.iter().map(|r| r.fiscal_period_end).collect();
            assert_eq!(
                ends,
                [d("2020-06-30")],
                "revenue {revenue}, volume {volume}"
            );
        }
    }

    #[test]
    fn cutoff_counts_the_listings_own_trading_days() {
        // MAERSK reports Thu 2020-08-06; five weekdays back is Thu 2020-07-30
        let cases: [(&[&str], &str, f64); 3] = [
            (&[], "2020-07-30", 118.0),
            (&["2020-08-03"], "2020-07-29", 117.0), // holiday inside the window: one day earlier
            (&["2020-07-27"], "2020-07-30", 118.0), // holiday before the window: no change
        ];
        for (holidays, cutoff, lag_0) in cases {
            let inputs = Inputs {
                fundamentals: vec![maersk()],
                freight: freight_published_on("2020-07-30"),
                prices: closes("maersk", "2020-06-01", "2020-08-31", holidays),
            };
            let row = &build(5, 2, &inputs)[0];
            assert_eq!(row.cutoff_date, d(cutoff), "holidays {holidays:?}");
            // a print published on the weekday cutoff only counts when that day is still the cutoff
            assert_eq!(row.freight_lags[0], lag_0, "holidays {holidays:?}");
        }
    }

    #[test]
    fn each_carrier_uses_its_own_exchange() {
        let hapag = fundamental("hapag-lloyd", "2020-06-30", "2020-08-06", 1000.0, 100.0);
        let mut prices = closes("maersk", "2020-06-01", "2020-08-31", &["2020-08-03"]);
        prices.extend(closes("hapag-lloyd", "2020-06-01", "2020-08-31", &[]));
        let inputs = Inputs {
            fundamentals: vec![maersk(), hapag],
            freight: freight_frame(),
            prices,
        };
        let panel = build(5, 1, &inputs);
        let cutoffs: Vec<(&str, Date)> = panel
            .iter()
            .map(|r| (r.carrier.as_str(), r.cutoff_date))
            .collect();
        assert_eq!(
            cutoffs,
            [
                ("hapag-lloyd", d("2020-07-30")),
                ("maersk", d("2020-07-29"))
            ]
        );
    }

    #[test]
    fn weekdays_stand_in_where_closes_dont_cover_the_window() {
        for (start, end) in [
            ("2020-08-03", "2020-08-31"), // listed after the window opened
            ("2020-06-01", "2020-08-05"), // closes fetched only up to the day before results
        ] {
            let inputs = Inputs {
                fundamentals: vec![maersk()],
                freight: freight_frame(),
                prices: closes("maersk", start, end, &["2020-07-31"]),
            };
            let row = &build(5, 1, &inputs)[0];
            assert_eq!(row.cutoff_date, d("2020-07-30"), "closes {start}..{end}");
        }
    }
}
