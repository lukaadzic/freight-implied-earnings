//! The pipeline stages, one per subcommand.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::ArgMatches;

use crate::data::{self, Result};
use crate::date::Date;
use crate::{
    backtest, config, evaluate, export, figures, json, mechanism, model, panel, robustness, table,
};

const USAGE: &str =
    "usage: nowcast {panel,model,evaluate,backtest,robustness,mechanism,figures,export,freight}";

pub fn dispatch(command: &str, matches: &ArgMatches) -> ExitCode {
    // one stage and nothing after it, the way the Python entry point took its argv
    let extra = matches
        .get_many::<OsString>("args")
        .is_some_and(|mut a| a.next().is_some());
    let run: fn() -> Result<()> = match command {
        _ if extra => usage,
        "panel" => run_panel,
        "model" => run_model,
        "evaluate" => run_evaluate,
        "backtest" => run_backtest,
        "robustness" => robustness::run,
        "mechanism" => run_mechanism,
        "export" => export::run,
        "figures" => figures::run,
        "freight" => run_freight,
        _ => usage,
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> Result<()> {
    Err(USAGE.to_string())
}

fn run_panel() -> Result<()> {
    let rows = current_panel()?;
    panel::table(&rows, config::MAX_LAG_PERIODS).write("panel")?;
    println!("{} rows", rows.len());
    Ok(())
}

fn current_panel() -> Result<Vec<panel::PanelRow>> {
    let inputs = panel::Inputs::load()?;
    Ok(panel::build(
        config::CUTOFF_DAYS,
        config::MAX_LAG_PERIODS,
        &inputs,
    ))
}

fn run_model() -> Result<()> {
    let mut nowcasts = model::fit_predict(
        &current_panel()?,
        config::MIN_TRAIN_QUARTERS,
        config::RIDGE_ALPHA,
    );
    nowcasts.sort_by(|a, b| {
        (&a.carrier, a.fiscal_period_end, a.model).cmp(&(&b.carrier, b.fiscal_period_end, b.model))
    });
    model::table(&nowcasts).write("nowcasts")?;
    println!("{}", model::counts(&nowcasts));
    Ok(())
}

fn run_evaluate() -> Result<()> {
    let nowcasts = model::read_table()?;
    let mut report = evaluate::evaluate(&nowcasts, &current_panel()?)?;
    report["sample"] = evaluate::sample(&nowcasts);
    let path = std::path::Path::new(table::DERIVED_DIR).join("accuracy.json");
    json::write_file(&path, &report)?;
    println!("wrote {}", path.display());
    Ok(())
}

fn run_backtest() -> Result<()> {
    let inputs = panel::Inputs::load()?;
    let rows = panel::build(config::CUTOFF_DAYS, config::MAX_LAG_PERIODS, &inputs);
    let book = backtest::trades(&model::read_table()?, &rows, &inputs.prices);
    backtest::table(&book).write("backtest")?;
    let summary = json::dumps(&backtest::summarize(&book, 10_000, 0));
    let path = std::path::Path::new(table::DERIVED_DIR).join("backtest_summary.json");
    std::fs::write(&path, summary.clone() + "\n")
        .map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{summary}");
    Ok(())
}

fn run_mechanism() -> Result<()> {
    let inputs = panel::Inputs::load()?;
    let rows = panel::build(config::CUTOFF_DAYS, config::MAX_LAG_PERIODS, &inputs);
    mechanism::run(&rows, &inputs.freight)
}

/// What `make data` just downloaded: how much freight history there is, how late BLS
/// publishes it, and how many months are missing.
fn run_freight() -> Result<()> {
    let rows = data::load_freight(std::path::Path::new(data::RAW_DIR))?;
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return Err(format!("no freight observations in {}", data::RAW_DIR));
    };
    let month = |d: Date| {
        let (y, m, _) = d.ymd();
        y * 12 + m as i32
    };
    let mut lags: Vec<i32> = rows.iter().map(|r| r.pub_date.0 - r.obs_date.0).collect();
    lags.sort_unstable();
    let mid = lags.len() / 2;
    let median = if lags.len() % 2 == 1 {
        f64::from(lags[mid])
    } else {
        f64::from(lags[mid - 1] + lags[mid]) / 2.0
    };
    // rows are one per month, sorted, so every month not present is a gap
    let gaps = month(last.obs_date) - month(first.obs_date) + 1 - rows.len() as i32;
    let ym = |d: Date| d.to_string()[..7].to_string();
    println!(
        "{} rows, {} to {}",
        rows.len(),
        ym(first.obs_date),
        ym(last.obs_date)
    );
    println!("median pub lag from obs_date: {median:.0} days; gaps: {gaps}");
    Ok(())
}
