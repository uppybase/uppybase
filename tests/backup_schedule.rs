use app::actions::backups::{self, Settings};
use app::jobs::RunBackup;
use app::models::{Backup, BackupFrequency, BackupStatus, DayOfWeek};
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;
use laravel::time::civil;

fn schedule(frequency: BackupFrequency) -> Settings {
    Settings {
        frequency,
        run_at: "02:00".into(),
        weekday: DayOfWeek::Wednesday,
        timezone: "UTC".into(),
        keep: 7,
        local_enabled: true,
        s3: None,
    }
}

/// Monday 7 December 2026 at the given UTC time.
fn monday_at(app: &Application, hour: i8, minute: i8) -> laravel::Result<()> {
    app.travel_to(civil::date(2026, 12, 7).at(hour, minute, 0, 0).in_tz("UTC")?);

    Ok(())
}

#[laravel::test]
async fn nothing_is_queued_while_the_schedule_is_off(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 1, 0)?;
    backups::configure(schedule(BackupFrequency::Off)).await?;

    app.travel(2.days());
    backups::dispatch_due().await?;

    queue.assert_nothing_pushed();
    assert_eq!(Backup::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_daily_backup_is_queued_once_when_its_time_has_come(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 1, 0)?;
    backups::configure(schedule(BackupFrequency::Daily)).await?;

    backups::dispatch_due().await?;
    queue.assert_nothing_pushed();

    app.travel(61.minutes());
    backups::dispatch_due().await?;
    backups::dispatch_due().await?;

    queue.assert_pushed_times::<RunBackup>(1);
    let planned = Backup::query().get().await?;
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].status, BackupStatus::Pending);
    queue.assert_pushed_where::<RunBackup>(|job| job.backup_ids == [planned[0].id]);

    Backup::query().delete().await?;
    app.travel(1.day());
    backups::dispatch_due().await?;

    queue.assert_pushed_times::<RunBackup>(2);

    Ok(())
}

#[laravel::test]
async fn the_time_of_day_is_read_in_the_chosen_time_zone(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 0, 30)?;
    backups::configure(Settings {
        timezone: "Europe/Amsterdam".into(),
        ..schedule(BackupFrequency::Daily)
    })
    .await?;

    backups::dispatch_due().await?;
    queue.assert_nothing_pushed();

    // 02:05 in Amsterdam, which is an hour ahead of UTC in winter...
    monday_at(&app, 1, 5)?;
    backups::dispatch_due().await?;

    queue.assert_pushed_times::<RunBackup>(1);

    Ok(())
}

#[laravel::test]
async fn a_weekly_backup_waits_for_its_day(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 1, 0)?;
    backups::configure(schedule(BackupFrequency::Weekly)).await?;

    app.travel(26.hours());
    backups::dispatch_due().await?;
    queue.assert_nothing_pushed();

    app.travel(1.day());
    backups::dispatch_due().await?;
    queue.assert_pushed_times::<RunBackup>(1);

    Ok(())
}

#[laravel::test]
async fn a_slot_that_passed_before_the_schedule_was_saved_is_not_made_up_for(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 9, 0)?;
    backups::configure(schedule(BackupFrequency::Daily)).await?;

    backups::dispatch_due().await?;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn a_due_backup_is_skipped_while_another_is_underway(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    monday_at(&app, 1, 0)?;
    backups::configure(schedule(BackupFrequency::Daily)).await?;
    create!(Backup::factory() { status: BackupStatus::Running }).await?;

    app.travel(61.minutes());
    backups::dispatch_due().await?;

    queue.assert_nothing_pushed();

    Ok(())
}

#[laravel::test]
async fn a_backup_its_worker_abandoned_is_marked_as_failed(_app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    let abandoned = create!(Backup::factory() {
        status: BackupStatus::Running,
        created_at: laravel::now().minus(4.hours()),
    })
    .await?;
    let underway = create!(Backup::factory() { status: BackupStatus::Running }).await?;

    backups::dispatch_due().await?;

    let abandoned = Backup::find_or_fail(abandoned.id).await?;
    assert_eq!(abandoned.status, BackupStatus::Failed);
    assert!(
        abandoned
            .error
            .is_some_and(|error| error.starts_with("The backup did not finish"))
    );
    assert_eq!(Backup::find_or_fail(underway.id).await?.status, BackupStatus::Running);

    Ok(())
}
