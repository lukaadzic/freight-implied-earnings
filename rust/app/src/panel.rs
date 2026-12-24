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
