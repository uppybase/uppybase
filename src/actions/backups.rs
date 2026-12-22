use std::path::Path;
use std::sync::{Arc, Mutex};

use laravel::db;
use laravel::mail as mailer;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::process::OutputKind;
use laravel::storage::{self, Bytes, Disk};
use laravel::str::Uuid;
use laravel::stream::StreamExt;
use laravel::validation::invalid;

use crate::actions::installation;
use crate::actions::logs::{self, Event};
use crate::jobs::RunBackup;
use crate::mail::{self, BackupFailed};
use crate::models::{
    Backup, BackupDestination, BackupFrequency, BackupSettings, BackupStatus, DayOfWeek, Role, S3Config, User,
};
use crate::support::backup_bucket::BackupBucket;
use crate::support::postgres::{self, Postgres};

const DIRECTORY: &str = "backups";
pub(crate) const DUMP_OPTIONS: [&str; 3] = ["--format=custom", "--no-owner", "--no-privileges"];
const RESTORE_OPTIONS: [&str; 4] = ["--clean", "--if-exists", "--no-owner", "--no-privileges"];

/// Why a backup was not started.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    #[error("No backup destination is turned on.")]
    NoDestination,
    #[error("A backup is already running.")]
    AlreadyRunning,
}

/// Everything an admin chooses about backups.
pub struct Settings {
    pub frequency: BackupFrequency,
    pub run_at: String,
    pub weekday: DayOfWeek,
    pub timezone: String,
    pub keep: i32,
    pub local_enabled: bool,
    /// `None` turns the S3 destination off and forgets its access keys.
    pub s3: Option<Bucket>,
}

pub struct Bucket {
    pub bucket: String,
    pub region: String,
    pub endpoint: Option<String>,
    pub access_key_id: String,
    /// `None` keeps the stored secret, so it need not be sent again.
    pub secret_access_key: Option<String>,
    pub path_style: bool,
}

pub async fn configure(settings: Settings) -> laravel::Result<BackupSettings> {
    let mut current = BackupSettings::current().await?;

    let s3 = match settings.s3 {
        Some(bucket) => Some(bucket.config(current.s3.as_deref())?),
        None => None,
    };

    if settings.frequency != BackupFrequency::Off && !settings.local_enabled && s3.is_none() {
        invalid!(frequency => "Turn on a destination before scheduling backups.");
    }

    // A slot that passed before the schedule was saved is not made up for...
    update!(current {
        frequency: settings.frequency,
        run_at: settings.run_at,
        weekday: settings.weekday,
        timezone: settings.timezone,
        keep: settings.keep,
        local_enabled: settings.local_enabled,
        s3,
        scheduled_through: Some(laravel::now().timestamp()),
    })
    .await?;
    logs::record(Event::BackupSettingsUpdated).await?;

    Ok(current)
}

/// Starts a backup on the queue. Fails with [`Refused`] when there is nowhere to put it or one is underway.
pub async fn start() -> laravel::Result<Vec<Backup>> {
    let backups = plan().await?;

    RunBackup {
        backup_ids: backups.iter().map(|backup| backup.id).collect(),
    }
    .dispatch()
    .await?;

    Ok(backups)
}

/// Records one pending backup per destination, all of the same dump. Fails with [`Refused`] like [`start`].
pub async fn plan() -> laravel::Result<Vec<Backup>> {
    let settings = BackupSettings::current().await?;

    // The settings row is locked while the check and the new rows are made, so two requests at once can't both pass.
    db::transaction(async |_| {
        BackupSettings::query()
            .filter(BackupSettings::id.eq(settings.id))
            .lock_for_update()
            .first()
            .await?;

        let destinations = settings.destinations();

        if destinations.is_empty() {
            return Err(Refused::NoDestination.into());
        }

        let unfinished = Backup::query()
            .filter(Backup::status.is_in([BackupStatus::Pending, BackupStatus::Running]))
            .count()
            .await?;

        if unfinished > 0 {
            return Err(Refused::AlreadyRunning.into());
        }

        let path = dump_path();
        let mut backups = Vec::new();

        for destination in destinations {
            let backup = create!(Backup {
                destination,
                status: BackupStatus::Pending,
                path: &path,
            })
            .await?;

            backups.push(backup);
        }

        Ok(backups)
    })
    .await
}

