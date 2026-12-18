use app::models::{
    ApiKey, CheckResult, HttpAuth, Monitor, MonitorGroup, MonitorStatus, NotificationChannel, Probe, Tag, User,
};
use laravel::model::create;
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
async fn requests_without_a_valid_key_are_rejected(app: Application) -> laravel::Result<()> {
    Monitor::factory().create().await?;

    app.get("/api/v1/monitors").await.assert_unauthorized();
    app.get("/api/v1/monitors")
        .token("uppy_not-a-real-key")
        .await
        .assert_unauthorized();

    Ok(())
}

#[laravel::test]
async fn a_key_lists_monitors_and_records_its_use(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    Monitor::factory().push().create().await?;

    app.get("/api/v1/monitors")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(2)
        .assert_json_path("0.name", "API")
        .assert_json_path("0.status", "up")
        .assert_json_path("0.probe.type", "http")
        .assert_json_path("0.probe.url", "https://example.com/health")
        .assert_json_path("0.push_url", json!(null))
        .assert_json_missing_path("0.push_token")
        .assert_json_path_where("1.push_url", |url: String| url.contains("/api/push/"));

    assert!(ApiKey::query().first_or_fail().await?.last_used_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_be_created_read_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;

    let created = app
        .post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Database",
            "probe": { "type": "tcp", "host": "db.internal", "port": 5432 },
            "interval_seconds": 30,
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("name", "Database")
        .assert_json_path("interval_seconds", 30)
        .assert_json_path("timeout_seconds", 10)
        .assert_json_path("status", "pending");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(
        *monitor.probe,
        Probe::Tcp {
            host: "db.internal".into(),
            port: 5432
        }
    );
    let url = format!("/api/v1/monitors/{}", monitor.id);

    app.get(&url)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("id", monitor.id.to_string());

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Primary database", "probe": { "type": "ping", "host": "db.internal" } }))
        .await
        .assert_ok()
        .assert_json_path("name", "Primary database")
        .assert_json_path("probe.type", "ping")
        .assert_json_path("interval_seconds", 60);

    app.post(format!("{url}/pause"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("paused", true);
    app.delete(format!("{url}/pause"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("paused", false);

    app.delete(&url).token(&token).await.assert_no_content();
    app.assert_database_count("monitors", 0).await;
    app.get(&url).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_monitor_retries_twice_unless_told_otherwise(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let probe = json!({ "type": "ping", "host": "db.internal" });

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "Default", "probe": probe }))
        .await
        .assert_created()
        .assert_json_path("retries", 2)
        .assert_json_path("retry_interval_seconds", 15);

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "Strict", "probe": probe, "retries": 0 }))
        .await
        .assert_created()
        .assert_json_path("retries", 0)
        .assert_json_path("retry_interval_seconds", json!(null));

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "Patient", "probe": probe, "retries": 3, "retry_interval_seconds": 30 }))
        .await
        .assert_created()
        .assert_json_path("retries", 3)
        .assert_json_path("retry_interval_seconds", 30);

    Ok(())
}

#[laravel::test]
async fn tags_and_alert_channels_round_trip(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let pager = NotificationChannel::factory().create().await?;

    let created = app
        .post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Database",
            "probe": { "type": "ping", "host": "db.internal" },
            "tags": [{ "name": "production", "color": "pink" }, { "name": "eu" }],
            "alert_all_channels": false,
            "notification_channel_ids": [pager.id],
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("tags.0.name", "eu")
        .assert_json_path("tags.1.name", "production")
        .assert_json_path("tags.1.color", "pink")
        .assert_json_path("alert_all_channels", false)
        .assert_json_path("notification_channel_ids", json!([pager.id]));

    let monitor = Monitor::query().first_or_fail().await?;
    let url = format!("/api/v1/monitors/{}", monitor.id);

    app.get("/api/v1/monitors")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("0.alert_all_channels", false)
        .assert_json_count_at("0.tags", 2);

    app.put(&url)
        .token(&token)
        .json(json!({
            "name": "Database",
            "probe": { "type": "ping", "host": "db.internal" },
            "tags": [{ "name": "eu" }],
            "alert_all_channels": true,
        }))
        .await
        .assert_ok()
        .assert_json_count_at("tags", 1)
        .assert_json_path("tags.0.name", "eu")
        .assert_json_path("alert_all_channels", true)
        .assert_json_path("notification_channel_ids", json!([pager.id]));
    app.assert_database_has("tags", json!({ "name": "production" })).await;

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Cache",
            "probe": { "type": "ping", "host": "cache.internal" },
            "notification_channel_ids": [laravel::str::uuid7()],
        }))
        .await
        .assert_unprocessable();

    Ok(())
}

