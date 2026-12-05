use app::models::User;
use laravel::model::create;
use laravel::testing::prelude::*;

const SECRET: &str = "JBSWY3DPEHPK3PXP";

#[laravel::test]
async fn only_admins_can_ask_for_the_recovery_key(app: Application) -> laravel::Result<()> {
    let viewer = create!(User::factory().viewer() { password: "password" }).await?;

    app.post("/settings/backups/recovery-key")
        .json(json!({ "password": "password" }))
        .await
        .assert_unauthorized();
    app.post("/settings/backups/recovery-key")
        .acting_as(&viewer)
        .json(json!({ "password": "password" }))
        .await
        .assert_forbidden();

    Ok(())
}

#[laravel::test]
async fn the_recovery_key_is_shown_once_the_password_is_confirmed(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory() { password: "password" }).await?;
    let key = app.config().app.key.clone().expect("tests run with an APP_KEY");

    app.post("/settings/backups/recovery-key")
        .acting_as(&admin)
        .json(json!({ "password": "wrong" }))
        .await
        .assert_invalid(&["password"]);

    app.post("/settings/backups/recovery-key")
        .acting_as(&admin)
        .json(json!({ "password": "password" }))
        .follow_redirects()
        .await
        .assert_inertia()
        .component("settings/Backups")
        .equals("confirms_with_code", false)
        .flash("recoveryKey", key.as_str());

    Ok(())
}

#[laravel::test]
async fn an_admin_with_two_factor_also_confirms_with_a_code(app: Application) -> laravel::Result<()> {
    let admin = create!(User::factory().with_two_factor(SECRET, &["aaaaa-bbbbb"]) { password: "password" }).await?;

    app.post("/settings/backups/recovery-key")
        .acting_as(&admin)
        .json(json!({ "password": "password" }))
        .await
        .assert_invalid(&["code"]);
    app.post("/settings/backups/recovery-key")
        .acting_as(&admin)
        .json(json!({ "password": "password", "code": "wrong-code" }))
        .await
        .assert_invalid(&["code"]);

    app.post("/settings/backups/recovery-key")
        .acting_as(&admin)
        .json(json!({ "password": "password", "code": "aaaaa-bbbbb" }))
        .follow_redirects()
        .await
        .assert_inertia()
        .has_flash("recoveryKey");

    Ok(())
}

#[laravel::test]
async fn the_bucket_test_reports_a_bucket_that_is_not_saved(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;

    app.post("/settings/backups/bucket-test")
        .acting_as(&viewer)
        .await
        .assert_forbidden();

    app.post("/settings/backups/bucket-test")
        .acting_as(&admin)
        .from("/settings/backups")
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "backup_bucket_failed");

    Ok(())
}
