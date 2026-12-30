use app::models::{MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, StatusPage, Tag, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_palette_opens_with_the_monitors_that_need_attention(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    create!(Monitor::factory() { name: "Archive", status: MonitorStatus::Up }).await?;
    create!(Monitor::factory().push() { name: "Backup", status: MonitorStatus::Down }).await?;
    create!(StatusPage::factory() { name: "Archive" }).await?;

    app.get("/command-palette/results")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json_path("monitors.0.name", "Backup")
        .assert_json_path("monitors.0.kind", "push")
        .assert_json_path("monitors.1.name", "Archive")
        .assert_json_path("monitors.1.target", "https://example.com/health")
        .assert_json_path("monitors_total", 2)
        .assert_json_path("status_pages", json!([]))
        .assert_json_missing_path("monitors.0.push_token");

    Ok(())
}

#[laravel::test]
async fn the_palette_finds_monitors_by_every_word_wherever_it_is(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let billing = create!(Tag::factory() { name: "billing" }).await?;
    let api = create!(Monitor::factory() {
        name: "API",
        group_id: Some(acme.id),
        environment_id: Some(production.id),
    })
    .await?;
    api.tags().attach(&billing).await?;
    create!(Monitor::factory() { name: "Website", group_id: Some(acme.id) }).await?;

    for search in ["api", "ACME%20bil", "production", "health%20billing"] {
        app.get(format!("/command-palette/results?search={search}"))
            .acting_as(&viewer)
            .await
            .assert_ok()
            .assert_json_path("monitors_total", 1)
            .assert_json_path("monitors.0.name", "API")
            .assert_json_path("monitors.0.group", "Acme")
            .assert_json_path("monitors.0.environment", "Production")
            .assert_json_path("monitors.0.tags", json!(["billing"]));
    }

    app.get("/command-palette/results?search=acme")
        .acting_as(&viewer)
        .await
        .assert_json_path("monitors_total", 2)
        .assert_json_path("groups.0.name", "Acme")
        .assert_json_path("groups.0.id", acme.id)
        .assert_json_path("tags", json!([]));

    Ok(())
}

#[laravel::test]
async fn the_palette_sends_a_few_monitors_and_says_how_many_match(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    for number in 0..12 {
        create!(Monitor::factory() { name: format!("Old site {number:02}") }).await?;
    }
    create!(Monitor::factory() { name: "Site" }).await?;

    app.get("/command-palette/results?search=site")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json_path("monitors_total", 13)
        // A name that starts with what was typed comes first...
        .assert_json_path("monitors.0.name", "Site")
        .assert_json_path("monitors.7.name", "Old site 06")
        .assert_json_missing_path("monitors.8");

    Ok(())
}

#[laravel::test]
async fn the_palette_shows_a_monitor_under_maintenance_as_such(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Up }).await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&monitor).await?;

    app.get("/command-palette/results?search=web")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_json_path("monitors.0.status", "maintenance");

    Ok(())
}

#[laravel::test]
async fn only_admins_find_status_pages(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    create!(StatusPage::factory() { name: "Acme status", slug: "acme", published: false }).await?;

    app.get("/command-palette/results?search=acme")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("status_pages.0.name", "Acme status")
        .assert_json_path("status_pages.0.published", false);

    app.get("/command-palette/results?search=acme")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_json_path("status_pages", json!([]));

    Ok(())
}

#[laravel::test]
async fn guests_cannot_read_the_palette(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/command-palette/results").await.assert_redirect_to("/login");

    Ok(())
}
