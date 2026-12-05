use app::jobs::RunBackup;
use app::models::{ApiKey, Backup, BackupStatus, User};
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;

async fn token_for(user: &User) -> laravel::Result<String> {
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

#[laravel::test]
async fn admins_list_backups_newest_first(app: Application) -> laravel::Result<()> {
    let token = token_for(&User::factory().create().await?).await?;
    create!(Backup::factory() { created_at: laravel::now().minus(1.day()) }).await?;
    create!(Backup::factory() {
        status: BackupStatus::Failed,
        size_bytes: None::<i64>,
        error: Some("pg_dump failed: out of disk space".to_owned()),
    })
    .await?;

    app.get("/api/v1/backups")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(2)
        .assert_json_path("0.status", "failed")
        .assert_json_path("0.destination", "local")
        .assert_json_path("0.error", "pg_dump failed: out of disk space")
        .assert_json_path("1.status", "completed")
        .assert_json_path("1.size_bytes", 1024);

    Ok(())
}

#[laravel::test]
async fn admins_start_a_backup(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let token = token_for(&User::factory().create().await?).await?;

    let started = app.post("/api/v1/backups").token(&token).await;

    started
        .assert_status(202)
        .assert_json_count(1)
        .assert_json_path("0.status", "pending")
        .assert_json_path("0.destination", "local");
    let backup = Backup::query().first_or_fail().await?;
    queue.assert_pushed_where::<RunBackup>(|job| job.backup_ids == [backup.id]);

    app.post("/api/v1/backups")
        .token(&token)
        .await
        .assert_status(409)
        .assert_json_path("message", "A backup is already running.");
    queue.assert_pushed_times::<RunBackup>(1);

    Ok(())
}

#[laravel::test]
async fn viewers_and_guests_cannot_use_the_backups_api(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let token = token_for(&User::factory().viewer().create().await?).await?;

    app.get("/api/v1/backups").token(&token).await.assert_forbidden();
    app.post("/api/v1/backups").token(&token).await.assert_forbidden();
    app.get("/api/v1/backups").await.assert_unauthorized();
    app.post("/api/v1/backups").await.assert_unauthorized();

    queue.assert_nothing_pushed();

    Ok(())
}