/// Marks the backups a job gave up on as failed, so they stop blocking the next one.
pub async fn abandon(ids: &[Uuid], reason: &str) -> laravel::Result<()> {
    let unfinished = Backup::query()
        .filter(Backup::id.is_in(ids) & Backup::status.is_in([BackupStatus::Pending, BackupStatus::Running]))
        .get()
        .await?;
    let mut failed = Vec::new();

    for mut backup in unfinished {
        update!(backup {
            status: BackupStatus::Failed,
            error: Some(format!("The backup did not finish: {reason}")),
            finished_at: Some(laravel::now().timestamp()),
        })
        .await?;

        failed.push(backup);
    }

    report_failures(&failed).await;

    Ok(())
}

// Two backups in the same second must not share a file: pruning the older row would delete the newer dump.
fn dump_path() -> String {
    let mut suffix = [0u8; 3];
    getrandom::fill(&mut suffix).expect("the operating system couldn't provide random bytes");

    format!(
        "{DIRECTORY}/uppybase-{}-{}.dump",
        laravel::now().strftime("%Y%m%d-%H%M%S"),
        hex::encode(suffix)
    )
}

/// Dumps the database once and stores the dump on the destination of each planned backup.
/// A failure is recorded on the backups it affects rather than returned, so the people looking at the list see why.
pub async fn run(backups: Vec<Backup>) -> laravel::Result<Vec<Backup>> {
    let mut backups: Vec<Backup> = backups
        .into_iter()
        .filter(|backup| backup.status == BackupStatus::Pending)
        .collect();

    let Some(path) = backups.first().map(|backup| backup.path.clone()) else {
        return Ok(backups);
    };

    for backup in &mut backups {
        update!(backup {
            status: BackupStatus::Running,
            started_at: Some(laravel::now().timestamp()),
        })
        .await?;
    }

    let local = storage::disk("local")?;
    let dumped = dump(&local, &path).await;

    for backup in &mut backups {
        let stored = match (&dumped, backup.destination) {
            (Err(error), _) => Err(error.to_string()),
            (Ok(size), BackupDestination::Local) => Ok(*size),
            (Ok(size), BackupDestination::S3) => upload(&local, &path)
                .await
                .map(|()| *size)
                .map_err(|error| format!("The dump could not be uploaded: {error}")),
        };
        let finished_at = Some(laravel::now().timestamp());

        match stored {
            Ok(size) => {
                update!(backup {
                    status: BackupStatus::Completed,
                    size_bytes: Some(size),
                    finished_at,
                })
                .await?
            }
            Err(error) => {
                update!(backup {
                    status: BackupStatus::Failed,
                    error: Some(error),
                    finished_at,
                })
                .await?
            }
        }

        let event = match backup.status {
            BackupStatus::Completed => Event::BackupCreated,
            _ => Event::BackupFailed,
        };
        logs::record(event)
            .by_system()
            .with("destination", backup.destination.label())
            .with("file", backup.file_name())
            .with("error", &backup.error)
            .await?;
    }

    let is_kept_locally = backups
        .iter()
        .any(|backup| backup.destination == BackupDestination::Local && backup.status == BackupStatus::Completed);

    if !is_kept_locally {
        local.delete(&path).await?;
    }

    prune().await?;
    report_failures(&backups).await;

    Ok(backups)
}

/// Checks that the saved bucket takes a file and lets it be removed again, which is what a backup needs of it.
pub async fn test_bucket() -> laravel::Result<()> {
    let Some(bucket) = disk(BackupDestination::S3).await? else {
        return Err(laravel::Error::msg("Save an S3 bucket before testing it."));
    };
    let path = format!(
        "{DIRECTORY}/connection-test-{}.txt",
        laravel::now().strftime("%Y%m%d-%H%M%S")
    );

    bucket.put(&path, "Written by uppybase to test this bucket.").await?;
    bucket.delete(&path).await
}

