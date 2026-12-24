//! Headline pipeline rerun under fixed variations, plus a freight placebo. Mirrors
//! `robustness.py`.

use std::path::Path;
use std::time::Instant;

use serde_json::{Value, json};

use crate::data::Result;
use crate::json::{self, Object, float};
use crate::panel::{self, Inputs};
use crate::rng::Rng;
use crate::{backtest, config, evaluate, model, stats, table};

const BOOM_YEARS: [i32; 3] = [2020, 2021, 2022];
const CARRIERS: [&str; 4] = ["cosco", "hapag-lloyd", "maersk", "zim"];
const N_DRAWS: usize = 200;
const SEED: u32 = 0;
const PLACEBO_N_BOOT: usize = 200;
const RTOL: f64 = 1e-5; // prices are re-fetched from Yahoo and differ at about 1e-6

#[derive(Default)]
struct Variation {
    drop_years: &'static [i32],
    leave_out: Option<&'static str>,
}

/// (evaluate report, backtest summary). Training is untouched by drop_years.
fn run_config(
    cutoff_days: u32,
    max_lag_periods: usize,
    inputs: &Inputs,
    v: &Variation,
    n_boot: usize,
) -> Result<(Value, Value)> {
    let mut rows = panel::build(cutoff_days, max_lag_periods, inputs);
    let mut prices = inputs.prices.clone();
    if let Some(out) = v.leave_out {
        rows.retain(|r| r.carrier != out);
        prices.retain(|p| p.carrier != out);
    }
    let mut nowcasts = model::fit_predict(&rows, config::MIN_TRAIN_QUARTERS, config::RIDGE_ALPHA);
    nowcasts.retain(|n| !v.drop_years.contains(&n.fiscal_period_end.ymd().0));
    let report = evaluate::evaluate(&nowcasts, &rows)?;
    let book = backtest::trades(&nowcasts, &rows, &prices);
    Ok((report, backtest::summarize(&book, n_boot, 0)))
}

fn mapes(target: &Value) -> Value {
    let models = target["models"].as_object().into_iter().flatten();
    Value::Object(
        models
            .map(|(m, v)| (m.clone(), v["pooled"]["mape"].clone()))
            .collect(),
    )
}

fn entry(name: &str, group: &str, cutoff: u32, lags: usize, report: &Value, s: &Value) -> Value {
    let revenue = &report["revenue"];
    json!({
        "name": name,
        "group": group,
        "cutoff_days": cutoff,
        "max_lag_periods": lags,
        "n_quarters": s["n_quarters"],
        "revenue_mape": mapes(revenue),
        "rate_mape": mapes(&report["rate_per_teu"]),
        "dm_p_dl_vs_naive": revenue["dm"]["naive"]["pooled"]["p_value"],
        "dm_p_dl_vs_seasonal": revenue["dm"]["seasonal"]["pooled"]["p_value"],
        "n_trades": s["n_trades"],
        "hit_rate": s["hit_rate"]["value"],
        "mean_net_ret": s["mean_net_ret"]["value"],
        "t_stat_net_ret": s["t_stat_net_ret"]["value"],
        "boot_low": s["boot_ci95_net_ret"]["low"],
        "boot_high": s["boot_ci95_net_ret"]["high"],
    })
}

