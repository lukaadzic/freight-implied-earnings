mod backtest;
mod cli;
mod config;
mod data;
mod date;
mod evaluate;
mod export;
mod figures;
mod json;
mod mechanism;
mod model;
mod num;
mod ols;
mod panel;
#[cfg(test)]
mod readme_numbers;
mod rng;
mod robustness;
mod stats;
mod table;
mod units;

use std::process::ExitCode;

fn main() -> ExitCode {
    // the parser takes any argv; if it still refuses one, the root answers it with the usage line
    let matches = cli::command().try_get_matches().unwrap_or_default();
    let (command, sub) = matches.subcommand().unwrap_or((cli::ROOT, &matches));
    units::dispatch(command, sub)
}