#[laravel::test]
async fn clients_that_do_not_know_tags_or_channels_change_neither(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let pager = NotificationChannel::factory().create().await?;
    let tag = Tag::factory().create().await?;
    let monitor = create!(Monitor::factory() { alert_all_channels: false }).await?;
    monitor.tags().attach(&tag).await?;
    monitor.notification_channels().attach(&pager).await?;

    app.put(format!("/api/v1/monitors/{}", monitor.id))
        .token(&token)
        .json(json!({ "name": "Renamed", "probe": { "type": "ping", "host": "db.internal" } }))
        .await
        .assert_ok()
        .assert_json_path("name", "Renamed")
        .assert_json_path("tags.0.name", tag.name.clone())
        .assert_json_path("alert_all_channels", false)
        .assert_json_path("notification_channel_ids", json!([pager.id]));

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "New", "probe": { "type": "ping", "host": "new.internal" } }))
        .await
        .assert_created()
        .assert_json_path("tags", json!([]))
        .assert_json_path("alert_all_channels", true)
        .assert_json_path("notification_channel_ids", json!([]));

    Ok(())
}

#[laravel::test]
async fn groups_and_environments_round_trip_by_name(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;

    let created = app
        .post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Database",
            "probe": { "type": "ping", "host": "db.internal" },
            "group": "ACME",
            "environment": "Production",
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("group.id", acme.id.to_string())
        .assert_json_path("group.name", "Acme")
        .assert_json_path("environment.name", "Production");
    app.assert_database_count("monitor_groups", 1).await;

    let id = created.json()["id"].as_str().unwrap().to_string();
    let url = format!("/api/v1/monitors/{id}");
    let probe = json!({ "type": "ping", "host": "db.internal" });

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Database", "probe": probe }))
        .await
        .assert_ok()
        .assert_json_path("group.name", "Acme")
        .assert_json_path("environment.name", "Production");

    app.put(&url)
        .token(&token)
        .json(json!({ "name": "Database", "probe": probe, "group": "Globex", "environment": null }))
        .await
        .assert_ok()
        .assert_json_path("group.name", "Globex")
        .assert_json_path("environment", json!(null));

    app.get("/api/v1/monitors")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("0.group.name", "Globex")
        .assert_json_path("0.environment", json!(null));
    app.assert_model_exists(&acme).await;
    app.assert_database_has("monitor_environments", json!({ "name": "Production" }))
        .await;

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Cache",
            "probe": { "type": "ping", "host": "cache.internal" },
            "group": "x".repeat(65),
        }))
        .await
        .assert_unprocessable();

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "Cache", "probe": { "type": "ping", "host": "cache.internal" } }))
        .await
        .assert_created()
        .assert_json_path("group", json!(null))
        .assert_json_path("environment", json!(null));

    Ok(())
}

