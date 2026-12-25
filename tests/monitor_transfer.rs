use app::actions::monitor_transfer;
use app::models::{
    HttpAuth, HttpHeader, HttpMethod, HttpProbe, Monitor, MonitorGroup, NotificationChannel, Probe, PushProbe, Tag,
    User,
};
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

#[laravel::test]
async fn an_uptime_kuma_backup_is_imported_with_groups_and_secrets(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let file = json!({
        "source": "uptime_kuma",
        "monitors": [
            { "id": 1, "name": "Storefront", "type": "group", "active": true },
            {
                "id": 2,
                "parent": 1,
                "name": "Shop",
                "type": "keyword",
                "url": "https://shop.example.com",
                "method": "post",
                "headers": "{\"X-Token\": \"s3cret\"}",
                "body": "{}",
                "basic_auth_user": "ada",
                "basic_auth_pass": "pass",
                "keyword": "Welcome",
                "invertKeyword": false,
                "accepted_statuscodes": ["200-299", "401"],
                "ignoreTls": true,
                "maxredirects": 3,
                "interval": 90,
                "timeout": 48,
                "maxretries": 2,
                "resendInterval": 5,
                "retryInterval": 30,
                "upsideDown": false,
                "active": false,
                "tags": [{ "name": "production", "color": "#059669" }],
            },
            { "id": 3, "name": "Database", "type": "port", "hostname": "db.internal", "port": 5432, "interval": 10 },
            { "id": 4, "name": "Resolver", "type": "dns", "hostname": "example.com", "dns_resolve_type": "MX" },
            { "id": 5, "name": "Cron", "type": "push", "interval": 604800, "timeout": 48, "maxretries": 3, "retryInterval": 600, "pushToken": "kU9aB3xY7qWmN2rT5vZc8dEf1gHj4kLp" },
            { "id": 6, "name": "Broker", "type": "mqtt", "hostname": "mqtt.internal" },
            { "id": 7, "name": "Records", "type": "dns", "hostname": "example.com", "dns_resolve_type": "SRV" },
        ],
    });

    app.post("/settings/import/preview")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("importPreview.0.name", "Shop")
        .flash("importPreview.0.verdict", "new")
        .flash("importPreview.0.secrets_left_out", false)
        .flash("importPreview.1.verdict", "new")
        .flash("importPreview.1.kind", "tcp")
        .flash("importPreview.2.kind", "dns")
        .flash("importPreview.3.kind", "push")
        .flash("importPreview.3.keeps_push_token", true)
        .flash("importPreview.4.name", "Broker")
        .flash("importPreview.4.verdict", "invalid")
        .flash(
            "importPreview.4.problem",
            "Uptime Kuma's \"mqtt\" monitors are not supported.",
        )
        .flash("importPreview.5.problem", "SRV records cannot be checked.");

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .await
        .assert_redirect_to("/settings/import");

    app.assert_database_count("monitors", 4).await;

    let mut shop = Monitor::first_where(Monitor::name.eq("Shop"))
        .await?
        .expect("the monitor is imported");
    shop.load((Monitor::tags, Monitor::group)).await?;

    assert_eq!(shop.interval_seconds, 90);
    assert_eq!(shop.timeout_seconds, 48);
    assert_eq!(shop.retries, 2);
    assert_eq!(shop.retry_interval_seconds, Some(30));
    // Every five failed checks, 90 seconds apart.
    assert_eq!(shop.reminder_minutes, Some(8));
    assert!(shop.paused);
    assert_eq!(shop.group.as_ref().map(|group| group.name.as_str()), Some("Storefront"));
    assert_eq!(
        shop.tags.iter().map(|tag| tag.name.as_str()).collect::<Vec<_>>(),
        ["production"]
    );

    let Probe::Http(http) = &*shop.probe else {
        panic!("the monitor is an HTTP monitor");
    };
    assert_eq!(http.url, "https://shop.example.com");
    assert_eq!(http.method, HttpMethod::Post);
    assert_eq!(http.headers[0].value.as_deref(), Some("s3cret"));
    assert_eq!(
        http.auth,
        Some(HttpAuth::Basic {
            username: "ada".into(),
            password: Some("pass".into()),
        })
    );
    assert_eq!(http.keyword.as_deref(), Some("Welcome"));
    assert!(http.ignore_tls_errors);
    assert_eq!(http.max_redirects, Some(3));
    assert!(http.accepts(401) && !http.accepts(500));

    // An interval shorter than this application checks is raised to its shortest.
    let database = Monitor::first_where(Monitor::name.eq("Database"))
        .await?
        .expect("the monitor is imported");
    assert_eq!(database.interval_seconds, 20);
    assert_eq!(
        *database.probe,
        Probe::Tcp {
            host: "db.internal".into(),
            port: 5432
        }
    );

    let cron = Monitor::first_where(Monitor::name.eq("Cron"))
        .await?
        .expect("the monitor is imported");
    // Its retries are how long it waits for a late heartbeat, not how many it lets pass.
    assert_eq!(
        *cron.probe,
        Probe::Push(PushProbe {
            grace_seconds: Some(1800),
            ..PushProbe::default()
        })
    );
    assert_eq!((cron.interval_seconds, cron.retries), (604_800, 0));

    // The scripts that called Uptime Kuma only need another host.
    app.get("/api/push/kU9aB3xY7qWmN2rT5vZc8dEf1gHj4kLp?status=up&msg=OK&ping=")
        .await
        .assert_ok();
    // The token is a secret, so an export leaves it out.
    let export = serde_json::to_string(&monitor_transfer::export().await?)?;
    assert!(!export.contains("kU9aB3xY7qWmN2rT5vZc8dEf1gHj4kLp"));

    Ok(())
}

