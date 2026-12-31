//! `uppy`, the command-line client of uppybase.

mod api;
mod apply;
mod args;
mod console;
mod document;
mod export;
mod failure;
mod maintenance;
mod plan;
mod schema;
mod secrets;
mod validate;
mod version;

use clap::Parser;
use clap::error::ErrorKind;

use args::{Cli, Command, MaintenanceCommand};
use failure::{ERROR, Outcome, RUN_FAILED};

fn main() {
    let cli = Cli::try_parse().unwrap_or_else(|error| misused(&error));
    let is_run = matches!(&cli.command, Command::Maintenance(MaintenanceCommand::Run(_)));

    let code = run(cli).unwrap_or_else(|failure| {
        console::error(&failure.message);

        if is_run { RUN_FAILED } else { failure.code }
    });

    std::process::exit(code);
}

fn run(cli: Cli) -> Outcome {
    match cli.command {
        Command::Validate(args) => validate::run(&args),
        Command::Plan(args) => apply::plan(&args, &cli.connection),
        Command::Apply(args) => apply::apply(&args, &cli.connection),
        Command::Export(args) => export::run(&args, &cli.connection),
        Command::Maintenance(command) => maintenance::run(command, &cli.connection),
        Command::Version => version::run(&cli.connection),
    }
}

/// clap ends wrong usage with 2, which `plan --detailed-exitcode` uses for changes.
fn misused(error: &clap::Error) -> ! {
    let _ = error.print();

    let code = match error.kind() {
        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => 0,
        _ if args::asks_for_run(std::env::args_os()) => RUN_FAILED,
        _ => ERROR,
    };

    std::process::exit(code)
}
