use app::models::{ApiKey, Monitor, NotificationChannel, StatusPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn viewers_can_look_but_not_change(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let channel = NotificationChannel::factory().create().await?;
    let page = StatusPage::factory().create().await?;
    let monitor_url = format!("/monitors/{}", monitor.id);

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("auth.user.role", "viewer");
    app.get(&monitor_url).acting_as(&viewer).await.assert_ok();
    app.get("/command-palette/results").acting_as(&viewer).await.assert_ok();
    app.get("/settings/api-keys").acting_as(&viewer).await.assert_ok();

    for url in [
        "/monitors/create".to_string(),
        format!("{monitor_url}/edit"),
        "/notifications".to_string(),
        format!("/notifications/{}/edit", channel.id),
        "/status-pages".to_string(),
        format!("/status-pages/{}/edit", page.id),
        "/settings/team".to_string(),
    ] {
        app.get(&url).acting_as(&viewer).await.assert_forbidden();
    }

    app.delete(&monitor_url).acting_as(&viewer).await.assert_forbidden();
    app.post(format!("{monitor_url}/pause"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post("/monitors")
        .acting_as(&viewer)
        .json(json!({ "name": "A" }))
        .await
        .assert_forbidden();
    app.post("/settings/invitations")
        .acting_as(&viewer)
        .json(json!({ "email": "a@example.com", "role": "admin" }))
        .await
        .assert_forbidden();

    app.assert_database_count("monitors", 1).await;
    app.assert_database_count("invitations", 0).await;

    Ok(())
}

#[laravel::test]
async fn admins_reach_the_create_page(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.get("/monitors/create")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("monitors/Create");

    Ok(())
}

#[laravel::test]
async fn a_viewers_api_key_is_read_only(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let token = ApiKey::generate_token();
    create!(ApiKey {
        user: &viewer,
        name: "Dashboard",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    app.get("/api/v1/monitors")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(1);
    app.delete(format!("/api/v1/monitors/{}", monitor.id))
        .token(&token)
        .await
        .assert_forbidden();
    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "A", "probe": { "type": "ping", "host": "a" } }))
        .await
        .assert_forbidden();

    app.assert_database_count("monitors", 1).await;

    Ok(())
}