#[laravel::test]
async fn a_push_token_that_is_taken_or_unsafe_makes_way_for_a_new_one(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let taken = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    create!(Monitor::factory().push() { name: "Here already", push_token: taken }).await?;
    let twice = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let push = |name: &str, token: &str| json!({ "name": name, "type": "push", "interval": 60, "pushToken": token });

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&json!({
            "source": "uptime_kuma",
            "monitors": [
                push("Taken", taken),
                push("First", twice),
                push("Second", twice),
                push("Short", "abc"),
                push("Odd", "../../etc/passwd"),
                push("Here already", "cccccccccccccccccccccccccccccccc"),
            ],
        }))
        .await
        .assert_redirect_to("/settings/import");

    app.assert_database_count("monitors", 6).await;

    for (name, wanted, is_kept) in [
        ("Here already", taken, true),
        ("Taken", taken, false),
        ("First", twice, true),
        ("Second", twice, false),
        ("Short", "abc", false),
        ("Odd", "../../etc/passwd", false),
    ] {
        let monitor = Monitor::first_where(Monitor::name.eq(name))
            .await?
            .expect("the monitor is there");
        let token = monitor.push_token.expect("a push monitor has a token");
        assert_eq!(token == wanted, is_kept, "{name}");
    }

    Ok(())
}

#[laravel::test]
async fn uptimerobot_monitors_are_imported_from_its_api_and_its_sheet(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let file = json!({
        "source": "uptimerobot",
        "monitors": [
            // As `getMonitors` returns them.
            { "id": 1, "friendly_name": "Website", "url": "https://example.org", "type": 1, "interval": 300, "status": 2 },
            {
                "id": 2,
                "friendly_name": "Login",
                "url": "https://example.org/login",
                "type": 2,
                "keyword_type": 1,
                "keyword_value": "Error",
                "http_username": "ada",
                "http_password": "pass",
                "interval": 60,
                "status": 0,
            },
            { "id": 3, "friendly_name": "Mail", "url": "mail.example.org", "type": 4, "sub_type": 4, "port": "", "interval": 300 },
            // As rows of the bulk upload sheet.
            { "type": "Ping", "url/ip": "https://gateway.example.org/", "friendly name": "Gateway", "interval": "120", "tags": "edge; core" },
            { "type": "Keyword", "url/ip": "status.example.org", "keyword type": "not exists", "keyword value": "OK" },
            { "type": "UDP", "url/ip": "dns.example.org", "friendly name": "Resolver" },
        ],
    });

    app.post("/settings/import/preview")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("importPreview.0.verdict", "new")
        .flash("importPreview.2.target", "mail.example.org:25")
        .flash("importPreview.3.target", "gateway.example.org")
        .flash("importPreview.4.name", "status.example.org")
        .flash("importPreview.5.name", "Resolver")
        .flash("importPreview.5.verdict", "invalid");

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .await
        .assert_redirect_to("/settings/import");

    app.assert_database_count("monitors", 5).await;

    let login = Monitor::first_where(Monitor::name.eq("Login"))
        .await?
        .expect("the monitor is imported");
    assert!(login.paused);
    assert_eq!(login.interval_seconds, 60);
    let Probe::Http(http) = &*login.probe else {
        panic!("the monitor is an HTTP monitor");
    };
    // UptimeRobot's keyword type 1 alerts when the keyword is found.
    assert_eq!(http.keyword.as_deref(), Some("Error"));
    assert!(http.keyword_absent);
    assert!(matches!(&http.auth, Some(HttpAuth::Basic { username, .. }) if username == "ada"));

    let mut gateway = Monitor::first_where(Monitor::name.eq("Gateway"))
        .await?
        .expect("the monitor is imported");
    gateway.load(Monitor::tags).await?;
    assert_eq!(gateway.interval_seconds, 120);
    assert_eq!(gateway.tags.len(), 2);

    let status = Monitor::first_where(Monitor::name.eq("status.example.org"))
        .await?
        .expect("the monitor is imported");
    let Probe::Http(http) = &*status.probe else {
        panic!("the monitor is an HTTP monitor");
    };
    assert_eq!(http.url, "https://status.example.org");
    assert_eq!(http.keyword.as_deref(), Some("OK"));
    assert!(!http.keyword_absent);

    Ok(())
}

