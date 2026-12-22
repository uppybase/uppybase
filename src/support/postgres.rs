use std::io;
use std::path::Path;

use laravel::config::database::Source;
use laravel::db;
use laravel::process::Process;
use percent_encoding::percent_decode_str;

use crate::config::backups::Backups;

/// The application's database as PostgreSQL's command-line tools reach it.
pub struct Postgres {
    url: String,
    password: Option<String>,
}

impl Postgres {
    pub fn configured() -> laravel::Result<Self> {
        let config = &laravel::config().database;

        let Some(Source::Url(url)) = config
            .connections
            .get(&config.default)
            .map(|connection| &connection.source)
        else {
            return Err(laravel::Error::msg(
                "Backups need the database to be configured with DATABASE_URL.",
            ));
        };
        let (url, password) = without_password(url);

        Ok(Self { url, password })
    }

    /// `pg_dump` or `pg_restore` with `arguments`, pointed at the application's database.
    pub fn tool(&self, program: &str, arguments: &[&str]) -> Process {
        let dbname = format!("--dbname={}", self.url);
        let program = located(program);
        let command = [program.as_str(), dbname.as_str()]
            .into_iter()
            .chain(arguments.iter().copied())
            .map(str::to_owned)
            .collect::<Vec<_>>();

        // Arguments show up in the process list, so the password travels in the environment instead...
        match &self.password {
            Some(password) => Process::new(command).env("PGPASSWORD", password),
            None => Process::new(command),
        }
    }
}

/// Fails with a message for the person who asked for the backup when `program` cannot work with the server.
pub async fn ensure_tool_fits_server(program: &str) -> laravel::Result<()> {
    let server = server_major().await?;

    let version = match Process::new([located(program).as_str(), "--version"]).run().await {
        Ok(result) => result.output().into_owned(),
        Err(error) if is_not_found(&error) => {
            return Err(laravel::Error::msg(format!(
                "{program} is not installed where the backup runs. Install the PostgreSQL {server} client tools, or set PG_BIN_DIR to the directory that holds them."
            )));
        }
        Err(error) => return Err(error),
    };

    match tool_major(&version) {
        Some(tool) if tool >= server => Ok(()),
        Some(tool) => Err(laravel::Error::msg(format!(
            "{program} {tool} is older than the PostgreSQL {server} server. Install the PostgreSQL {server} client tools."
        ))),
        None => Err(laravel::Error::msg(format!(
            "The version of {program} could not be read from `{}`.",
            version.trim()
        ))),
    }
}

/// `program` as it is run: by name from the `PATH`, or from `PG_BIN_DIR` when that is set.
fn located(program: &str) -> String {
    match &laravel::config().section::<Backups>().pg_bin_dir {
        Some(directory) if !directory.is_empty() => Path::new(directory).join(program).to_string_lossy().into_owned(),
        _ => program.to_owned(),
    }
}

/// Splits the password off a database URL, so the URL can be passed as an argument.
pub fn without_password(url: &str) -> (String, Option<String>) {
    let unchanged = || (url.to_owned(), None);

    let Some((scheme, rest)) = url.split_once("://") else {
        return unchanged();
    };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let Some((credentials, _)) = authority.rsplit_once('@') else {
        return unchanged();
    };
    let Some((user, password)) = credentials.split_once(':') else {
        return unchanged();
    };

    (
        format!("{scheme}://{user}{}", &rest[credentials.len()..]),
        Some(percent_decode_str(password).decode_utf8_lossy().into_owned()),
    )
}

pub async fn server_major() -> laravel::Result<i32> {
    let rows = db::query!("SELECT current_setting('server_version_num')::int AS version")
        .select()
        .await?;
    let version: i32 = match rows.first() {
        Some(row) => row.try_get("version")?,
        None => 0,
    };

    Ok(version / 10_000)
}

// `pg_dump (PostgreSQL) 18.1 (Debian 18.1-1.pgdg13+1)` names the major version in its third word...
fn tool_major(version: &str) -> Option<i32> {
    let number = version.split_whitespace().nth(2)?;
    let digits = number.split(|character: char| !character.is_ascii_digit()).next()?;

    digits.parse().ok()
}

fn is_not_found(error: &laravel::Error) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound)
}
