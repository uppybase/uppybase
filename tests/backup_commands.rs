use std::path::PathBuf;

use app::actions::backups::{self, Settings};
use app::actions::installation;
use app::models::{Backup, BackupFrequency, BackupStatus, DayOfWeek, InstallationRole};
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::storage;
use laravel::testing::prelude::*;

const QUESTION: &str = "This replaces everything in the database with the backup's contents. Continue?";

fn postgres_tools() -> ProcessFake {
    process::fake()
        .with("pg_dump --version", "pg_dump (PostgreSQL) 99.1\n")
        .with("pg_restore --version", "pg_restore (PostgreSQL) 99.1\n")
        .with("pg_dump *", "PGDMP contents\n")
        .with("pg_restore *", "")
        .prevent_stray_processes()
}

fn restores(processes: &ProcessFake) -> usize {
    processes
        .ran()
        .iter()
        .filter(|process| process.program() == "pg_restore" && process.arguments()[0] != "--version")
        .count()
}

/// A file that exists, standing in for a dump; the faked `pg_restore` never reads it.
fn dump_file(name: &str) -> laravel::Result<PathBuf> {
    let file = std::env::temp_dir().join(format!("uppybase-{}-{name}.dump", std::process::id()));
    std::fs::write(&file, "PGDMP")?;

    Ok(file)
}

#[laravel::test]
async fn backup_run_makes_a_backup_right_away(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let _processes = postgres_tools();

    app.command("backup:run")
        .await
        .assert_successful()
        .assert_error_output_contains("Stored backups/uppybase-")
        .assert_error_output_contains("on local disk");

    let backup = Backup::query().first_or_fail().await?;
    assert_eq!(backup.status, BackupStatus::Completed);
    local.assert_exists(&backup.path).await;

    Ok(())
}

#[laravel::test]
async fn backup_run_fails_with_the_reason(app: Application) -> laravel::Result<()> {
    let _local = storage::fake("local")?;
    let _processes = process::fake().with("pg_dump --version", "pg_dump (PostgreSQL) 9.6.24\n");

    app.command("backup:run")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("pg_dump 9 is older than the PostgreSQL");

    backups::configure(Settings {
        frequency: BackupFrequency::Off,
        run_at: "02:00".into(),
        weekday: DayOfWeek::Monday,
        timezone: "UTC".into(),
        keep: 7,
        local_enabled: false,
        s3: None,
    })
    .await?;
    Backup::query().delete().await?;

    app.command("backup:run")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("No backup destination is turned on.");

    Ok(())
}

#[laravel::test]
async fn backup_restore_asks_before_it_replaces_the_database(app: Application) -> laravel::Result<()> {
    let processes = postgres_tools();
    let file = dump_file("declined")?;

    app.command_args(["backup:restore", &file.to_string_lossy()])
        .expects_confirmation(QUESTION, false)
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Nothing was restored.");

    assert_eq!(restores(&processes), 0);

    app.command_args(["backup:restore", &file.to_string_lossy()])
        .expects_confirmation(QUESTION, true)
        .await
        .assert_successful();

    assert_eq!(restores(&processes), 1);
    std::fs::remove_file(file)?;

    Ok(())
}

#[laravel::test]
async fn backup_restore_with_force_runs_pg_restore_without_asking(app: Application) -> laravel::Result<()> {
    let processes = postgres_tools();
    let file = dump_file("forced")?;
    let path = file.to_string_lossy().into_owned();

    app.command_args(["backup:restore", &path, "--force"])
        .await
        .assert_successful()
        .assert_error_output_contains("Restored");

    processes.assert_ran_where(|process| {
        process.program() == "pg_restore"
            && process.arguments()[0]
                .to_string_lossy()
                .starts_with("--dbname=postgres")
            && process.arguments()[1..5] == ["--clean", "--if-exists", "--no-owner", "--no-privileges"]
            && process.arguments()[5] == path.as_str()
            && process.timeout().is_none()
    });
    std::fs::remove_file(file)?;

    Ok(())
}

#[laravel::test]
async fn backup_restore_on_standby_keeps_the_copy_from_acting(app: Application) -> laravel::Result<()> {
    let _processes = postgres_tools();
    let file = dump_file("standby")?;
    let path = file.to_string_lossy().into_owned();

    app.command_args(["backup:restore", &path, "--force"])
        .await
        .assert_successful();
    assert_eq!(installation::role().await?, InstallationRole::Active);

    app.command_args(["backup:restore", &path, "--force", "--standby"])
        .await
        .assert_successful()
        .assert_error_output_contains("installation:activate");
    assert_eq!(installation::role().await?, InstallationRole::Standby);
    std::fs::remove_file(file)?;

    Ok(())
}

#[laravel::test]
async fn a_restore_settles_the_backups_the_dump_caught_in_progress(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let _processes = postgres_tools();
    let file = dump_file("settled")?;
    local.put("backups/finished.dump", "PGDMP contents").await?;
    let finished = create!(Backup::factory() {
        status: BackupStatus::Running,
        path: "backups/finished.dump",
        size_bytes: None::<i64>,
    })
    .await?;
    let lost = create!(Backup::factory() { status: BackupStatus::Running, path: "backups/lost.dump" }).await?;

    app.command_args(["backup:restore", &file.to_string_lossy(), "--force"])
        .await
        .assert_successful();

    let finished = Backup::find_or_fail(finished.id).await?;
    assert_eq!(finished.status, BackupStatus::Completed);
    assert_eq!(finished.size_bytes, Some(14));
    assert_eq!(Backup::find_or_fail(lost.id).await?.status, BackupStatus::Failed);
    std::fs::remove_file(file)?;

    Ok(())
}

#[laravel::test]
async fn backup_restore_refuses_a_file_that_is_not_there(app: Application) {
    let processes = postgres_tools();

    app.command("backup:restore /nowhere/uppybase.dump --force")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("is not a file");

    processes.assert_nothing_ran();
}

#[laravel::test]
async fn backup_restore_reports_a_failing_pg_restore(app: Application) -> laravel::Result<()> {
    let _processes = process::fake()
        .with("pg_restore --version", "pg_restore (PostgreSQL) 99.1\n")
        .with(
            "pg_restore *",
            process::result()
                .error_output("pg_restore: error: input file does not appear to be a valid archive\n")
                .exit_code(1),
        );
    let file = dump_file("invalid")?;

    app.command_args(["backup:restore", &file.to_string_lossy(), "--force"])
        .await
        .assert_failed();

    std::fs::remove_file(file)?;

    Ok(())
}
