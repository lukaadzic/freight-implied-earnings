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

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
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
        &read_json(&derived.join("accuracy.json"))?,
        &read_json(&derived.join("backtest_summary.json"))?,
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
