use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};

const EXIT_CODES: &str = "\
Exit codes:
  0  fine
  1  an error, also in how the command was typed
  2  there are changes (only `plan --detailed-exitcode`)
  3  a conflict with what is stored
  4  the server cannot be reached
`maintenance run` ends with the code of its command instead.";

#[derive(Parser)]
#[command(
    name = "uppy",
    version,
    about = "The command-line client of uppybase",
    after_help = EXIT_CODES,
    max_term_width = 100
)]
pub struct Cli {
    #[command(flatten)]
    pub connection: Connection,
    #[command(subcommand)]
    pub command: Command,
}

/// The key itself is no option on purpose: it would end up in the process list and the shell history.
#[derive(Args)]
pub struct Connection {
    /// Address of uppybase, such as https://uptime.example.com [env: UPPYBASE_URL]
    #[arg(long, global = true, value_name = "URL")]
    pub url: Option<String>,
    /// File that holds the API key, instead of the variable UPPYBASE_API_KEY
    #[arg(long, global = true, value_name = "FILE")]
    pub api_key_file: Option<PathBuf>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Check the files without a server
    Validate(ValidateArgs),
    /// Show what applying the files would change
    Plan(PlanArgs),
    /// Show the plan, ask, and carry it out
    Apply(ApplyArgs),
    /// Print what is stored as YAML
    Export(ExportArgs),
    /// Hold alerts back while you work on something
    #[command(subcommand)]
    Maintenance(MaintenanceCommand),
    /// Show the version of uppy and of the server
    Version,
}

#[derive(Args)]
pub struct Files {
    /// A file, a directory of .yaml, .yml and .json files, or - for standard input. Repeat for more
    #[arg(short, long = "file", value_name = "PATH", default_value = "uppy.yaml")]
    pub files: Vec<PathBuf>,
}

#[derive(Args)]
pub struct ValidateArgs {
    #[command(flatten)]
    pub files: Files,
}

