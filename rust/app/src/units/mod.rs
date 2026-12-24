//! The stages Rust answers. Anything not matched here runs the Python original.

use std::process::ExitCode;

use clap::ArgMatches;

use crate::data::Result;
use crate::{config, panel};

pub fn dispatch(command: &str, _matches: &ArgMatches) -> Option<ExitCode> {
    let run: fn() -> Result<()> = match command {
        "panel" => run_panel,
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
    let inputs = panel::Inputs::load()?;
    let rows = panel::build(config::CUTOFF_DAYS, config::MAX_LAG_PERIODS, &inputs);
    panel::table(&rows, config::MAX_LAG_PERIODS).write("panel")?;
    println!("{} rows", rows.len());
    Ok(())
}