/// Err unless the headline entry matches the committed outputs within RTOL.
fn check_headline(entry: &Value, accuracy: &Value, summary: &Value) -> Result<()> {
    let mut pairs = vec![(
        "n_trades".to_string(),
        &entry["n_trades"],
        &summary["n_trades"],
    )];
    for key in ["hit_rate", "mean_net_ret", "t_stat_net_ret"] {
        pairs.push((key.into(), &entry[key], &summary[key]["value"]));
    }
    for (target, name) in [("revenue", "revenue_mape"), ("rate_per_teu", "rate_mape")] {
        for (model, value) in entry[name].as_object().into_iter().flatten() {
            let committed = &accuracy[target]["models"][model]["pooled"]["mape"];
            pairs.push((format!("{name}.{model}"), value, committed));
        }
    }
    for base in ["naive", "seasonal"] {
        let key = format!("dm_p_dl_vs_{base}");
        let committed = &accuracy["revenue"]["dm"][base]["pooled"]["p_value"];
        pairs.push((key.clone(), &entry[key.as_str()], committed));
    }
    let bad: Vec<String> = pairs
        .into_iter()
        .filter(|(_, a, b)| {
            let (a, b) = (
                a.as_f64().unwrap_or(f64::NAN),
                b.as_f64().unwrap_or(f64::NAN),
            );
            // math.isclose with only rel_tol
            !(a == b || (a - b).abs() <= RTOL * a.abs().max(b.abs()))
        })
        .map(|(k, a, b)| format!("{k}: ({a}, {b})"))
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "headline differs from committed outputs: {}",
            bad.join(", ")
        ))
    }
}

