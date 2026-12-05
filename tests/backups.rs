use std::io;

use app::actions::backups::{self, Bucket, Refused, Settings};
use app::mail::BackupFailed;
use app::models::{Backup, BackupDestination, BackupFrequency, BackupSettings, BackupStatus, DayOfWeek, User};
use app::support::backup_bucket::BackupBucket;
use app::support::postgres::without_password;
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::storage::{self, FakeDisk};
use laravel::stream::StreamExt;
use laravel::testing::prelude::*;

const DUMP: &str = "PGDMP contents\n";

/// A `pg_dump` new enough for any server that writes [`DUMP`].
fn working_pg_dump() -> ProcessFake {
    process::fake()
        .with(
            "pg_dump --version",
            "pg_dump (PostgreSQL) 99.1 (Debian 99.1-1.pgdg13+1)\n",
        )
        .with("pg_dump *", DUMP)
        .prevent_stray_processes()
}

/// How often the database was dumped, leaving out the version checks.
fn dumps(processes: &ProcessFake) -> usize {
    processes
        .ran()
        .iter()
        .filter(|process| process.arguments().iter().any(|argument| argument == "--format=custom"))
        .count()
}

fn settings(local_enabled: bool, s3_enabled: bool) -> Settings {
    Settings {
        frequency: BackupFrequency::Off,
        run_at: "02:00".into(),
        weekday: DayOfWeek::Monday,
        timezone: "UTC".into(),
        keep: 7,
        local_enabled,
        s3: s3_enabled.then(|| Bucket {
            bucket: "uppybase-backups".into(),
            region: "eu-west-1".into(),
            endpoint: Some("https://objects.example.com".into()),
            access_key_id: "AKIAEXAMPLE".into(),
            secret_access_key: Some("bucket-secret".into()),
            path_style: true,
        }),
    }
}

/// Stands in for the bucket, so an upload stays on this machine.
fn fake_bucket(app: &Application) -> laravel::Result<FakeDisk> {
    let bucket = storage::fake("s3")?;
    app.swap(BackupBucket::fake((*bucket).clone()));

    Ok(bucket)
}

async fn back_up() -> laravel::Result<Vec<Backup>> {
    backups::run(backups::plan().await?).await
}

#[laravel::test]
async fn a_backup_is_dumped_to_the_local_disk(_app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let processes = working_pg_dump();

    let backups = back_up().await?;

    assert_eq!(backups.len(), 1);
    let backup = &backups[0];
    assert_eq!(backup.destination, BackupDestination::Local);
    assert_eq!(backup.status, BackupStatus::Completed);
    assert_eq!(backup.size_bytes, Some(DUMP.len() as i64));
    assert!(backup.error.is_none());
    assert!(backup.started_at.is_some() && backup.finished_at.is_some());
    assert!(backup.path.starts_with("backups/uppybase-") && backup.path.ends_with(".dump"));
    local.assert_contents(&backup.path, DUMP).await;

    processes.assert_ran_where(|process| {
        process.program() == "pg_dump"
            && process.arguments()[0]
                .to_string_lossy()
                .starts_with("--dbname=postgres")
            && process.arguments()[1..] == ["--format=custom", "--no-owner", "--no-privileges"]
            && !process.command().contains("PGPASSWORD")
    });

    Ok(())
}

#[laravel::test]
async fn a_backup_is_uploaded_to_the_bucket_without_staying_on_the_local_disk(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let bucket = fake_bucket(&app)?;
    let _processes = working_pg_dump();
    backups::configure(settings(false, true)).await?;

    let backups = back_up().await?;

    assert_eq!(backups.len(), 1);
    assert_eq!(backups[0].destination, BackupDestination::S3);
    assert_eq!(backups[0].status, BackupStatus::Completed);
    assert_eq!(backups[0].size_bytes, Some(DUMP.len() as i64));
    bucket.assert_contents(&backups[0].path, DUMP).await;
    local.assert_missing(&backups[0].path).await;

    Ok(())
}

#[laravel::test]
async fn one_dump_goes_to_both_destinations(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let bucket = fake_bucket(&app)?;
    let processes = working_pg_dump();
    backups::configure(settings(true, true)).await?;

    let backups = back_up().await?;

    assert_eq!(backups.len(), 2);
    assert!(backups.iter().all(|backup| backup.status == BackupStatus::Completed));
    assert_eq!(backups[0].path, backups[1].path);
    local.assert_contents(&backups[0].path, DUMP).await;
    bucket.assert_contents(&backups[0].path, DUMP).await;
    assert_eq!(dumps(&processes), 1);

    Ok(())
}

