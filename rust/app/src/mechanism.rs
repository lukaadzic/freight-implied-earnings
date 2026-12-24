//! Second study: what the freight index tracks. Descriptive tests plus a changes-based rematch.
//! Mirrors `mechanism.py`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde_json::{Value, json};

use crate::data::{Freight, Result};
use crate::date::Date;
use crate::json::{self, Object, float};
use crate::model::{self, Nowcast};
use crate::ols::{self, Cov};
use crate::panel::PanelRow;
use crate::rng::Rng;
use crate::{config, evaluate, num, stats, table};

const KS: std::ops::RangeInclusive<i32> = -4..=4;
const N_BOOT: usize = 2_000;
const SEED: u32 = 0;

fn month(d: Date) -> i32 {
    let (y, m, _) = d.ymd();
    y * 12 + m as i32
}

/// Per carrier-quarter: log freight (mean of the quarter's three monthly values) and log rate,
/// with first differences kept only where the previous quarter is also present.
struct Quarter<'a> {
    carrier: &'a str,
    q: i32,
    log_freight: f64,
    log_rate: f64,
    d_freight: f64,
    d_rate: f64,
    prev_log_rate: f64,
}

fn quarterly_series<'a>(panel: &'a [PanelRow], freight: &[Freight]) -> Vec<Quarter<'a>> {
    let monthly: HashMap<i32, f64> = freight
        .iter()
        .map(|f| (month(f.obs_date), f.value))
        .collect();
    let at = |m: i32| monthly.get(&m).copied().unwrap_or(f64::NAN);
    let mut out: Vec<Quarter> = Vec::new();
    for row in panel {
        let end = month(row.fiscal_period_end);
        let log_freight = ((at(end) + at(end - 1) + at(end - 2)) / 3.0).ln();
        if log_freight.is_nan() {
            continue;
        }
        let log_rate = row.rate_per_teu_usd.ln();
        // panel rows are sorted by carrier then period, so the previous kept row is the shift
        let prev = out
            .last()
            .filter(|p| p.carrier == row.carrier && end - p.q == 3);
        let (d_freight, d_rate, prev_log_rate) = match prev {
            Some(p) => (
                log_freight - p.log_freight,
                log_rate - p.log_rate,
                p.log_rate,
            ),
            None => (f64::NAN, f64::NAN, f64::NAN),
        };
        out.push(Quarter {
            carrier: &row.carrier,
            q: end,
            log_freight,
            log_rate,
            d_freight,
            d_rate,
            prev_log_rate,
        });
    }
    out
}

/// Quarterly mean of the first-release monthly index, complete calendar quarters only.
fn freight_by_quarter(freight: &[Freight]) -> Value {
    let mut quarters: BTreeMap<(i32, u32), Vec<f64>> = BTreeMap::new();
    for f in freight {
        quarters
            .entry(f.obs_date.quarter())
            .or_default()
            .push(f.value);
    }
    let out: Object = quarters
        .into_iter()
        .filter(|(_, v)| v.len() == 3)
        .map(|((y, q), v)| {
            let end = Date::from_ymd(y, q * 3, if q == 1 || q == 4 { 31 } else { 30 });
            // round(x, 2): Rust formats from the exact binary value, as Python rounds
            let rounded: f64 = format!("{:.2}", stats::kahan_mean(&v))
                .parse()
                .unwrap_or(f64::NAN);
            (end.to_string(), float(rounded))
        })
        .collect();
    Value::Object(out)
}

/// x, y standardized changes for one carrier-quarter, keyed by q.
struct Pair<'a> {
    carrier: &'a str,
    q: i32,
    x: f64,
    y: f64,
}

fn corr(s: &[f64; 6]) -> f64 {
    let [n, sx, sy, sxx, syy, sxy] = *s;
    (n * sxy - sx * sy) / ((n * sxx - sx * sx) * (n * syy - sy * sy)).sqrt()
}