pub fn run() -> Result<()> {
    let start = Instant::now();
    let mut inputs = Inputs::load()?;
    let (cutoff, lags) = (config::CUTOFF_DAYS, config::MAX_LAG_PERIODS);
    let mut grid: Vec<(String, &str, u32, usize, Variation)> = vec![(
        "headline".into(),
        "headline",
        cutoff,
        lags,
        Variation::default(),
    )];
    for c in [1, 2, 10] {
        grid.push((
            format!("cutoff_{c}"),
            "cutoff",
            c,
            lags,
            Variation::default(),
        ));
    }
    for k in [3, 9] {
        grid.push((format!("lags_{k}"), "lags", cutoff, k, Variation::default()));
    }
    let boom = Variation {
        drop_years: &BOOM_YEARS,
        leave_out: None,
    };
    grid.push(("ex_2020_2022".into(), "sample", cutoff, lags, boom));
    for c in CARRIERS {
        let out = Variation {
            drop_years: &[],
            leave_out: Some(c),
        };
        grid.push((format!("leave_out_{c}"), "leave_out", cutoff, lags, out));
    }
    let mut configs = Vec::new();
    for (name, group, c, k, v) in &grid {
        let (report, summary) = run_config(*c, *k, &inputs, v, 10_000)?;
        configs.push(entry(name, group, *c, *k, &report, &summary));
    }
    let derived = Path::new(table::DERIVED_DIR);
    check_headline(
        &configs[0],
        &json::read_file(&derived.join("accuracy.json"))?,
        &json::read_file(&derived.join("backtest_summary.json"))?,
    )?;
    println!("headline matches accuracy.json and backtest_summary.json (rtol 1e-5)");

    // permute values across obs_date; obs_date and pub_date stay put
    let values: Vec<f64> = inputs.freight.iter().map(|f| f.value).collect();
    let mut rng = Rng::new(SEED);
    let mut draws: [Vec<f64>; 3] = Default::default();
    for _ in 0..N_DRAWS {
        for (f, v) in inputs.freight.iter_mut().zip(rng.permutation(&values)) {
            f.value = v;
        }
        let (report, summary) =
            run_config(cutoff, lags, &inputs, &Variation::default(), PLACEBO_N_BOOT)?;
        let column = [
            &summary["hit_rate"]["value"],
            &summary["mean_net_ret"]["value"],
            &report["revenue"]["models"]["dl"]["pooled"]["mape"],
        ];
        for (d, v) in draws.iter_mut().zip(column) {
            d.push(v.as_f64().unwrap_or(f64::NAN));
        }
    }
    let head = &configs[0];
    let mut placebo = Object::new();
    for (d, name) in draws
        .iter()
        .zip(["hit_rate", "mean_net_ret", "dl_revenue_mape"])
    {
        placebo.insert(format!("{name}_p2_5"), float(stats::percentile(d, 2.5)));
        placebo.insert(format!("{name}_p97_5"), float(stats::percentile(d, 97.5)));
    }
    placebo.insert("n_draws".into(), json!(N_DRAWS));
    placebo.insert("seed".into(), json!(SEED));
    placebo.insert("actual_hit_rate".into(), head["hit_rate"].clone());
    placebo.insert("actual_mean_net_ret".into(), head["mean_net_ret"].clone());
    placebo.insert(
        "actual_dl_revenue_mape".into(),
        head["revenue_mape"]["dl"].clone(),
    );
    let contains_half = placebo["hit_rate_p2_5"].as_f64() <= Some(0.5)
        && Some(0.5) <= placebo["hit_rate_p97_5"].as_f64();
    let out = json!({
        "configs": configs,
        "note": "out of sample, expanding window; configs fixed before results",
        "placebo": placebo,
    });
    let path = derived.join("robustness.json");
    json::write_file(&path, &out)?;
    println!(
        "wrote {} in {:.0}s",
        path.display(),
        start.elapsed().as_secs_f64()
    );
    if !contains_half {
        println!("placebo hit-rate interval does NOT contain 0.5");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    use crate::data::{Freight, Fundamental, Price};
    use crate::date::Date;

    const FIXTURE_CARRIERS: [&str; 3] = ["cosco", "maersk", "zim"];

    /// Quarterly fundamentals 2016-2024 tied to a monthly freight index, and weekday closes
    /// whose path differs by carrier, so peers move the benchmark.
    fn inputs() -> Inputs {
        let freight: Vec<Freight> = (0..138)
            .map(|i| {
                let obs = Date::from_ymd(2014 + i / 12, (i % 12) as u32 + 1, 1);
                Freight {
                    obs_date: obs,
                    pub_date: Date(obs.0 + 45),
                    value: 100.0 + 30.0 * (f64::from(i) * 0.5).sin() + f64::from(i),
                }
            })
            .collect();
        let mut fundamentals = Vec::new();
        for (c, carrier) in FIXTURE_CARRIERS.iter().enumerate() {
            for q in 0..36 {
                let (y, m) = (2016 + q / 4, (q % 4) as u32 * 3 + 3);
                let end = Date(Date::from_ymd(y + i32::from(m == 12), m % 12 + 1, 1).0 - 1);
                let index = freight[(y - 2014) as usize * 12 + m as usize - 1].value;
                let rate = 800.0 + 4.0 * index + 50.0 * c as f64 + 20.0 * f64::from(q % 4);
                let volume = 1e6 * (1.0 + 0.01 * f64::from(q) + 0.2 * c as f64);
                fundamentals.push(Fundamental {
                    carrier: carrier.to_string(),
                    fiscal_period_end: end,
                    report_date: Date(end.0 + 40),
                    revenue_usd: rate * volume,
                    volume_teu: volume,
                });
            }
        }
        let days = (Date::from_ymd(2015, 6, 1).0..=Date::from_ymd(2025, 6, 30).0)
            .map(Date)
            .filter(|d| d.is_weekday());
        let prices = FIXTURE_CARRIERS
            .iter()
            .enumerate()
            .flat_map(|(c, &carrier)| {
                days.clone().map(move |date| Price {
                    carrier,
                    date,
                    adj_close_usd: 10.0
                        * (c as f64 + 1.0)
                        * (1.0 + 0.2 * (f64::from(date.0) * (0.03 + 0.02 * c as f64)).sin()),
                })
            })
            .collect();
        Inputs {
            fundamentals,
            freight,
            prices,
        }
    }

    fn nowcasts(rows: &[panel::PanelRow]) -> Vec<model::Nowcast> {
        model::fit_predict(rows, config::MIN_TRAIN_QUARTERS, config::RIDGE_ALPHA)
    }

    fn year(n: &model::Nowcast) -> i32 {
        n.fiscal_period_end.ymd().0
    }

    #[test]
    fn shuffle_keeps_values_and_dates() {
        // run() permutes only the values; obs_date and pub_date are never reassigned
        let values: Vec<f64> = (0..12).map(f64::from).collect();
        let out = Rng::new(SEED).permutation(&values);
        let mut sorted = out.clone();
        sorted.sort_by(f64::total_cmp);
        assert_eq!(sorted, values);
        assert_ne!(out, values);
    }

    #[test]
    fn drop_years_removes_only_those_years_from_scoring() {
        let inputs = inputs();
        let rows = panel::build(5, 6, &inputs);
        let all = nowcasts(&rows);
        let all_years: BTreeSet<i32> = all.iter().map(year).collect();
        assert!(BOOM_YEARS.iter().all(|y| all_years.contains(y)));
        let kept: Vec<model::Nowcast> = all
            .into_iter()
            .filter(|n| !BOOM_YEARS.contains(&year(n)))
            .collect();
        let kept_years: BTreeSet<i32> = kept.iter().map(year).collect();
        let expected: BTreeSet<i32> = all_years.difference(&BOOM_YEARS.into()).copied().collect();
        assert_eq!(kept_years, expected);

        let boom = Variation {
            drop_years: &BOOM_YEARS,
            leave_out: None,
        };
        let (report, summary) = run_config(5, 6, &inputs, &boom, 200).unwrap();
        // scored and traded on the kept nowcasts against the full panel: training and actuals
        // still see the boom years
        assert_eq!(report, evaluate::evaluate(&kept, &rows).unwrap());
        let book = backtest::trades(&kept, &rows, &inputs.prices);
        assert!(!book.is_empty());
        assert_eq!(summary, backtest::summarize(&book, 200, 0));
        let n_dl = kept.iter().filter(|n| n.model == "dl").count();
        assert_eq!(report["revenue"]["models"]["dl"]["pooled"]["n"], n_dl);
    }

    #[test]
    fn leave_out_removes_carrier_from_panel_and_prices() {
        let inputs = inputs();
        let out = Variation {
            drop_years: &[],
            leave_out: Some("maersk"),
        };
        let (report, summary) = run_config(5, 6, &inputs, &out, 200).unwrap();
        let scored: Vec<&String> = report["revenue"]["models"]["dl"]["carriers"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(scored, ["cosco", "zim"]);

        let mut rows = panel::build(5, 6, &inputs);
        rows.retain(|r| r.carrier != "maersk");
        let book = |prices: &[Price]| {
            backtest::summarize(&backtest::trades(&nowcasts(&rows), &rows, prices), 200, 0)
        };
        let mut prices = inputs.prices.clone();
        prices.retain(|p| p.carrier != "maersk");
        assert_eq!(summary, book(&prices));
        // maersk as a benchmark peer would have moved the result
        assert_ne!(summary, book(&inputs.prices));
    }

    #[test]
    fn check_headline_errs_on_mismatch() {
        let entry = json!({
            "n_trades": 86,
            "hit_rate": 0.5,
            "mean_net_ret": 0.004,
            "t_stat_net_ret": 0.49,
            "revenue_mape": {"dl": 10.0},
            "rate_mape": {"dl": 8.0},
            "dm_p_dl_vs_naive": 0.1,
            "dm_p_dl_vs_seasonal": 0.2,
        });
        let accuracy = json!({
            "revenue": {
                "models": {"dl": {"pooled": {"mape": 10.0}}},
                "dm": {"naive": {"pooled": {"p_value": 0.1}}, "seasonal": {"pooled": {"p_value": 0.2}}},
            },
            "rate_per_teu": {"models": {"dl": {"pooled": {"mape": 8.0}}}},
        });
        let mut summary = json!({
            "n_trades": 86,
            "hit_rate": {"value": 0.5},
            "mean_net_ret": {"value": 0.004 * (1.0 + 1e-7)},
            "t_stat_net_ret": {"value": 0.49},
        });
        check_headline(&entry, &accuracy, &summary).unwrap();
        summary["hit_rate"]["value"] = json!(0.51);
        let err = check_headline(&entry, &accuracy, &summary).unwrap_err();
        assert!(err.contains("hit_rate"), "{err}");
    }
}
