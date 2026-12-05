use app::models::User;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_fresh_installation_sends_guests_to_setup(app: Application) {
    app.get("/").await.assert_redirect_to("/login");
    app.get("/login").await.assert_redirect_to("/setup");
    app.get("/setup").await.assert_inertia().component("auth/Setup");
}

#[laravel::test]
async fn setup_creates_the_first_admin_and_logs_them_in(app: Application) -> laravel::Result<()> {
    let response = app
        .post("/setup")
        .form([
            ("name", "Taylor"),
            ("email", "Taylor@Example.com"),
            ("password", "correct-horse-battery"),
            ("password_confirmation", "correct-horse-battery"),
        ])
        .await;

    let admin = User::query().first_or_fail().await?;
    assert_eq!(admin.email, "taylor@example.com");
    response
        .assert_redirect_to("/setup/mail")
        .assert_authenticated_as(&admin);

    Ok(())
}

#[laravel::test]
async fn setup_rejects_a_weak_or_unconfirmed_password(app: Application) {
    app.post("/setup")
        .form([
            ("name", "Taylor"),
            ("email", "taylor@example.com"),
            ("password", "short"),
            ("password_confirmation", "different"),
        ])
        .await
        .assert_invalid(&["password"]);

    app.assert_database_count("users", 0).await;
}

#[laravel::test]
async fn setup_closes_once_an_admin_exists(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/setup").await.assert_redirect_to("/login");
    app.post("/setup")
        .form([
            ("name", "Intruder"),
            ("email", "intruder@example.com"),
            ("password", "correct-horse-battery"),
            ("password_confirmation", "correct-horse-battery"),
        ])
        .await
        .assert_redirect_to("/login");

    app.assert_database_count("users", 1).await;

    Ok(())
}