/// Pearson correlation of x and y; 95% interval from resampling whole quarters.
fn corr_ci(pairs: &[&Pair]) -> Value {
    let mut by_q: BTreeMap<i32, Vec<[f64; 6]>> = BTreeMap::new();
    for p in pairs {
        let row = [1.0, p.x, p.y, p.x * p.x, p.y * p.y, p.x * p.y];
        by_q.entry(p.q).or_default().push(row);
    }
    let sums: Vec<[f64; 6]> = by_q
        .values()
        .map(|rows| {
            std::array::from_fn(|j| {
                stats::kahan_sum(&rows.iter().map(|r| r[j]).collect::<Vec<_>>())
            })
        })
        .collect();
    let nq = sums.len();
    let draws = Rng::new(SEED).integers(nq, N_BOOT * nq);
    let corrs: Vec<f64> = draws
        .chunks(nq)
        .map(|d| {
            let mut counts = vec![0.0; nq];
            for &i in d {
                counts[i] += 1.0;
            }
            let total: [f64; 6] =
                std::array::from_fn(|j| (0..nq).map(|q| counts[q] * sums[q][j]).sum());
            corr(&total)
        })
        .filter(|c| !c.is_nan())
        .collect();
    let total: [f64; 6] = std::array::from_fn(|j| sums.iter().map(|s| s[j]).sum());
    json!({
        "corr": float(corr(&total)),
        "low": float(stats::percentile(&corrs, 2.5)),
        "high": float(stats::percentile(&corrs, 97.5)),
        "n": total[0] as usize,
    })
}

/// (s - mean) / std(ddof=0), per carrier.
fn standardize(values: &[f64]) -> Vec<f64> {
    let (mean, std) = (num::mean(values), stats::var(values, 0.0).sqrt());
    values.iter().map(|v| (v - mean) / std).collect()
}

/// corr(freight change at t, carrier change at t+k). Positive k means freight leads.
fn lead_lag(series: &[Quarter]) -> Value {
    let z: Vec<&Quarter> = series
        .iter()
        .filter(|s| !s.d_freight.is_nan() && !s.d_rate.is_nan())
        .collect();
    let mut carriers: Vec<&str> = z.iter().map(|s| s.carrier).collect();
    carriers.dedup();
    let mut std: Vec<Pair> = Vec::new();
    for c in &carriers {
        let rows: Vec<&&Quarter> = z.iter().filter(|s| s.carrier == *c).collect();
        let x = standardize(&rows.iter().map(|s| s.d_freight).collect::<Vec<_>>());
        let y = standardize(&rows.iter().map(|s| s.d_rate).collect::<Vec<_>>());
        for ((s, x), y) in rows.iter().zip(x).zip(y) {
            std.push(Pair {
                carrier: c,
                q: s.q,
                x,
                y,
            });
        }
    }
    let mut out = Object::new();
    out.insert("pooled".into(), json!({}));
    for c in &carriers {
        out.insert(c.to_string(), json!({}));
    }
    for k in KS {
        // carrier change at t+k, keyed by t; inner merge in left order
        let pairs: Vec<Pair> = std
            .iter()
            .filter_map(|a| {
                let later = std
                    .iter()
                    .find(|b| b.carrier == a.carrier && b.q - 3 * k == a.q)?;
                Some(Pair {
                    carrier: a.carrier,
                    q: a.q,
                    x: a.x,
                    y: later.y,
                })
            })
            .collect();
        out["pooled"][k.to_string()] = corr_ci(&pairs.iter().collect::<Vec<_>>());
        for c in &carriers {
            let g: Vec<&Pair> = pairs.iter().filter(|p| p.carrier == *c).collect();
            if !g.is_empty() {
                out[*c][k.to_string()] = corr_ci(&g);
            }
        }
    }
    Value::Object(out)
}

