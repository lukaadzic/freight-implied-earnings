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

#[cfg(test)]
mod tests {
    use super::*;

    const ACTUAL_RATE: f64 = 100.0;

    type Models = [(&'static str, [f64; 4]); 3];

    /// Predicted rate per quarter per model, against an actual of 100, so the absolute errors
    /// can be read off: a dl 1, 1, 4, 2; a naive 2, 4, 2, 4; b dl 1, 1, 1, 3; b naive 4, 2, 3, 1.
    const PREDS: [(&str, f64, Models); 2] = [
        (
            "a",
            1.0,
            [
                ("dl", [101.0, 99.0, 104.0, 98.0]),
                ("naive", [102.0, 96.0, 102.0, 104.0]),
                ("seasonal", [103.0, 101.0, 99.0, 95.0]),
            ],
        ),
        (
            "b",
            2.0,
            [
                ("dl", [101.0, 99.0, 101.0, 103.0]),
                ("naive", [104.0, 102.0, 103.0, 101.0]),
                ("seasonal", [101.0, 99.0, 101.0, 103.0]),
            ],
        ),
    ];

    fn quarters() -> [Date; 4] {
        [
            Date::from_ymd(2020, 3, 31),
            Date::from_ymd(2020, 6, 30),
            Date::from_ymd(2020, 9, 30),
            Date::from_ymd(2020, 12, 31),
        ]
    }

    fn make_inputs(carriers: &[&str]) -> (Vec<Nowcast>, Vec<PanelRow>) {
        let (mut nowcasts, mut actuals) = (Vec::new(), Vec::new());
        for &(c, volume, models) in PREDS.iter().filter(|p| carriers.contains(&p.0)) {
            for (i, q) in quarters().into_iter().enumerate() {
                actuals.push(PanelRow {
                    carrier: c.into(),
                    fiscal_period_end: q,
                    report_date: q,
                    cutoff_date: q,
                    rate_per_teu_usd: ACTUAL_RATE,
                    revenue_usd: ACTUAL_RATE * volume,
                    volume_teu: volume,
                    freight_lags: Vec::new(),
                });
                for (model, rates) in models {
                    nowcasts.push(Nowcast {
                        carrier: c.into(),
                        fiscal_period_end: q,
                        cutoff_date: Date(q.0 + 30),
                        model,
                        revenue_pred_usd: rates[i] * volume,
                        rate_per_teu_pred_usd: rates[i],
                    });
                }
            }
        }
        (nowcasts, actuals)
    }

    fn report(carriers: &[&str]) -> Value {
        let (nowcasts, actuals) = make_inputs(carriers);
        evaluate(&nowcasts, &actuals).unwrap()
    }

    fn assert_errors(v: &Value, n: u64, mae: f64, mape: f64) {
        assert_eq!(v["n"], n, "{v}");
        assert!((v["mae"].as_f64().unwrap() - mae).abs() < 1e-9, "{v}");
        assert!((v["mape"].as_f64().unwrap() - mape).abs() < 1e-9, "{v}");
    }

    fn approx(v: &Value, expected: f64, tol: f64) -> bool {
        (v.as_f64().unwrap() - expected).abs() <= tol
    }

    #[test]
    fn mae_and_mape_pooled_and_per_carrier() {
        let result = &report(&["a", "b"])["rate_per_teu"]["models"];
        assert_errors(&result["dl"]["carriers"]["a"], 4, 2.0, 2.0);
        assert_errors(&result["dl"]["carriers"]["b"], 4, 1.5, 1.5);
        assert_errors(&result["dl"]["pooled"], 8, 1.75, 1.75);
        assert_errors(&result["naive"]["carriers"]["a"], 4, 3.0, 3.0);
    }

    #[test]
    fn revenue_target_uses_revenue_units() {
        let result = &report(&["a", "b"])["revenue"]["models"]["dl"];
        // carrier b has volume 2, so its revenue errors are double its rate errors
        assert_errors(&result["carriers"]["a"], 4, 2.0, 2.0);
        assert_errors(&result["carriers"]["b"], 4, 3.0, 1.5);
        assert_errors(&result["pooled"], 8, 2.5, 1.75);
    }

    #[test]
    fn beat_share_is_strict_and_counts_carrier_quarters() {
        let shares = &report(&["a"])["rate_per_teu"]["beat_share"];
        // dl - naive = -1, -3, 2, -2 -> 3 of 4; dl - seasonal = -2, 0, 3, -3 -> a tie is no win
        assert_eq!(shares["naive"], json!({"share": 0.75, "n": 4}));
        assert_eq!(shares["seasonal"], json!({"share": 0.5, "n": 4}));
    }

    #[test]
    fn dm_by_hand_with_hln_factor() {
        let dm = &report(&["a"])["rate_per_teu"]["dm"]["naive"]["carriers"]["a"];
        // d = -1, -3, 2, -2: mean -1, sample variance 14/3, n = 4.
        // DM = -1 / sqrt((14/3) / 4) = -0.92582; HLN factor sqrt(3/4) -> -0.80178
        assert_eq!(dm["n"], 4);
        assert_eq!(dm["mean_diff"], -1.0);
        assert!(approx(&dm["dm_stat"], -(18.0f64 / 7.0).sqrt() / 2.0, 1e-12));
        assert!(approx(&dm["p_value"], 0.48131, 1e-5)); // two-sided t, 3 df
    }

    #[test]
    fn pooled_dm_averages_carriers_per_quarter_first() {
        let dm = &report(&["a", "b"])["rate_per_teu"]["dm"]["naive"]["pooled"];
        // a: d = -1, -3, 2, -2; b: d = -3, -1, -2, 2 -> quarterly means -2, -2, 0, 0.
        // n is 4 quarters, not 8 rows; sample variance 4/3; DM = -1 / sqrt(1/3) * sqrt(3/4) = -1.5
        assert_eq!(dm["n"], 4);
        assert_eq!(dm["mean_diff"], -1.0);
        assert!(approx(&dm["dm_stat"], -1.5, 1e-12));
        assert!(approx(&dm["p_value"], 0.23058, 1e-5));
    }

    #[test]
    fn missing_actual_raises() {
        let (nowcasts, actuals) = make_inputs(&["a", "b"]);
        let err = evaluate(&nowcasts, &actuals[1..]).err().unwrap();
        assert!(err.contains("without actuals"), "{err}");
    }
}