#[laravel::test]
async fn a_tag_in_a_color_this_version_lacks_is_still_imported(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(json!({
            "monitors": [{
                "name": "Website",
                "probe": { "type": "http", "url": "https://example.org" },
                "tags": [{ "name": "production", "color": "chartreuse" }],
            }],
        }))
        .await
        .assert_redirect_to("/settings/import");

    app.assert_database_count("monitors", 1).await;
    app.assert_database_count("tags", 1).await;

    Ok(())
}

#[laravel::test]
async fn services_travel_with_the_monitors_they_name(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let file = json!({
        "monitors": [
            { "name": "web-a", "probe": { "type": "http", "url": "https://a.example.com" } },
            { "name": "web-b", "probe": { "type": "http", "url": "https://b.example.com" } },
        ],
        "services": [
            {
                "name": "Webshop",
                "group": "Acme",
                "roles": [{
                    "kind": "frontend",
                    "requirement": "redundant",
                    "monitors": [{ "name": "web-a", "primary": true }, { "name": "web-b" }],
                }],
            },
            { "name": "Elsewhere", "roles": [{ "kind": "api", "monitors": [{ "name": "not here" }] }] },
            { "name": "Shared", "roles": [{ "kind": "api", "monitors": [{ "name": "web-a" }] }] },
            { "name": "Hollow", "roles": [{ "kind": "api", "monitors": [] }] },
            { "name": "webshop", "roles": [{ "kind": "api", "monitors": [{ "name": "web-b" }] }] },
        ],
    });

    app.post("/settings/import/preview")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("importServicesPreview.0.name", "Webshop")
        .flash("importServicesPreview.0.verdict", "new")
        .flash("importServicesPreview.1.verdict", "invalid")
        .flash(
            "importServicesPreview.1.problem",
            "There is no monitor named \"not here\".",
        )
        .flash(
            "importServicesPreview.2.problem",
            "The monitor \"web-a\" is already part of another service.",
        )
        .flash(
            "importServicesPreview.3.problem",
            "Pick at least one monitor for this role.",
        )
        .flash("importServicesPreview.4.verdict", "exists");
    app.assert_database_count("services", 0).await;

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&file)
        .follow_redirects()
        .await
        .assert_inertia()
        .flash("toast.key", "monitors_and_services_imported")
        .flash("toast.name", "2")
        .flash("toast.services", 1);

    app.assert_database_count("services", 1).await;
    app.assert_database_has("services", json!({ "name": "Webshop" })).await;
    app.assert_database_count("service_role_members", 2).await;

    let export = app.get("/settings/export").acting_as(&admin).await.json();
    assert_eq!(export["services"][0]["name"], "Webshop");
    assert_eq!(export["services"][0]["group"], "Acme");
    assert_eq!(export["services"][0]["roles"][0]["kind"], "frontend");
    assert_eq!(export["services"][0]["roles"][0]["monitors"][0]["primary"], true);

    // Importing the export again changes nothing: the service is there, and so are its monitors.
    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(&export)
        .await
        .assert_redirect();
    app.assert_database_count("services", 1).await;

    Ok(())
}

#[laravel::test]
async fn what_a_service_depends_on_travels_when_that_service_is_there_too(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let service = |name: &str, monitor: &str, depends_on: serde_json::Value| {
        json!({
            "name": name,
            "roles": [{ "kind": "other", "monitors": [{ "name": monitor }] }],
            "depends_on": depends_on,
        })
    };

    app.post("/settings/import")
        .acting_as(&admin)
        .from("/settings/import")
        .json(json!({
            "monitors": [
                { "name": "web", "probe": { "type": "http", "url": "https://shop.example.com" } },
                { "name": "db", "probe": { "type": "tcp", "host": "db.example.com", "port": 5432 } },
            ],
            "services": [
                service("Webshop", "web", json!([
                    { "name": "Database", "impact": "supporting" },
                    { "name": "Not here" },
                ])),
                service("Database", "db", json!([])),
            ],
        }))
        .await
        .assert_redirect();

    app.assert_database_count("services", 2).await;
    app.assert_database_count("service_dependencies", 1).await;
    app.assert_database_has("service_dependencies", json!({ "impact": "supporting" }))
        .await;

    let export = app.get("/settings/export").acting_as(&admin).await.json();
    assert_eq!(export["services"][0]["name"], "Database");
    assert_eq!(export["services"][0]["depends_on"], json!([]));
    assert_eq!(
        export["services"][1]["depends_on"],
        json!([{ "name": "Database", "impact": "supporting" }])
    );

    Ok(())
}