/// log(rate_t) = c + b log(freight_t) + lambda log(rate_t-1), Newey-West errors, 2 lags.
fn pass_through(series: &[Quarter]) -> Value {
    let mut groups: BTreeMap<&str, Vec<&Quarter>> = BTreeMap::new();
    for s in series.iter().filter(|s| !s.prev_log_rate.is_nan()) {
        groups.entry(s.carrier).or_default().push(s);
    }
    let out: Object = groups
        .into_iter()
        .map(|(c, g)| {
            let y: Vec<f64> = g.iter().map(|s| s.log_rate).collect();
            let x: Vec<Vec<f64>> = g
                .iter()
                .map(|s| vec![1.0, s.log_freight, s.prev_log_rate])
                .collect();
            let fit = ols::fit(&y, &x, Cov::Hac(2));
            let lam = fit.params[2];
            let half_life = if 0.0 < lam && lam < 1.0 {
                float(0.5f64.ln() / lam.ln())
            } else {
                Value::Null
            };
            let entry = json!({
                "b": float(fit.params[1]),
                "b_se": float(fit.bse[1]),
                "lambda": float(lam),
                "lambda_se": float(fit.bse[2]),
                "half_life_quarters": half_life,
                "n": g.len(),
            });
            (c.to_string(), entry)
        })
        .collect();
    Value::Object(out)
}

/// Ridge on quarter-on-quarter changes; same eligible carrier-quarters as model::fit_predict.
fn dl_chg(panel: &[PanelRow], min_train_quarters: usize, alpha: f64) -> Vec<Nowcast> {
    let features: Vec<Vec<f64>> = panel.iter().map(model::features).collect();
    let mut out = Vec::new();
    for (t, row) in panel.iter().enumerate() {
        let mut known = model::information_set(panel, &row.carrier, row.cutoff_date);
        known.sort_by_key(|&i| panel[i].fiscal_period_end);
        let year_ago_end = model::year_before(row.fiscal_period_end);
        let Some(&year_ago) = known
            .iter()
            .find(|&&i| panel[i].fiscal_period_end == year_ago_end)
        else {
            continue;
        };
        if known.len() < min_train_quarters {
            continue;
        }
        // only pairs one quarter apart are quarter-on-quarter changes
        let (mut dx, mut dy) = (Vec::new(), Vec::new());
        for w in known.windows(2) {
            let (a, b) = (w[0], w[1]);
            if panel[b].fiscal_period_end.0 - panel[a].fiscal_period_end.0 < 100 {
                dx.push(
                    features[b]
                        .iter()
                        .zip(&features[a])
                        .map(|(p, q)| p - q)
                        .collect(),
                );
                dy.push(panel[b].rate_per_teu_usd.ln() - panel[a].rate_per_teu_usd.ln());
            }
        }
        let last = *known.last().expect("at least min_train_quarters rows");
        let x_new: Vec<f64> = features[t]
            .iter()
            .zip(&features[last])
            .map(|(p, q)| p - q)
            .collect();
        let change = model::ridge_predict(&dx, &dy, &x_new, alpha);
        let rate = panel[last].rate_per_teu_usd * change.exp();
        out.push(Nowcast {
            carrier: row.carrier.clone(),
            fiscal_period_end: row.fiscal_period_end,
            cutoff_date: row.cutoff_date,
            model: "dl",
            revenue_pred_usd: rate * panel[year_ago].volume_teu,
            rate_per_teu_pred_usd: rate,
        });
    }
    out
}

/// dl_chg against naive on the headline carrier-quarters (evaluate scores the "dl" label).
fn rematch(panel: &[PanelRow], headline: Vec<Nowcast>) -> Result<Value> {
    let mut nowcasts = dl_chg(panel, config::MIN_TRAIN_QUARTERS, config::RIDGE_ALPHA);
    let keys = |n: &[Nowcast]| {
        let mut k: Vec<(String, Date)> = n
            .iter()
            .map(|n| (n.carrier.clone(), n.fiscal_period_end))
            .collect();
        k.sort();
        k.dedup();
        k
    };
    if keys(&nowcasts) != keys(&headline) {
        return Err("dl_chg carrier-quarters differ from the headline nowcasts".into());
    }
    nowcasts.extend(headline.into_iter().filter(|n| n.model != "dl"));
    let report = evaluate::evaluate(&nowcasts, panel)?;
    let (revenue, rate) = (&report["revenue"], &report["rate_per_teu"]);
    let mape = |model: &str| {
        let models = &revenue["models"][model];
        let by_carrier: Object = models["carriers"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(c, v)| (c.clone(), v["mape"].clone()))
            .collect();
        json!({
            "revenue_mape": models["pooled"]["mape"],
            "rate_mape": rate["models"][model]["pooled"]["mape"],
            "revenue_mape_by_carrier": by_carrier,
        })
    };
    let mut dl = mape("dl");
    dl["n"] = revenue["models"]["dl"]["pooled"]["n"].clone();
    let dm = &revenue["dm"]["naive"]["pooled"];
    Ok(json!({
        "dl_chg": dl,
        "naive_same_quarters": mape("naive"),
        "dm_vs_naive": {"p_value": dm["p_value"], "n": dm["n"]},
    }))
}