#[laravel::test]
async fn a_failing_pg_dump_is_recorded_with_what_it_said(_app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let _processes = process::fake()
        .with("pg_dump --version", "pg_dump (PostgreSQL) 99.1\n")
        .with(
            "pg_dump *",
            process::result()
                .output("PGDMP half a dump\n")
                .error_output("pg_dump: error: connection to server failed\n")
                .exit_code(1),
        );

    let backups = back_up().await?;

    assert_eq!(backups[0].status, BackupStatus::Failed);
    assert_eq!(
        backups[0].error.as_deref(),
        Some("pg_dump failed: pg_dump: error: connection to server failed")
    );
    assert!(backups[0].size_bytes.is_none());
    local.assert_missing(&backups[0].path).await;

    Ok(())
}

#[laravel::test]
async fn a_missing_pg_dump_is_explained(_app: Application) -> laravel::Result<()> {
    let _local = storage::fake("local")?;
    let processes = process::fake().with(
        "pg_dump --version",
        process::result().failed_to_start(io::ErrorKind::NotFound),
    );

    let backups = back_up().await?;

    let error = backups[0].error.as_deref().unwrap_or_default();
    assert_eq!(backups[0].status, BackupStatus::Failed);
    assert!(error.starts_with("pg_dump is not installed"), "{error}");
    assert_eq!(dumps(&processes), 0);

    Ok(())
}

#[laravel::test]
async fn a_pg_dump_older_than_the_server_is_explained(_app: Application) -> laravel::Result<()> {
    let _local = storage::fake("local")?;
    let processes = process::fake().with("pg_dump --version", "pg_dump (PostgreSQL) 9.6.24\n");

    let backups = back_up().await?;

    let error = backups[0].error.as_deref().unwrap_or_default();
    assert_eq!(backups[0].status, BackupStatus::Failed);
    assert!(error.starts_with("pg_dump 9 is older than the PostgreSQL"), "{error}");
    assert_eq!(dumps(&processes), 0);

    Ok(())
}

#[laravel::test]
async fn a_failed_upload_leaves_the_local_backup_intact(_app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let _processes = working_pg_dump();
    backups::configure(settings(true, true)).await?;
    // A bucket that cannot be opened: its endpoint is not a URL...
    let mut broken = BackupSettings::current().await?;
    let mut config = broken.s3.as_deref().cloned().expect("the bucket is configured");
    config.endpoint = Some("not a url".into());
    laravel::model::update!(broken { s3: Some(config) }).await?;

    let backups = back_up().await?;

    let (stored, failed) = (&backups[0], &backups[1]);
    assert_eq!(stored.destination, BackupDestination::Local);
    assert_eq!(stored.status, BackupStatus::Completed);
    assert_eq!(failed.status, BackupStatus::Failed);
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("The dump could not be uploaded"))
    );
    local.assert_contents(&stored.path, DUMP).await;

    Ok(())
}

#[laravel::test]
async fn backups_beyond_the_keep_count_are_pruned_per_destination(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let bucket = fake_bucket(&app)?;
    let _processes = working_pg_dump();
    backups::configure(Settings {
        keep: 2,
        ..settings(true, true)
    })
    .await?;

    let mut old = Vec::new();
    for days_ago in [3, 2, 1] {
        let created_at = laravel::now().minus(days_ago.days());
        let path = format!("backups/old-{days_ago}.dump");

        local.put(&path, "old").await?;
        old.push(create!(Backup::factory() { path: &path, created_at: created_at.clone() }).await?);
    }
    // The bucket holds one old backup, and a failed attempt from before it...
    bucket.put("backups/old-1.dump", "old").await?;
    let failed_upload = create!(Backup::factory().on(BackupDestination::S3) {
        path: "backups/old-2.dump",
        status: BackupStatus::Failed,
        created_at: laravel::now().minus(2.days()),
    })
    .await?;
    let kept_upload = create!(Backup::factory().on(BackupDestination::S3) {
        path: "backups/old-1.dump",
        created_at: laravel::now().minus(1.day()),
    })
    .await?;

    let new = back_up().await?;

    local.assert_missing("backups/old-3.dump").await;
    local.assert_missing("backups/old-2.dump").await;
    local.assert_exists("backups/old-1.dump").await;
    local.assert_exists(&new[0].path).await;
    bucket.assert_exists("backups/old-1.dump").await;
    bucket.assert_exists(&new[0].path).await;

    assert!(Backup::find(old[0].id).await?.is_none());
    assert!(Backup::find(old[1].id).await?.is_none());
    assert!(Backup::find(old[2].id).await?.is_some());
    assert!(Backup::find(failed_upload.id).await?.is_none());
    assert!(Backup::find(kept_upload.id).await?.is_some());
    assert_eq!(Backup::query().count().await?, 4);

    Ok(())
}