/// Starts the scheduled backup once its time has come. Does nothing while the schedule is off.
pub async fn dispatch_due() -> laravel::Result<()> {
    fail_abandoned().await?;

    if !installation::is_active().await? {
        return Ok(());
    }

    let mut settings = BackupSettings::current().await?;
    let now = laravel::now().timestamp();

    if !settings.is_due(now) {
        return Ok(());
    }

    update!(settings {
        scheduled_through: Some(now)
    })
    .await?;

    match start().await {
        Err(error) if error.is::<Refused>() => {
            tracing::warn!(reason = %error, "the scheduled backup was skipped");

            Ok(())
        }
        result => result.map(|_| ()),
    }
}

/// Replaces the database's contents with those of the dump in `file`.
///
/// The dump brings the role of the server it was made on, which is active as a rule. `on_standby`
/// keeps this server from acting on the data while that one still does.
pub async fn restore(file: &Path, on_standby: bool) -> laravel::Result<()> {
    restore_dump(file).await?;
    settle_restored().await?;

    if on_standby {
        installation::stand_by().await?;
    }

    // The log came back as it was when the dump was made, so this is its first entry since.
    logs::record(Event::BackupRestored).by_system().await
}

/// Only `pg_restore`: the database holds the dump's contents afterwards and nothing was tidied yet.
pub(crate) async fn restore_dump(file: &Path) -> laravel::Result<()> {
    postgres::ensure_tool_fits_server("pg_restore").await?;

    let file = file.to_string_lossy();
    let arguments = [&RESTORE_OPTIONS[..], &[file.as_ref()]].concat();

    Postgres::configured()?
        .tool("pg_restore", &arguments)
        .forever()
        .run()
        .await?
        .ensure_successful()?;

    Ok(())
}

/// The disk a backup's dump is on, or `None` for an S3 backup whose bucket is no longer configured.
pub async fn disk(destination: BackupDestination) -> laravel::Result<Option<Disk>> {
    match destination {
        BackupDestination::Local => Ok(Some(storage::disk("local")?)),
        BackupDestination::S3 => {
            let settings = BackupSettings::current().await?;
            let Some(config) = settings.s3.as_deref() else {
                return Ok(None);
            };

            Ok(Some(laravel::resolve::<BackupBucket>().await?.open(config)?))
        }
    }
}

impl Bucket {
    fn config(self, stored: Option<&S3Config>) -> laravel::Result<S3Config> {
        let Some(secret_access_key) = self
            .secret_access_key
            .or_else(|| stored.map(|stored| stored.secret_access_key.clone()))
        else {
            invalid!(s3_secret_access_key => "The secret access key field is required.");
        };

        Ok(S3Config {
            bucket: self.bucket,
            region: self.region,
            endpoint: self.endpoint,
            access_key_id: self.access_key_id,
            secret_access_key,
            path_style: self.path_style,
        })
    }
}

// The dump goes to the local disk first either way: it is streamed there once and uploaded from there...
async fn dump(local: &Disk, path: &str) -> laravel::Result<i64> {
    postgres::ensure_tool_fits_server("pg_dump").await?;

    let mut pg_dump = Postgres::configured()?
        .tool("pg_dump", &DUMP_OPTIONS)
        .timeout(1.hour())
        .quietly()
        .start()?;

    let complaints = Arc::new(Mutex::new(String::new()));
    let heard = Arc::clone(&complaints);
    let dump = pg_dump.chunks().filter_map(move |output| {
        let chunk = match output.kind() {
            OutputKind::Stdout => Some(Ok::<_, laravel::Error>(Bytes::copy_from_slice(output.bytes()))),
            OutputKind::Stderr => {
                if let Ok(mut heard) = heard.lock() {
                    heard.push_str(&output.text());
                }

                None
            }
        };

        async move { chunk }
    });

    local.write_stream(path, dump).await?;

    if pg_dump.wait().await?.failed() {
        let complaints = complaints
            .lock()
            .map(|heard| heard.trim().to_owned())
            .unwrap_or_default();

        return Err(laravel::Error::msg(format!("pg_dump failed: {complaints}")));
    }

    Ok(local.size(path).await?.try_into().unwrap_or(i64::MAX))
}

