//! Out-of-sample accuracy of the nowcasts: errors, beat shares, Diebold-Mariano tests.
//! Mirrors `evaluate.py`.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::data::Result;
use crate::date::Date;
use crate::json::{Object, float};
use crate::model::Nowcast;
use crate::num;
use crate::panel::PanelRow;
use crate::stats;

const BASELINES: [&str; 2] = ["naive", "seasonal"];

/// One nowcast with its actual and absolute error, for one target.
struct Scored<'a> {
    carrier: &'a str,
    end: Date,
    model: &'a str,
    actual: f64,
    abs_err: f64,
}

fn errors(rows: &[&Scored]) -> Value {
    let abs: Vec<f64> = rows.iter().map(|r| r.abs_err).collect();
    let pct: Vec<f64> = rows.iter().map(|r| r.abs_err / r.actual.abs()).collect();
    json!({"n": rows.len(), "mae": float(num::mean(&abs)), "mape": float(num::mean(&pct) * 100.0)})
}

/// h = 1: variance of the mean is the sample variance over n; HLN scales by sqrt((n-1)/n).
pub fn dm(d: &[f64]) -> Value {
    let n = d.len();
    let mean = num::mean(d);
    let mut out = json!({"n": n, "mean_diff": float(mean), "dm_stat": null, "p_value": null});
    if n > 1 {
        let var = stats::var(d, 1.0);
        if var > 0.0 {
            let nf = n as f64;
            let stat = mean / (var / nf).sqrt() * ((nf - 1.0) / nf).sqrt();
            out["dm_stat"] = float(stat);
            out["p_value"] = float(2.0 * stats::t_sf(stat.abs(), nf - 1.0));
        }
    }
    out
}

fn by_carrier<'a, T>(rows: &[T], carrier: impl Fn(&T) -> &'a str) -> BTreeMap<&'a str, Vec<&T>> {
    let mut groups: BTreeMap<&str, Vec<&T>> = BTreeMap::new();
    for r in rows {
        groups.entry(carrier(r)).or_default().push(r);
    }
    groups
}

fn target(scored: &[Scored]) -> Value {
    let mut models = Object::new();
    let mut by_model: BTreeMap<&str, Vec<&Scored>> = BTreeMap::new();
    for s in scored {
        by_model.entry(s.model).or_default().push(s);
    }
    for (model, rows) in &by_model {
        let carriers: Object = by_carrier(rows, |r| r.carrier)
            .into_iter()
            .map(|(c, g)| {
                (
                    c.to_string(),
                    errors(&g.into_iter().copied().collect::<Vec<_>>()),
                )
            })
            .collect();
        models.insert(
            model.to_string(),
            json!({"pooled": errors(rows), "carriers": carriers}),
        );
    }

    // the pivot: one abs_err per (carrier, period) and model, rows sorted by carrier then period
    let mut wide: BTreeMap<(&str, Date), BTreeMap<&str, f64>> = BTreeMap::new();
    for s in scored {
        wide.entry((s.carrier, s.end))
            .or_default()
            .insert(s.model, s.abs_err);
    }
    let (mut beat_share, mut dms) = (Object::new(), Object::new());
    for base in BASELINES {
        let d: Vec<(&str, Date, f64)> = wide
            .iter()
            .map(|(&(c, end), m)| (c, end, m["dl"] - m[base]))
            .collect();
        let beats = d.iter().filter(|r| r.2 < 0.0).count();
        beat_share.insert(
            base.into(),
            json!({"share": float(beats as f64 / d.len() as f64), "n": d.len()}),
        );
        // groupby(period).mean(), in row order within each period
        let mut by_end: BTreeMap<Date, Vec<f64>> = BTreeMap::new();
        for r in &d {
            by_end.entry(r.1).or_default().push(r.2);
        }
        let pooled: Vec<f64> = by_end.values().map(|v| stats::kahan_mean(v)).collect();
        let carriers: Object = by_carrier(&d, |r| r.0)
            .into_iter()
            .map(|(c, g)| {
                (
                    c.to_string(),
                    dm(&g.iter().map(|r| r.2).collect::<Vec<_>>()),
                )
            })
            .collect();
        dms.insert(
            base.into(),
            json!({"pooled": dm(&pooled), "carriers": carriers}),
        );
    }
    json!({"models": models, "beat_share": beat_share, "dm": dms})
}

pub fn evaluate(nowcasts: &[Nowcast], panel: &[PanelRow]) -> Result<Value> {
    let actual = |n: &Nowcast| {
        panel
            .iter()
            .find(|p| p.carrier == n.carrier && p.fiscal_period_end == n.fiscal_period_end)
            .ok_or_else(|| {
                format!(
                    "nowcasts without actuals: {} {}",
                    n.carrier, n.fiscal_period_end
                )
            })
    };
    let mut revenue = Vec::new();
    let mut rate = Vec::new();
    for n in nowcasts {
        let p = actual(n)?;
        let score = |actual: f64, pred: f64| Scored {
            carrier: &n.carrier,
            end: n.fiscal_period_end,
            model: n.model,
            actual,
            abs_err: (actual - pred).abs(),
        };
        revenue.push(score(p.revenue_usd, n.revenue_pred_usd));
        rate.push(score(p.revenue_usd / p.volume_teu, n.rate_per_teu_pred_usd));
    }
    Ok(json!({"revenue": target(&revenue), "rate_per_teu": target(&rate)}))
}

/// The `sample` block of accuracy.json.
pub fn sample(nowcasts: &[Nowcast]) -> Value {
    let mut keys: Vec<(&str, Date)> = nowcasts
        .iter()
        .map(|n| (n.carrier.as_str(), n.fiscal_period_end))
        .collect();
    keys.sort();
    keys.dedup();
    let mut carriers: Vec<&str> = keys.iter().map(|k| k.0).collect();
    carriers.dedup();
    let ends = keys.iter().map(|k| k.1);
    json!({
        "n": keys.len(),
        "carriers": carriers,
        "first_fiscal_period_end": ends.clone().min().map(|d| d.to_string()),
        "last_fiscal_period_end": ends.max().map(|d| d.to_string()),
        "note": "out of sample, expanding window",
    })
}