pub fn run(panel: &[PanelRow], freight: &[Freight]) -> Result<()> {
    let series = quarterly_series(panel, freight);
    let mut rematch = rematch(panel, model::read_table()?)?;
    rematch["note"] = json!(
        "Ridge on quarter-on-quarter log change in rate per TEU, scored on the same \
         carrier-quarters as the headline. Nowcast rate is the last reported rate times \
         exp(predicted change). MAPE in percent. DM is dl_chg vs naive on revenue."
    );
    let out = json!({
        "freight_by_quarter": freight_by_quarter(freight),
        "lead_lag": {
            "by_k": lead_lag(&series),
            "note": "Correlation of the freight change at quarter t with the carrier rate-per-TEU \
                change at t+k, both log first differences. Positive k means freight leads. \
                Per-carrier series standardized, then stacked for pooled. 95% interval resamples \
                whole quarters, 2,000 draws, seed 0.",
        },
        "pass_through": {
            "by_carrier": pass_through(&series),
            "note": "Per carrier, log rate on log freight and last quarter's log rate, OLS with \
                Newey-West errors (2 lags). Half-life is ln(0.5)/ln(lambda) quarters, only when \
                0 < lambda < 1.",
        },
        "rematch": rematch,
    });
    let path = Path::new(table::DERIVED_DIR).join("mechanism.json");
    json::write_file(&path, &out)?;
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uniform draws scaled to mean 0 and variance 1. The tests only need some noise, not
    /// numpy's normal stream.
    fn noise(rng: &mut Rng, n: usize) -> Vec<f64> {
        (0..n)
            .map(|_| ((rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 12f64.sqrt())
            .collect()
    }

    fn quarter(carrier: &str, q: i32) -> Quarter<'_> {
        Quarter {
            carrier,
            q,
            log_freight: f64::NAN,
            log_rate: f64::NAN,
            d_freight: f64::NAN,
            d_rate: f64::NAN,
            prev_log_rate: f64::NAN,
        }
    }

    /// One carrier, 40 quarters, rate a known function of the freight lags; test_model.py's
    /// make_panel.
    fn make_panel() -> Vec<PanelRow> {
        let mut rng = Rng::new(0);
        (0..40)
            .map(|i| {
                let freight: Vec<f64> = noise(&mut rng, 6)
                    .iter()
                    .map(|z| 100.0 + 10.0 * z)
                    .collect();
                let rate = 500.0
                    + 2.0 * num::mean(&freight[..3])
                    + num::mean(&freight[3..])
                    + 0.01 * noise(&mut rng, 1)[0];
                let (y, q) = (2010 + i / 4, (i % 4) as u32 + 1);
                let end = Date::from_ymd(y, q * 3, if q == 1 || q == 4 { 31 } else { 30 });
                let report_date = Date(end.0 + 40);
                let volume = 100.0 + i as f64;
                PanelRow {
                    carrier: "maersk".into(),
                    fiscal_period_end: end,
                    report_date,
                    cutoff_date: report_date.minus_weekdays(5),
                    rate_per_teu_usd: rate,
                    revenue_usd: rate * volume,
                    volume_teu: volume,
                    freight_lags: freight,
                }
            })
            .collect()
    }

    fn rate_at(nowcasts: &[Nowcast], end: Date) -> f64 {
        nowcasts
            .iter()
            .find(|n| n.fiscal_period_end == end)
            .expect("a nowcast for the quarter")
            .rate_per_teu_pred_usd
    }

    #[test]
    fn lead_lag_peaks_at_the_shift() {
        let x = noise(&mut Rng::new(0), 60);
        for lag in [2i32, -2] {
            // the carrier repeats freight `lag` quarters later, so freight leads when lag > 0
            let y: Vec<f64> = (0..60)
                .map(|i| x[(i - lag).rem_euclid(60) as usize])
                .collect();
            let series: Vec<Quarter> = (5..55)
                .map(|i| Quarter {
                    d_freight: x[i],
                    d_rate: y[i],
                    ..quarter("maersk", 2010 * 12 + 3 + 3 * (i as i32 - 5))
                })
                .collect();
            let out = lead_lag(&series);
            let pooled = out["pooled"].as_object().unwrap();
            let corr = |k: &str| pooled[k]["corr"].as_f64().unwrap();
            let best = pooled
                .keys()
                .max_by(|a, b| corr(a).total_cmp(&corr(b)))
                .unwrap();
            assert_eq!(*best, lag.to_string());
            assert!((corr(best) - 1.0).abs() < 1e-9, "{}", corr(best));
        }
    }

    #[test]
    fn pass_through_recovers_lambda_and_half_life() {
        let (n, lam) = (600, 0.7);
        let mut rng = Rng::new(1);
        let freight = noise(&mut rng, n);
        let shocks = noise(&mut rng, n);
        let mut rate = vec![0.0; n];
        for t in 1..n {
            rate[t] = lam * rate[t - 1] + 0.3 * freight[t] + 0.1 * shocks[t];
        }
        let series: Vec<Quarter> = (0..n)
            .map(|t| Quarter {
                log_freight: freight[t],
                log_rate: rate[t],
                prev_log_rate: if t == 0 { f64::NAN } else { rate[t - 1] },
                ..quarter("zim", t as i32)
            })
            .collect();
        let out = &pass_through(&series)["zim"];
        let get = |k: &str| out[k].as_f64().unwrap();
        assert!((get("lambda") - lam).abs() < 0.05, "{out}");
        assert!((get("b") - 0.3).abs() < 0.05, "{out}");
        let half_life = 0.5f64.ln() / lam.ln();
        assert!(
            (get("half_life_quarters") - half_life).abs() < 0.15 * half_life,
            "{out}"
        );
        assert_eq!(out["n"], n - 1);
    }

    #[test]
    fn dl_chg_ignores_quarters_reported_after_the_cutoff() {
        let t = 20;
        let late = || {
            let mut p = make_panel();
            p[t - 1].report_date = Date(p[t].cutoff_date.0 + 1);
            p[t - 1].rate_per_teu_usd = 1e9;
            p[t - 1].revenue_usd = 1e9;
            p
        };
        let panel = late();
        let quarter = panel[t].fiscal_period_end;
        let kept = rate_at(&dl_chg(&panel, 8, config::RIDGE_ALPHA), quarter);
        let mut without = late();
        without.remove(t - 1);
        let dropped = rate_at(&dl_chg(&without, 8, config::RIDGE_ALPHA), quarter);
        assert!(
            (kept - dropped).abs() <= 1e-6 * dropped.abs(),
            "{kept} {dropped}"
        );
        assert!(
            kept < 1e4,
            "anchored on the t-2 rate, not the 1e9 row: {kept}"
        );
    }

    #[test]
    fn dl_chg_later_rows_do_not_change_earlier_predictions() {
        let panel = make_panel();
        let last = panel[29].fiscal_period_end;
        let fields = |n: &Nowcast| {
            (
                n.carrier.clone(),
                n.fiscal_period_end,
                n.cutoff_date,
                n.model,
                n.revenue_pred_usd,
                n.rate_per_teu_pred_usd,
            )
        };
        let full: Vec<_> = dl_chg(&panel, 8, config::RIDGE_ALPHA)
            .iter()
            .filter(|n| n.fiscal_period_end <= last)
            .map(fields)
            .collect();
        let head: Vec<_> = dl_chg(&panel[..30], 8, config::RIDGE_ALPHA)
            .iter()
            .map(fields)
            .collect();
        assert!(!head.is_empty());
        assert_eq!(head, full);
    }
}
