//! The stages Rust answers. Anything not matched here runs the Python original.

use std::process::ExitCode;

use clap::ArgMatches;

use crate::data::Result;
use crate::{
    backtest, config, evaluate, export, figures, json, mechanism, model, panel, robustness, table,
};

pub fn dispatch(command: &str, _matches: &ArgMatches) -> Option<ExitCode> {
    let run: fn() -> Result<()> = match command {
        "panel" => run_panel,
        "model" => run_model,
        "evaluate" => run_evaluate,
        "backtest" => run_backtest,
        "robustness" => robustness::run,
        "mechanism" => run_mechanism,
        "export" => export::run,
        "figures" => figures::run,
        _ => return None,
    };
    Some(match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    })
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