#[laravel::test]
async fn unusable_monitors_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let cases = [
        json!({ "name": "", "probe": { "type": "ping", "host": "a" } }),
        json!({ "name": "A" }),
        json!({ "name": "A", "probe": { "type": "carrier-pigeon" } }),
        json!({ "name": "A", "probe": { "type": "tcp", "host": "db.internal" } }),
        json!({ "name": "A", "probe": { "type": "http", "url": "ftp://example.com" } }),
        json!({ "name": "A", "probe": { "type": "ping", "host": "a" }, "interval_seconds": 5 }),
        json!({ "name": "A", "probe": { "type": "ping", "host": "a" }, "timeout_seconds": 60 }),
    ];

    for body in cases {
        app.post("/api/v1/monitors")
            .token(&token)
            .json(body)
            .await
            .assert_unprocessable();
    }

    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test]
async fn results_are_returned_newest_first_and_limited(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let monitor = Monitor::factory().create().await?;

    for minutes_ago in 0..5 {
        create!(CheckResult::factory() {
            monitor: &monitor,
            response_time_ms: 100 + minutes_ago,
            checked_at: laravel::now().minus(i64::from(minutes_ago).minutes()),
        })
        .await?;
    }

    app.get(format!("/api/v1/monitors/{}/results?limit=2", monitor.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(2)
        .assert_json_path("0.response_time_ms", 100)
        .assert_json_path("1.response_time_ms", 101);

    Ok(())
}

#[laravel::test]
async fn probe_secrets_are_never_returned_and_survive_an_update_that_omits_them(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;

    let created = app
        .post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "API",
            "probe": {
                "type": "http",
                "url": "https://example.com/health",
                "method": "POST",
                "headers": [{ "name": "X-Api-Key", "value": "hunter2" }],
                "auth": { "type": "bearer", "token": "t0ken" },
                "accepted_statuses": ["200-299", "401"],
            },
            "retry_interval_seconds": 20,
            "reminder_minutes": 60,
        }))
        .await;

    created
        .assert_created()
        .assert_json_path("probe.method", "POST")
        .assert_json_path("probe.headers", json!([{ "name": "X-Api-Key" }]))
        .assert_json_path("probe.auth", json!({ "type": "bearer" }))
        .assert_json_path("probe.accepted_statuses", json!(["200-299", "401"]))
        .assert_json_path("retry_interval_seconds", 20)
        .assert_json_path("reminder_minutes", 60)
        .assert_dont_see("hunter2")
        .assert_dont_see("t0ken");

    let mut body = created.json();
    body["name"] = json!("Renamed");
    let url = format!("/api/v1/monitors/{}", body["id"].as_str().unwrap());

    app.put(&url).token(&token).json(&body).await.assert_ok();

    let monitor = Monitor::query().first_or_fail().await?;
    let Probe::Http(http) = &*monitor.probe else {
        panic!("not an http probe");
    };
    assert_eq!(monitor.name, "Renamed");
    assert_eq!(http.headers[0].value.as_deref(), Some("hunter2"));
    assert_eq!(
        http.auth,
        Some(HttpAuth::Bearer {
            token: Some("t0ken".into())
        })
    );

    for probe in [
        json!({ "type": "http", "url": "https://example.com", "headers": [{ "name": "X-New" }] }),
        json!({ "type": "http", "url": "https://example.com", "auth": { "type": "basic", "username": "" } }),
        json!({ "type": "http", "url": "https://example.com", "accepted_statuses": ["99"] }),
        json!({ "type": "http", "url": "https://example.com", "max_redirects": 21 }),
        json!({ "type": "domain", "domain": "https://example.com", "min_days_remaining": 30 }),
        json!({ "type": "domain", "domain": "example.com", "min_days_remaining": 900 }),
        json!({
            "type": "http",
            "url": "https://example.com",
            "json": { "path": "queue.depth", "operator": "less_than", "value": "few" },
        }),
    ] {
        app.post("/api/v1/monitors")
            .token(&token)
            .json(json!({ "name": "Broken", "probe": probe }))
            .await
            .assert_unprocessable();
    }

    for (field, body) in [
        ("interval_seconds", json!({ "interval_seconds": 5 })),
        ("timeout_seconds", json!({ "timeout_seconds": 90 })),
        ("retries", json!({ "retries": 11 })),
        ("reminder_minutes", json!({ "reminder_minutes": 0 })),
        (
            "probe",
            json!({ "probe": { "type": "certificate", "host": "example.com", "port": 443, "min_days_remaining": 900 } }),
        ),
    ] {
        let mut input = json!({ "name": "Broken", "probe": { "type": "ping", "host": "example.com" } });
        input.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());

        app.post("/api/v1/monitors")
            .token(&token)
            .json(input)
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }

    // The limit on a body counts characters, however many bytes each takes.
    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Accents",
            "probe": { "type": "http", "url": "https://example.com", "method": "POST", "body": "é".repeat(10_000) },
        }))
        .await
        .assert_created();

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({ "name": "Heartbeat", "probe": { "type": "push" }, "inverted": true }))
        .await
        .assert_unprocessable();

    Ok(())
}

