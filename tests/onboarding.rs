use app::models::{BackupFrequency, BackupSettings, MailSettings, Monitor, NotificationChannel, User};
use laravel::testing::prelude::*;

fn mail_form() -> serde_json::Value {
    json!({ "provider": "resend", "from_address": "status@example.com", "from_name": "Status", "api_key": "re_1" })
}

fn backup_form() -> serde_json::Value {
    json!({
        "frequency": "daily",
        "run_at": "03:30",
        "weekday": "sunday",
        "timezone": "Europe/Amsterdam",
        "keep": 7,
        "local_enabled": true,
        "s3_enabled": false,
    })
}

#[laravel::test]
async fn only_admins_reach_the_optional_setup_steps(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/setup/mail").await.assert_redirect_to("/login");
    app.get("/setup/backups").await.assert_redirect_to("/login");

    app.get("/setup/mail").acting_as(&viewer).await.assert_forbidden();
    app.put("/setup/mail")
        .acting_as(&viewer)
        .json(mail_form())
        .await
        .assert_forbidden();
    app.get("/setup/backups").acting_as(&viewer).await.assert_forbidden();
    app.put("/setup/backups")
        .acting_as(&viewer)
        .json(backup_form())
        .await
        .assert_forbidden();

    app.assert_database_count("mail_settings", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_mail_step_saves_and_moves_on_to_backups(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.get("/setup/mail")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("setup/Mail")
        .equals("stored", false);

    app.put("/setup/mail")
        .acting_as(&admin)
        .json(mail_form())
        .await
        .assert_redirect_to("/setup/backups");

    let settings = MailSettings::current().await?.expect("mail settings are stored");
    assert_eq!(settings.from_address, "status@example.com");

    Ok(())
}

#[laravel::test]
async fn the_backup_step_saves_and_finishes_on_the_dashboard(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.get("/setup/backups")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("setup/Backups")
        .equals("settings.frequency", "off");

    app.put("/setup/backups")
        .acting_as(&admin)
        .json(backup_form())
        .await
        .assert_redirect_to("/");

    assert_eq!(BackupSettings::current().await?.frequency, BackupFrequency::Daily);

    Ok(())
}

#[laravel::test]
async fn a_new_admin_sees_what_is_left_to_set_up(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("onboarding.monitor", false)
        .equals("onboarding.channel", false)
        .equals("onboarding.mail", false)
        .equals("onboarding.backups", false);

    Monitor::factory().create().await?;
    app.put("/setup/mail").acting_as(&admin).json(mail_form()).await;

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("onboarding.monitor", true)
        .equals("onboarding.channel", false)
        .equals("onboarding.mail", true)
        .equals("onboarding.backups", false);

    Ok(())
}

#[laravel::test]
async fn the_list_goes_away_once_everything_is_done(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Monitor::factory().create().await?;
    NotificationChannel::factory().create().await?;
    app.put("/setup/mail").acting_as(&admin).json(mail_form()).await;
    app.put("/setup/backups").acting_as(&admin).json(backup_form()).await;

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("onboarding", json!(null));

    Ok(())
}

#[laravel::test]
async fn viewers_never_see_the_list(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("onboarding", json!(null));
    app.post("/onboarding/dismissal")
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn dismissing_the_list_hides_it_for_that_admin_only(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let other = User::factory().create().await?;

    app.post("/onboarding/dismissal")
        .acting_as(&admin)
        .await
        .assert_redirect();
    let admin = User::query().filter(User::id.eq(admin.id)).first_or_fail().await?;
    assert!(admin.onboarding_dismissed_at.is_some());

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("onboarding", json!(null));
    app.get("/")
        .acting_as(&other)
        .await
        .assert_inertia()
        .equals("onboarding.monitor", false);

    Ok(())
}