#[laravel::test]
async fn a_backup_is_refused_without_a_destination_or_while_one_runs(_app: Application) -> laravel::Result<()> {
    let _local = storage::fake("local")?;
    let processes = working_pg_dump();

    backups::plan().await?;
    let second = backups::plan().await.expect_err("a backup is underway");
    assert!(matches!(second.downcast_ref(), Some(Refused::AlreadyRunning)));

    Backup::query().delete().await?;
    backups::configure(settings(false, false)).await?;
    let nowhere = backups::plan().await.expect_err("no destination is on");
    assert!(matches!(nowhere.downcast_ref(), Some(Refused::NoDestination)));

    processes.assert_nothing_ran();

    Ok(())
}

#[laravel::test]
async fn the_database_password_stays_out_of_the_command_line(_app: Application) {
    assert_eq!(
        without_password("postgres://uppybase:s%40cret@postgres:5432/uppybase?sslmode=disable"),
        (
            "postgres://uppybase@postgres:5432/uppybase?sslmode=disable".to_owned(),
            Some("s@cret".to_owned())
        )
    );
    assert_eq!(
        without_password("postgres://postgres@127.0.0.1/laravel"),
        ("postgres://postgres@127.0.0.1/laravel".to_owned(), None)
    );
}

#[laravel::test]
async fn admins_are_emailed_when_a_backup_fails(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let _local = storage::fake("local")?;
    let _processes = working_pg_dump();
    let admin = User::factory().create().await?;
    User::factory().viewer().create().await?;
    backups::configure(settings(true, true)).await?;
    let mut broken = BackupSettings::current().await?;
    let mut config = broken.s3.as_deref().cloned().expect("the bucket is configured");
    config.endpoint = Some("not a url".into());
    laravel::model::update!(broken { s3: Some(config) }).await?;

    back_up().await?;

    mail.assert_queued_times::<BackupFailed>(1);
    mail.assert_queued_where::<BackupFailed>(|queued| {
        queued.has_to(&admin.email)
            && queued.mailable().failures.len() == 1
            && queued.mailable().failures[0].0 == "S3"
            && queued.mailable().failures[0]
                .1
                .starts_with("The dump could not be uploaded")
    });

    Ok(())
}

#[laravel::test]
async fn a_backup_that_succeeds_sends_no_email(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let _local = storage::fake("local")?;
    let _bucket = fake_bucket(&app)?;
    let _processes = working_pg_dump();
    User::factory().create().await?;
    backups::configure(settings(true, true)).await?;

    back_up().await?;

    mail.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn testing_the_bucket_writes_a_file_and_removes_it_again(app: Application) -> laravel::Result<()> {
    let bucket = fake_bucket(&app)?;

    assert!(backups::test_bucket().await.is_err(), "no bucket is saved yet");

    backups::configure(settings(false, true)).await?;
    backups::test_bucket().await?;

    let left: Vec<_> = bucket.all_files("backups").collect().await;
    assert!(left.is_empty(), "the test file is removed again");

    Ok(())
}

#[laravel::test]
async fn backups_made_in_the_same_second_get_their_own_files(_app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let _processes = working_pg_dump();
    backups::configure(settings(true, false)).await?;

    let first = back_up().await?;
    let second = back_up().await?;

    assert_ne!(first[0].path, second[0].path);
    local.assert_contents(&first[0].path, DUMP).await;
    local.assert_contents(&second[0].path, DUMP).await;

    Ok(())
}

#[laravel::test]
async fn a_backup_its_job_gave_up_on_is_marked_as_failed(_app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let _local = storage::fake("local")?;
    User::factory().create().await?;
    backups::configure(settings(true, false)).await?;
    let planned = backups::plan().await?;

    backups::abandon(&[planned[0].id], "the job timed out").await?;

    let backup = Backup::find_or_fail(planned[0].id).await?;
    assert_eq!(backup.status, BackupStatus::Failed);
    assert_eq!(
        backup.error.as_deref(),
        Some("The backup did not finish: the job timed out")
    );
    mail.assert_queued_times::<BackupFailed>(1);
    assert!(backups::plan().await.is_ok(), "the next backup is no longer refused");

    Ok(())
}