#[laravel::test]
async fn another_username_needs_its_password(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let body = |auth: serde_json::Value| {
        json!({
            "name": "Intranet",
            "probe": { "type": "http", "url": "https://example.com", "auth": auth },
        })
    };
    let created = app
        .post("/api/v1/monitors")
        .token(&token)
        .json(body(
            json!({ "type": "basic", "username": "ada", "password": "hunter2" }),
        ))
        .await;
    created.assert_created();
    let url = format!("/api/v1/monitors/{}", created.json()["id"].as_str().unwrap());
    let stored = async || -> laravel::Result<Option<HttpAuth>> {
        match &*Monitor::query().first_or_fail().await?.probe {
            Probe::Http(http) => Ok(http.auth.clone()),
            _ => panic!("not an http probe"),
        }
    };
    let login = |username: &str, password: &str| {
        Some(HttpAuth::Basic {
            username: username.into(),
            password: Some(password.into()),
        })
    };

    app.put(&url)
        .token(&token)
        .json(body(json!({ "type": "basic", "username": "grace" })))
        .await
        .assert_unprocessable()
        .assert_invalid(&["probe.auth.password"]);
    assert_eq!(stored().await?, login("ada", "hunter2"));

    app.put(&url)
        .token(&token)
        .json(body(json!({ "type": "basic", "username": "ada" })))
        .await
        .assert_ok();
    assert_eq!(stored().await?, login("ada", "hunter2"));

    app.put(&url)
        .token(&token)
        .json(body(
            json!({ "type": "basic", "username": "grace", "password": "cobol" }),
        ))
        .await
        .assert_ok();
    assert_eq!(stored().await?, login("grace", "cobol"));

    Ok(())
}

#[laravel::test]
async fn connection_options_assertions_and_inverted_mode_round_trip(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Old domain",
            "probe": {
                "type": "http",
                "url": "https://old.example.com",
                "ignore_tls_errors": true,
                "max_redirects": 0,
                "keyword": "error",
                "keyword_absent": true,
                "json": { "path": "queue.depth", "operator": "less_than", "value": "100" },
            },
            "inverted": true,
        }))
        .await
        .assert_created()
        .assert_json_path("inverted", true)
        .assert_json_path("probe.ignore_tls_errors", true)
        .assert_json_path("probe.max_redirects", 0)
        .assert_json_path("probe.keyword_absent", true)
        .assert_json_path("probe.json.operator", "less_than")
        .assert_json_path("probe.json.value", "100");

    app.post("/api/v1/monitors")
        .token(&token)
        .json(json!({
            "name": "Defaults",
            "probe": {
                "type": "http",
                "url": "https://example.com",
                "json": { "path": "status", "value": "ok" },
            },
        }))
        .await
        .assert_created()
        .assert_json_path("inverted", false)
        .assert_json_path("probe.ignore_tls_errors", false)
        .assert_json_path("probe.max_redirects", json!(null))
        .assert_json_path("probe.json.operator", "equals");

    Ok(())
}
