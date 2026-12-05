use app::jobs::RunBackup;
use app::models::{Backup, BackupDestination, BackupFrequency, BackupSettings, BackupStatus, DayOfWeek, User};
use app::support::backup_bucket::BackupBucket;
use laravel::model::create;
use laravel::queue;
use laravel::storage;
use laravel::testing::prelude::*;

fn form(overrides: serde_json::Value) -> serde_json::Value {
    let mut form = json!({
        "frequency": "weekly",
        "run_at": "03:30",
        "weekday": "sunday",
        "timezone": "Europe/Amsterdam",
        "keep": 14,
        "local_enabled": true,
        "s3_enabled": true,
        "s3_bucket": "uppybase-backups",
        "s3_region": "eu-west-1",
        "s3_endpoint": "https://objects.example.com",
        "s3_access_key_id": "AKIAEXAMPLE",
        "s3_secret_access_key": "bucket-secret",
        "s3_path_style": true,
    });

    if let (Some(form), Some(overrides)) = (form.as_object_mut(), overrides.as_object()) {
        form.extend(overrides.clone());
    }

    form
}

#[laravel::test]
async fn only_admins_reach_the_backups_page(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    Backup::factory().create().await?;

    app.get("/settings/backups").await.assert_redirect_to("/login");
    app.get("/settings/backups").acting_as(&viewer).await.assert_forbidden();
    app.post("/settings/backups")
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.put("/settings/backups/settings")
        .acting_as(&viewer)
        .json(form(json!({})))
        .await
        .assert_forbidden();

    app.get("/settings/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("settings/Backups")
        .equals("settings.frequency", "off")
        .equals("settings.keep", 7)
        .equals("settings.local_enabled", true)
        .equals("settings.s3_enabled", false)
        .has_count("backups", 1)
        .equals("backups.0.status", "completed");

    assert_eq!(BackupSettings::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn settings_are_saved_and_the_bucket_secret_never_comes_back(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.put("/settings/backups/settings")
        .acting_as(&admin)
        .json(form(json!({})))
        .await
        .assert_redirect_to("/settings/backups");

    let settings = BackupSettings::current().await?;
    assert_eq!(settings.frequency, BackupFrequency::Weekly);
    assert_eq!(settings.run_at, "03:30");
    assert_eq!(settings.weekday, DayOfWeek::Sunday);
    assert_eq!(settings.timezone, "Europe/Amsterdam");
    assert_eq!(settings.keep, 14);
    let s3 = settings.s3.as_deref().expect("the bucket is stored");
    assert_eq!(s3.bucket, "uppybase-backups");
    assert_eq!(s3.endpoint.as_deref(), Some("https://objects.example.com"));
    assert_eq!(s3.secret_access_key, "bucket-secret");
    assert!(s3.path_style);

    let stored = laravel::db::query!("SELECT s3 FROM backup_settings").select().await?;
    let stored: String = stored[0].try_get("s3")?;
    assert!(!stored.contains("bucket-secret") && !stored.contains("uppybase-backups"));

    let page = app.get("/settings/backups").acting_as(&admin).await;
    assert!(!page.text().contains("bucket-secret"));
    page.assert_inertia()
        .equals("settings.s3_enabled", true)
        .equals("settings.s3_bucket", "uppybase-backups")
        .equals("settings.s3_access_key_id", "AKIAEXAMPLE")
        .equals("settings.s3_has_secret", true)
        .missing("settings.s3_secret_access_key")
        .missing("settings.s3");

    Ok(())
}

#[laravel::test]
async fn a_blank_secret_keeps_the_stored_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let save = |overrides| {
        app.put("/settings/backups/settings")
            .acting_as(&admin)
            .json(form(overrides))
    };

    save(json!({})).await.assert_redirect_to("/settings/backups");
    save(json!({ "s3_secret_access_key": "", "s3_bucket": "moved-backups" }))
        .await
        .assert_redirect_to("/settings/backups");

    let settings = BackupSettings::current().await?;
    let s3 = settings.s3.as_deref().expect("the bucket is stored");
    assert_eq!(s3.bucket, "moved-backups");
    assert_eq!(s3.secret_access_key, "bucket-secret");

    save(json!({ "s3_secret_access_key": "rotated-secret" }))
        .await
        .assert_redirect_to("/settings/backups");
    let settings = BackupSettings::current().await?;
    assert_eq!(
        settings.s3.as_deref().map(|s3| s3.secret_access_key.as_str()),
        Some("rotated-secret")
    );

    save(json!({ "s3_enabled": false }))
        .await
        .assert_redirect_to("/settings/backups");
    assert!(BackupSettings::current().await?.s3.is_none());

    Ok(())
}

#[laravel::test]
async fn invalid_settings_are_rejected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let cases = [
        (json!({ "s3_secret_access_key": "" }), "s3_secret_access_key"),
        (json!({ "s3_bucket": "" }), "s3_bucket"),
        (json!({ "s3_access_key_id": "" }), "s3_access_key_id"),
        (json!({ "s3_endpoint": "not a url" }), "s3_endpoint"),
        (json!({ "run_at": "25:00" }), "run_at"),
        (json!({ "timezone": "Mars/Olympus" }), "timezone"),
        (json!({ "keep": 0 }), "keep"),
        (json!({ "local_enabled": false, "s3_enabled": false }), "frequency"),
    ];

    for (overrides, field) in cases {
        app.put("/settings/backups/settings")
            .acting_as(&admin)
            .json(form(overrides))
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    assert_eq!(BackupSettings::current().await?.frequency, BackupFrequency::Off);

    Ok(())
}

#[laravel::test]
async fn back_up_now_queues_a_backup(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let admin = User::factory().create().await?;

    app.post("/settings/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/backups");

    let backup = Backup::query().first_or_fail().await?;
    assert_eq!(backup.status, BackupStatus::Pending);
    assert_eq!(backup.destination, BackupDestination::Local);
    queue.assert_pushed_where::<RunBackup>(|job| job.backup_ids == [backup.id]);

    app.post("/settings/backups")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/backups");

    queue.assert_pushed_times::<RunBackup>(1);

    Ok(())
}

#[laravel::test]
async fn a_local_backup_is_downloaded_by_admins_only(app: Application) -> laravel::Result<()> {
    let local = storage::fake("local")?;
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    local
        .put("backups/uppybase-20261205-020000.dump", "PGDMP contents")
        .await?;
    let backup = create!(Backup::factory() { path: "backups/uppybase-20261205-020000.dump" }).await?;
    let unfinished = create!(Backup::factory() { status: BackupStatus::Running }).await?;
    let url = format!("/settings/backups/{}/download", backup.id);

    app.get(&url).await.assert_redirect_to("/login");
    app.get(&url).acting_as(&viewer).await.assert_forbidden();

    let download = app.get(&url).acting_as(&admin).await;
    download.assert_ok().assert_download("uppybase-20261205-020000.dump");
    assert_eq!(download.text(), "PGDMP contents");

    app.get(format!("/settings/backups/{}/download", unfinished.id))
        .acting_as(&admin)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn an_s3_backup_is_downloaded_through_a_temporary_link(app: Application) -> laravel::Result<()> {
    let bucket = storage::fake("s3")?;
    app.swap(BackupBucket::fake((*bucket).clone()));
    let admin = User::factory().create().await?;
    let backup = create!(Backup::factory().on(BackupDestination::S3) { path: "backups/offsite.dump" }).await?;
    let url = format!("/settings/backups/{}/download", backup.id);

    // The bucket is gone from the settings, so there is nothing to sign a link with...
    app.get(&url).acting_as(&admin).await.assert_not_found();

    app.put("/settings/backups/settings")
        .acting_as(&admin)
        .json(form(json!({})))
        .await
        .assert_redirect_to("/settings/backups");

    app.get(&url)
        .acting_as(&admin)
        .await
        .assert_redirect_contains("backups/offsite.dump")
        .assert_redirect_contains("expires=");

    Ok(())
}
