use app::models::{HttpAuth, HttpHeader, HttpProbe, Monitor, MonitorGroup, NotificationChannel, Probe, Tag, User};
use laravel::model::create;
use laravel::testing::prelude::*;

fn file() -> serde_json::Value {
    json!({
        "format": "uppybase.monitors",
        "version": 1,
        "monitors": [
            {
                "name": "Website",
                "probe": {
                    "type": "http",
                    "url": "https://example.org",
                    "headers": [{ "name": "X-Token", "value": null }],
                    "auth": { "type": "bearer", "token": null },
                },
                "interval_seconds": 120,
                "retries": 2,
                "paused": true,
                "tags": [{ "name": "production", "color": "cyan" }],
                "group": "Storefront",
                "environment": "Production",
                "alert_all_channels": false,
                "notification_channels": ["Ops", "Gone"],
            },
            { "name": "Database", "probe": { "type": "tcp", "host": "db.internal", "port": 5432 } },
            { "name": "Too eager", "probe": { "type": "ping", "host": "example.org" }, "interval_seconds": 5 },
            { "name": "Mystery", "probe": { "type": "carrier_pigeon" } },
        ],
    })
}

#[laravel::test]
async fn the_export_holds_every_monitor_by_name_and_without_secrets(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let group = create!(MonitorGroup::factory() { name: "Storefront" }).await?;
    let channel = create!(NotificationChannel::factory() { name: "Ops" }).await?;
    let tag = create!(Tag::factory() { name: "production" }).await?;
    let probe = Probe::Http(HttpProbe {
        url: "https://example.org".into(),
        headers: vec![HttpHeader {
            name: "X-Token".into(),
            value: Some("s3cret".into()),
        }],
        auth: Some(HttpAuth::Bearer {
            token: Some("t0ken".into()),
        }),
        ..HttpProbe::default()
    });
    let monitor = create!(Monitor::factory().probing(probe) {
        name: "Website",
        group_id: Some(group.id),
        alert_all_channels: false,
    })
    .await?;
    monitor.tags().attach(&tag).await?;
    monitor.notification_channels().attach(&channel).await?;

    let response = app.get("/settings/export").acting_as(&admin).await;
    response
        .assert_ok()
        .assert_header_contains("content-disposition", "attachment; filename=\"uppybase-monitors-")
        .assert_json_path("format", "uppybase.monitors")
        .assert_json_path("version", 1)
        .assert_json_path("monitors.0.name", "Website")
        .assert_json_path("monitors.0.probe.url", "https://example.org")
        .assert_json_path("monitors.0.probe.headers.0.name", "X-Token")
        .assert_json_path("monitors.0.probe.auth.type", "bearer")
        .assert_json_path("monitors.0.group", "Storefront")
        .assert_json_path("monitors.0.tags.0.name", "production")
        .assert_json_path("monitors.0.alert_all_channels", false)
        .assert_json_path("monitors.0.notification_channels.0", "Ops");

    let body = response.text();
    assert!(!body.contains("s3cret") && !body.contains("t0ken"));
    assert!(!body.contains(&monitor.id.to_string()));

    Ok(())
}

#[laravel::test]
async fn a_preview_says_what_an_import_would_do_without_doing_it(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    create!(NotificationChannel::factory() { name: "Ops" }).await?;
    create!(Monitor::factory().probing(Probe::Tcp { host: "db.internal".into(), port: 5432 }) { name: "database" })
        .await?;

    app.post("/settings/import/preview")
        .acting_as(&admin)
        .from("/settings/import")
        .json(file())
        .follow_redirects()
        .await
        .assert_inertia()
        .component("settings/Import")
        .flash("importPreview.0.name", "Website")
        .flash("importPreview.0.verdict", "new")
        .flash("importPreview.0.kind", "http")
        .flash("importPreview.0.secrets_left_out", true)
        .flash("importPreview.0.unknown_channels.0", "Gone")
        .flash("importPreview.1.verdict", "exists")
        .flash("importPreview.2.verdict", "invalid")
        .flash(
            "importPreview.2.problem",
            "The interval must be between 20 and 86400 seconds.",
        )
        .flash("importPreview.3.name", "Mystery")
        .flash("importPreview.3.verdict", "invalid");

    app.assert_database_count("monitors", 1).await;

    Ok(())
}

#[laravel::test]
async fn an_import_creates_the_new_monitors_and_skips_the_rest(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let channel = create!(NotificationChannel::factory() { name: "Ops" }).await?;

    for _ in 0..2 {
        app.post("/settings/import")
            .acting_as(&admin)
            .from("/settings/import")
            .json(file())
            .await
            .assert_redirect_to("/settings/import");
    }

    // The second run found both monitors already there.
    app.assert_database_count("monitors", 2).await;

    let mut website = Monitor::first_where(Monitor::name.eq("Website"))
        .await?
        .expect("the monitor is imported");
    website
        .load((
            Monitor::tags,
            Monitor::group,
            Monitor::environment,
            Monitor::notification_channels,
        ))
        .await?;

    assert_eq!(website.interval_seconds, 120);
    assert_eq!(website.retries, 2);
    assert!(website.paused);
    assert!(!website.alert_all_channels);
    assert_eq!(
        website.group.as_ref().map(|group| group.name.as_str()),
        Some("Storefront")
    );
    assert_eq!(
        website
            .environment
            .as_ref()
            .map(|environment| environment.name.as_str()),
        Some("Production")
    );
    assert_eq!(
        website.tags.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>(),
        ["production"]
    );
    assert_eq!(
        website
            .notification_channels
            .iter()
            .map(|channel| channel.id)
            .collect::<Vec<_>>(),
        [channel.id]
    );

    // The file named a header and a token without their values, so neither came along.
    let Probe::Http(http) = &*website.probe else {
        panic!("the monitor is an HTTP monitor");
    };
    assert!(http.headers.is_empty());
    assert_eq!(http.auth, None);

    let database = Monitor::first_where(Monitor::name.eq("Database"))
        .await?
        .expect("the monitor is imported");
    assert_eq!(database.interval_seconds, 60);
    assert!(database.alert_all_channels);

    Ok(())
}

#[laravel::test]
async fn an_installation_can_import_its_own_export(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    Monitor::factory().create().await?;
    Monitor::factory().push().create().await?;

    let export = app.get("/settings/export").acting_as(&admin).await.json();

    app.post("/settings/import/preview")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&export)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("importPreview.0.verdict", "exists")
        .flash("importPreview.1.verdict", "exists");

    Ok(())
}

#[laravel::test]
async fn only_admins_move_monitors_in_and_out(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;

    app.get("/settings/export").acting_as(&viewer).await.assert_forbidden();
    app.get("/settings/import").acting_as(&viewer).await.assert_forbidden();
    app.post("/settings/import")
        .acting_as(&viewer)
        .json(file())
        .await
        .assert_forbidden();
    app.post("/settings/import/preview")
        .acting_as(&viewer)
        .json(file())
        .await
        .assert_forbidden();
    app.post("/settings/import")
        .acting_as(&admin)
        .json(json!({ "monitors": [] }))
        .await
        .assert_invalid(&["monitors"]);

    app.assert_database_count("monitors", 0).await;

    Ok(())
}