async fn upload(local: &Disk, path: &str) -> laravel::Result<()> {
    let Some(bucket) = disk(BackupDestination::S3).await? else {
        return Err(laravel::Error::msg("the S3 destination is no longer configured"));
    };

    local.copy_to_disk(&bucket, path).await
}

/// Keeps the newest completed backups of each destination and deletes what came before them, files included.
async fn prune() -> laravel::Result<()> {
    let keep = BackupSettings::current().await?.keep.max(1);

    for destination in [BackupDestination::Local, BackupDestination::S3] {
        let disk = match disk(destination).await {
            Ok(Some(disk)) => disk,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, "outdated backups were not pruned because their disk could not be opened");

                continue;
            }
        };
        let oldest_kept = Backup::query()
            .filter(Backup::destination.eq(destination) & Backup::status.eq(BackupStatus::Completed))
            .order_by(Backup::created_at.desc())
            .order_by(Backup::id.desc())
            .limit(keep as u64)
            .get()
            .await?
            .into_iter()
            .nth(keep as usize - 1);

        let Some(oldest_kept) = oldest_kept else {
            continue;
        };
        let outdated = Backup::query()
            .filter(Backup::destination.eq(destination) & Backup::created_at.lt(oldest_kept.created_at))
            .get()
            .await?;

        for backup in outdated {
            if backup.status == BackupStatus::Completed
                && let Err(error) = disk.delete(&backup.path).await
            {
                tracing::warn!(path = %backup.path, %error, "an outdated backup could not be deleted");

                continue;
            }

            backup.delete().await?;
        }
    }

    Ok(())
}

// A dump is made while its own backup is still running, and that is how the restored rows describe it...
pub(crate) async fn settle_restored() -> laravel::Result<()> {
    let unfinished = Backup::query()
        .filter(Backup::status.is_in([BackupStatus::Pending, BackupStatus::Running]))
        .get()
        .await?;

    for mut backup in unfinished {
        let size = match disk(backup.destination).await {
            Ok(Some(disk)) => disk.size(&backup.path).await.ok(),
            _ => None,
        };

        match size {
            Some(size) => {
                update!(backup {
                    status: BackupStatus::Completed,
                    size_bytes: Some(size.try_into().unwrap_or(i64::MAX)),
                })
                .await?
            }
            None => {
                update!(backup {
                    status: BackupStatus::Failed,
                    error: Some("The backup was still running when the restored dump was made.".to_owned()),
                })
                .await?
            }
        }
    }

    Ok(())
}

// A worker that is killed mid-backup leaves its rows unfinished, which would block every later backup...
async fn fail_abandoned() -> laravel::Result<()> {
    let cutoff = laravel::now().minus(3.hours()).timestamp();
    let abandoned = Backup::query()
        .filter(Backup::status.is_in([BackupStatus::Pending, BackupStatus::Running]) & Backup::created_at.lt(cutoff))
        .get()
        .await?;

    let mut failed = Vec::new();

    for mut backup in abandoned {
        update!(backup {
            status: BackupStatus::Failed,
            error: Some("The backup did not finish. The queue worker may have been stopped while it ran.".to_owned()),
            finished_at: Some(laravel::now().timestamp()),
        })
        .await?;

        failed.push(backup);
    }

    report_failures(&failed).await;

    Ok(())
}

// A backup that was recorded as failed has done its job of saying so; an email that cannot be sent must not undo it.
async fn report_failures(backups: &[Backup]) {
    let failures: Vec<(String, String)> = backups
        .iter()
        .filter(|backup| backup.status == BackupStatus::Failed)
        .map(|backup| {
            (
                backup.destination.label().to_owned(),
                backup.error.clone().unwrap_or_default(),
            )
        })
        .collect();

    if failures.is_empty() {
        return;
    }

    if let Err(error) = email_admins(failures).await {
        tracing::warn!(%error, "the admins could not be emailed about a failed backup");
    }
}

async fn email_admins(failures: Vec<(String, String)>) -> laravel::Result<()> {
    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for admin in &admins {
        mailer::to(admin)
            .queue(BackupFailed {
                sender: sender.clone(),
                failures: failures.clone(),
            })
            .await?;
    }

    Ok(())
}
