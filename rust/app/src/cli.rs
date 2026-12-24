use std::ffi::OsString;

use clap::{Arg, Command, value_parser};

/// The command `units::dispatch` gets when argv names no subcommand.
pub const ROOT: &str = "nowcast";

fn rest() -> Arg {
    Arg::new("args")
        .num_args(0..)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .value_parser(value_parser!(OsString))
}

/// Routes argv to a command. Anything this parser rejects runs the original, so it never
/// has to match every way the original accepts its arguments.
pub fn command() -> Command {
    Command::new(ROOT)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .disable_help_subcommand(true)
        .args_conflicts_with_subcommands(true)
        .arg(rest())
        .subcommand(Command::new("backtest").disable_help_flag(true).arg(rest()))
        .subcommand(Command::new("evaluate").disable_help_flag(true).arg(rest()))
        .subcommand(Command::new("export").disable_help_flag(true).arg(rest()))
        .subcommand(Command::new("figures").disable_help_flag(true).arg(rest()))
        .subcommand(Command::new("freight").disable_help_flag(true).arg(rest()))
        .subcommand(
            Command::new("mechanism")
                .disable_help_flag(true)
                .arg(rest()),
        )
        .subcommand(Command::new("model").disable_help_flag(true).arg(rest()))
        .subcommand(Command::new("panel").disable_help_flag(true).arg(rest()))
        .subcommand(
            Command::new("robustness")
                .disable_help_flag(true)
                .arg(rest()),
        )
}