#[derive(Args)]
pub struct Choices {
    /// Switch off what is no longer in the files; `--prune=delete` deletes it
    #[arg(
        long,
        value_enum,
        value_name = "HOW",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "pause"
    )]
    pub prune: Option<Prune>,
    /// Refuse the whole run when it would prune more than this [default: 20, by the server]
    #[arg(long, value_name = "N")]
    pub max_prunes: Option<u32>,
    /// Let pruning take the last ones of a kind, such as `monitors`. Repeat for more
    #[arg(long, value_name = "KIND")]
    pub allow_empty: Vec<String>,
    /// Take over what nothing manages yet; `--adopt=any` also what another tool or scope manages
    #[arg(
        long,
        value_enum,
        value_name = "WHAT",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "unmanaged"
    )]
    pub adopt: Option<Adopt>,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Prune {
    None,
    Pause,
    Delete,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Adopt {
    None,
    Unmanaged,
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Output {
    Text,
    /// The answer of the server, for scripts
    Json,
}

#[derive(Args)]
pub struct PlanArgs {
    #[command(flatten)]
    pub files: Files,
    #[command(flatten)]
    pub choices: Choices,
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
    /// End with 2 when there are changes
    #[arg(long)]
    pub detailed_exitcode: bool,
}

#[derive(Args)]
pub struct ApplyArgs {
    #[command(flatten)]
    pub files: Files,
    #[command(flatten)]
    pub choices: Choices,
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
    /// Carry it out without asking
    #[arg(short, long)]
    pub yes: bool,
    /// Only carry out the plan with this fingerprint, as `uppy plan` printed it
    #[arg(long, value_name = "FINGERPRINT")]
    pub expect: Option<String>,
}

#[derive(Args)]
pub struct ExportArgs {
    /// The scope to export; with --unmanaged, the scope to write into the file
    #[arg(long)]
    pub scope: String,
    /// The tool that manages it
    #[arg(long, default_value = "uppy", conflicts_with = "unmanaged")]
    pub tool: String,
    /// Export what nothing manages yet, to take it over with `uppy apply --adopt`
    #[arg(long)]
    pub unmanaged: bool,
    /// Only these kinds, such as monitors,services
    #[arg(long, value_name = "KINDS", value_delimiter = ',')]
    pub kinds: Vec<String>,
    /// `json` prints the same document as JSON
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
}

#[derive(Subcommand)]
pub enum MaintenanceCommand {
    /// Start maintenance now, or go on with the maintenance that has this key
    Start(StartArgs),
    /// Have maintenance in progress go on for at least this long from now
    Renew(RenewArgs),
    /// End maintenance now and have the monitors checked
    Finish(FinishArgs),
    /// Hold maintenance around a command, such as a deploy
    Run(RunArgs),
}

#[derive(Args)]
#[group(id = "covers", required = true, multiple = true)]
pub struct Covers {
    /// Monitors with this tag. Repeat for monitors with any of them
    #[arg(long = "tag", value_name = "NAME")]
    pub tags: Vec<String>,
    /// Monitors in this group. Together with --tag a monitor has to match both
    #[arg(long = "group", value_name = "NAME")]
    pub groups: Vec<String>,
    /// Monitors in this environment
    #[arg(long = "environment", value_name = "NAME")]
    pub environments: Vec<String>,
    /// Monitors of the service with this key
    #[arg(long = "service", value_name = "KEY")]
    pub services: Vec<String>,
    /// The monitor with this key, on top of what the others match
    #[arg(long = "monitor", value_name = "KEY")]
    pub monitors: Vec<String>,
}

#[derive(Args)]
pub struct Described {
    /// What the work is called
    #[arg(long, default_value = "Deploy")]
    pub title: String,
    /// More about it. Visitors of a status page can read this
    #[arg(long)]
    pub description: Option<String>,
}

#[derive(Args)]
pub struct StartArgs {
    /// A key of your own, to renew and finish it by
    #[arg(long)]
    pub key: String,
    /// How long it lasts when nobody finishes it, such as 10m or 1h30m
    #[arg(long = "for", value_name = "DURATION", value_parser = window_minutes)]
    pub minutes: u32,
    #[command(flatten)]
    pub covers: Covers,
    #[command(flatten)]
    pub described: Described,
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
}

#[derive(Args)]
pub struct RenewArgs {
    #[arg(long)]
    pub key: String,
    /// How long from now it should at least go on, such as 10m
    #[arg(long = "for", value_name = "DURATION", value_parser = window_minutes)]
    pub minutes: u32,
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
}

#[derive(Args)]
pub struct FinishArgs {
    #[arg(long)]
    pub key: String,
    #[arg(short, long, value_enum, default_value = "text")]
    pub output: Output,
}

#[derive(Args)]
pub struct RunArgs {
    /// A key of your own. Commands that can run at the same moment need one each [default: a new one]
    #[arg(long)]
    pub key: Option<String>,
    /// How long it lasts when uppy is gone. While the command runs, it is renewed halfway
    #[arg(long = "for", value_name = "DURATION", default_value = "10m", value_parser = window_minutes)]
    pub minutes: u32,
    /// Stop renewing after this long, though the command goes on [default: 1h, or --for if longer]
    #[arg(long, value_name = "DURATION", value_parser = minutes)]
    pub max: Option<u32>,
    /// Do not run the command when the server cannot be reached
    #[arg(long)]
    pub required: bool,
    #[command(flatten)]
    pub covers: Covers,
    #[command(flatten)]
    pub described: Described,
    /// The command to run, after --
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<OsString>,
}

/// The server lasts one window a day at most.
fn window_minutes(text: &str) -> Result<u32, String> {
    match minutes(text)? {
        minutes @ 1..=1440 => Ok(minutes),
        _ => Err("maintenance lasts a day at most".into()),
    }
}

fn minutes(text: &str) -> Result<u32, String> {
    let wrong = || String::from("write whole minutes, hours or both, such as 10m, 2h or 1h30m");
    let mut rest = text;
    let mut total: u32 = 0;

    for (unit, worth) in [('h', 60), ('m', 1)] {
        if let Some((amount, after)) = rest.split_once(unit) {
            if !amount.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(wrong());
            }
            let amount: u32 = amount.parse().map_err(|_| wrong())?;
            total = amount
                .checked_mul(worth)
                .and_then(|minutes| total.checked_add(minutes))
                .ok_or_else(wrong)?;
            rest = after;
        }
    }

    if !rest.is_empty() || total == 0 {
        return Err(wrong());
    }

    Ok(total)
}

/// Whether these arguments, which clap refused, were meant for `maintenance run`.
pub fn asks_for_run(arguments: impl Iterator<Item = OsString>) -> bool {
    let words: Vec<OsString> = arguments.take_while(|argument| argument != "--").collect();
    let command = words.iter().position(|word| word == "maintenance");

    command.is_some_and(|at| words[at..].iter().any(|word| word == "run"))
}

pub fn duration(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes}m"),
        (hours, 0) => format!("{hours}h"),
        (hours, minutes) => format!("{hours}h{minutes}m"),
    }
}

/// How long a minute of maintenance takes. Only a debug build can be told otherwise, so that the tests do not have to
/// wait for real ones.
pub fn minute() -> Duration {
    testing("UPPY_TEST_MINUTE_MS").unwrap_or(Duration::from_secs(60))
}

pub fn testing(variable: &str) -> Option<Duration> {
    if !cfg!(debug_assertions) {
        return None;
    }

    std::env::var(variable).ok()?.parse().ok().map(Duration::from_millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_whole_minutes() {
        assert_eq!(minutes("10m"), Ok(10));
        assert_eq!(minutes("2h"), Ok(120));
        assert_eq!(minutes("1h30m"), Ok(90));

        for wrong in [
            "",
            "10",
            "90s",
            "m",
            "1m1h",
            "-5m",
            "+5m",
            "0m",
            "1h30",
            "99999999999h",
            "99999999h",
        ] {
            assert!(minutes(wrong).is_err(), "{wrong}");
        }
        assert!(window_minutes("24h").is_ok());
        assert!(window_minutes("25h").is_err());
    }

    #[test]
    fn durations_are_shown_as_they_are_written() {
        assert_eq!(duration(10), "10m");
        assert_eq!(duration(60), "1h");
        assert_eq!(duration(90), "1h30m");
    }
}
