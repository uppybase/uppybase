use app::models::{Monitor, MonitorEnvironment, MonitorGroup, Tag, TagColor, User};
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;

fn ping_form(environment: serde_json::Value) -> serde_json::Value {
    json!({
        "name": "Router",
        "kind": "ping",
        "host": "10.0.0.1",
        "interval_seconds": 60,
        "timeout_seconds": 10,
        "environment": environment,
    })
}

async fn environment_name(monitor_id: Uuid) -> laravel::Result<Option<String>> {
    let monitor = Monitor::query()
        .with(Monitor::environment)
        .find_or_fail(monitor_id)
        .await?;

    Ok(monitor.environment.as_ref().map(|environment| environment.name.clone()))
}

#[laravel::test]
async fn a_monitor_can_be_given_a_new_existing_or_no_environment(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&admin)
        .json(ping_form(json!("Production")))
        .await
        .assert_redirect_to("/monitors");
    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(environment_name(monitor.id).await?.as_deref(), Some("Production"));

    let url = format!("/monitors/{}", monitor.id);
    app.put(&url)
        .acting_as(&admin)
        .json(ping_form(json!(" production ")))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(environment_name(monitor.id).await?.as_deref(), Some("Production"));
    app.assert_database_count("monitor_environments", 1).await;

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form(json!("QA")))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(environment_name(monitor.id).await?.as_deref(), Some("QA"));

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form(json!(null)))
        .await
        .assert_redirect_to("/monitors");
    assert_eq!(environment_name(monitor.id).await?, None);
    app.assert_database_count("monitor_environments", 2).await;

    app.put(&url)
        .acting_as(&admin)
        .json(ping_form(json!("x".repeat(33))))
        .await
        .assert_invalid(&["environment"]);

    Ok(())
}

#[laravel::test]
async fn the_monitor_pages_show_the_environment(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    let monitor = create!(Monitor::factory() { environment_id: Some(staging.id) }).await?;

    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitors.0.environment.name", "Staging")
        .has_count("environments", 1)
        .equals("environment", json!(null));

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.environment.name", "Staging");

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitor.environment", "Staging")
        .has_count("environmentOptions", 1)
        .equals("environmentOptions.0.name", "Staging");

    Ok(())
}

#[laravel::test]
async fn the_overview_filters_by_environment(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    create!(MonitorEnvironment::factory() { name: "Unused" }).await?;
    create!(Monitor::factory() { name: "API", environment_id: Some(production.id) }).await?;
    create!(Monitor::factory() { name: "API staging", environment_id: Some(staging.id) }).await?;
    create!(Monitor::factory() { name: "Backup" }).await?;

    app.get("/monitors?environment=Staging")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("environment", "Staging")
        .has_count("environments", 2)
        .has_count("monitors", 1)
        .equals("monitors.0.name", "API staging");

    app.get("/monitors?environment=Unused")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("environment", json!(null))
        .has_count("monitors", 3);

    Ok(())
}

#[laravel::test]
async fn the_overview_combines_group_environment_and_tag_filters(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let globex = create!(MonitorGroup::factory() { name: "Globex" }).await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    let edge = create!(Tag::factory() { name: "edge" }).await?;

    let wanted = create!(Monitor::factory() {
        name: "Acme edge",
        group_id: Some(acme.id),
        environment_id: Some(production.id),
    })
    .await?;
    wanted.tags().attach(&edge).await?;
    create!(Monitor::factory() {
        name: "Acme core",
        group_id: Some(acme.id),
        environment_id: Some(production.id),
    })
    .await?;
    let staged = create!(Monitor::factory() {
        name: "Acme staging edge",
        group_id: Some(acme.id),
        environment_id: Some(staging.id),
    })
    .await?;
    staged.tags().attach(&edge).await?;
    let other = create!(Monitor::factory() {
        name: "Globex edge",
        group_id: Some(globex.id),
        environment_id: Some(production.id),
    })
    .await?;
    other.tags().attach(&edge).await?;

    app.get("/monitors?group=Acme&environment=Production")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("monitors", 2);

    app.get("/monitors?group=Acme&environment=Production&tag=edge")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("group", "Acme")
        .equals("environment", "Production")
        .equals("tag", "edge")
        .has_count("monitors", 1)
        .equals("monitors.0.name", "Acme edge")
        .has_count("sections", 1)
        .equals("sections.0.monitor_ids", json!([wanted.id]));

    app.get("/monitors?environment=Production&tag=edge")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("monitors", 2)
        .has_count("sections", 2);

    Ok(())
}

#[laravel::test]
async fn the_environments_page_lists_every_environment_with_its_monitor_count(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    create!(MonitorEnvironment::factory() { name: "Lab" }).await?;
    create!(Monitor::factory() { environment_id: Some(production.id) }).await?;

    app.get("/settings/environments")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("settings/Environments")
        .has_count("environments", 2)
        .equals("environments.0.name", "Lab")
        .equals("environments.0.monitors_count", 0)
        .equals("environments.1.name", "Production")
        .equals("environments.1.monitors_count", 1);

    Ok(())
}

#[laravel::test]
async fn an_environment_can_be_renamed_but_not_to_a_taken_name(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let staging = create!(MonitorEnvironment::factory() { name: "staging" }).await?;
    let url = format!("/settings/environments/{}", staging.id);

    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "name": " Staging ", "color": "orange" }))
        .await
        .assert_redirect_to("/settings/environments");
    let renamed = MonitorEnvironment::find_or_fail(staging.id).await?;
    assert_eq!(renamed.name, "Staging");
    assert_eq!(renamed.color, TagColor::Orange);

    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "name": "PRODUCTION", "color": "orange" }))
        .await
        .assert_invalid(&["name"]);
    app.put(&url)
        .acting_as(&admin)
        .json(json!({ "name": "x".repeat(33), "color": "orange" }))
        .await
        .assert_invalid(&["name"]);

    assert_eq!(MonitorEnvironment::find_or_fail(staging.id).await?.name, "Staging");

    Ok(())
}

#[laravel::test]
async fn deleting_an_environment_clears_it_from_its_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    let monitor = create!(Monitor::factory() { environment_id: Some(staging.id) }).await?;

    app.delete(format!("/settings/environments/{}", staging.id))
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/environments");

    app.assert_model_missing(&staging).await;
    app.assert_model_exists(&monitor).await;
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.environment_id, None);

    Ok(())
}

#[laravel::test]
async fn viewers_cannot_manage_environments(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    let url = format!("/settings/environments/{}", staging.id);

    app.get("/settings/environments")
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.put(&url)
        .acting_as(&viewer)
        .json(json!({ "name": "Renamed" }))
        .await
        .assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();

    assert_eq!(MonitorEnvironment::find_or_fail(staging.id).await?.name, "Staging");

    Ok(())
}

#[laravel::test]
async fn a_new_environment_gets_the_color_of_its_usual_name(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    for name in ["production", "Edge"] {
        app.post("/monitors")
            .acting_as(&admin)
            .json(ping_form(json!(name)))
            .await
            .assert_redirect_to("/monitors");
    }

    let colors: Vec<(String, TagColor)> = MonitorEnvironment::query()
        .order_by(MonitorEnvironment::name.asc())
        .get()
        .await?
        .into_iter()
        .map(|environment| (environment.name, environment.color))
        .collect();
    assert_eq!(
        colors,
        [
            ("Edge".to_string(), TagColor::Slate),
            ("production".to_string(), TagColor::Indigo)
        ]
    );

    app.get("/monitors")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("monitors.0.environment.color", "indigo");

    Ok(())
}
