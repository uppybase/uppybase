use std::path::PathBuf;

use laravel::console::{Console, command};

use crate::actions::backups::{self, Refused};
use crate::models::BackupStatus;

/// Back up the database now, to the destinations set under Settings → Backups.
#[command("backup:run")]
async fn run_backup(console: &mut Console) -> laravel::Result<u8> {
    let planned = match backups::plan().await {
        Err(error) if error.is::<Refused>() => {
            console.error(error.to_string());

            return Ok(1);
        }
        planned => planned?,
    };

    let backups = backups::run(planned).await?;
    let mut failed = false;

    for backup in backups {
        match backup.status {
            BackupStatus::Completed => console.success(format!(
                "Stored {} on {} ({} bytes).",
                backup.path,
                backup.destination.label(),
                backup.size_bytes.unwrap_or_default()
            )),
            _ => {
                failed = true;
                console.error(format!(
                    "The backup to {} failed: {}",
                    backup.destination.label(),
                    backup.error.unwrap_or_default()
                ));
            }
        }
    }

    Ok(u8::from(failed))
}

/// Replace the database's contents with a backup. Stop the app, worker and scheduler first.
#[command("backup:restore")]
async fn restore_backup(
    /// The dump to restore, as made by a backup or by `pg_dump --format=custom`.
    file: PathBuf,
    /// Restore without asking for confirmation.
    #[arg(long)]
    force: bool,
    /// Keep this server from checking and alerting afterwards, for a copy of an installation that still runs elsewhere.
    #[arg(long)]
    standby: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if !file.is_file() {
        console.error(format!("{} is not a file.", file.display()));

        return Ok(1);
    }

    let confirmed = force
        || console
            .confirm("This replaces everything in the database with the backup's contents. Continue?")
            .default(false)
            .await?;

    if !confirmed {
        console.info("Nothing was restored.");

        return Ok(1);
    }

    backups::restore(&file, standby).await?;

    console.success(format!("Restored {}.", file.display()));
    console.note(
        "APP_KEY",
        "Stored secrets are readable only with the APP_KEY the backup was made with.",
    );

    if standby {
        console.note(
            "Standby",
            "This server checks nothing and sends no alerts until you run installation:activate.",
        );
    }

    Ok(0)
}
