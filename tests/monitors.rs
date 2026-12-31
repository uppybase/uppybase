use app::jobs::CheckMonitor;
use app::models::{
    CheckResult, DnsRecordType, HttpAuth, HttpHeader, HttpMethod, HttpProbe, Incident, JsonAssertion, JsonOperator,
    Monitor, MonitorGroup, MonitorStatus, Probe, PushProbe, Service, ServiceRole, ServiceRoleMember, User,
};
use laravel::model::{create, update};
use laravel::queue;
use laravel::testing::prelude::*;

#[laravel::test]
async fn guests_cannot_see_the_overview(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/monitors").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn the_overview_summarizes_the_last_day(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;

    for (up, response_time_ms) in [(true, Some(100)), (true, Some(200)), (true, Some(300)), (false, None)] {
        create!(CheckResult::factory() {
            monitor: &monitor,
            up,
            response_time_ms,
            checked_at: laravel::now().minus(2.hours()),
        })
        .await?;
    }
    create!(CheckResult::factory() {
        monitor: &monitor,
        up: false,
        checked_at: laravel::now().minus(3.days()),
    })
    .await?;

    let day = format!("history.monitors.{}", monitor.id);
    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("monitors/Index")
        .has_count("monitors", 1)
        .equals("monitors.0.name", "API")
        .equals("monitors.0.kind", "http")
        .equals("monitors.0.target", "https://example.com/health")
        .missing("monitors.0.push_token")
        .equals(&format!("statuses.{}.0", monitor.id), "up")
        .missing("history")
        .load_deferred_props()
        .await
        .equals(&format!("{day}.uptime"), 1.0)
        .equals(&format!("{day}.avg_response_ms"), 200)
        .has_count(&format!("{day}.buckets"), 48);

    Ok(())
}

#[laravel::test]
async fn a_monitor_without_results_still_has_empty_buckets(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = Monitor::factory().push().create().await?;

    let day = format!("history.monitors.{}", monitor.id);
    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitors.0.target", json!(null))
        .load_deferred_props()
        .await
        .equals(&format!("{day}.uptime"), json!(null))
        .has_count(&format!("{day}.buckets"), 48)
        .equals(&format!("{day}.buckets.47"), json!([0, 0, null]));

    Ok(())
}

fn http_form() -> serde_json::Value {
    json!({
        "name": "API",
        "kind": "http",
        "interval_seconds": 60,
        "timeout_seconds": 10,
        "retries": 2,
        "url": "https://example.com/health",
        "accepted_statuses": "200",
        "keyword": "",
        "json_path": "status",
        "json_value": "ok",
    })
}

#[laravel::test]
async fn guests_cannot_create_monitors(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.post("/monitors").json(http_form()).await.assert_unauthorized();
    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_new_monitor_starts_with_retries_so_one_failed_check_does_not_alert(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.get("/monitors/create")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("monitors/Create")
        .equals("monitor.interval_seconds", 60)
        .equals("monitor.timeout_seconds", 10)
        .equals("monitor.retries", 2)
        .equals("monitor.retry_interval_seconds", 15);

    Ok(())
}

#[laravel::test]
async fn uptime_is_the_time_outside_incidents(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let now = laravel::now();
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { created_at: now.minus(10.days()) }).await?;
    let url = format!("/monitors/{}", monitor.id);

    // A failed check that recovered within the retries never opened an incident.
    create!(CheckResult::factory() { monitor: &monitor, up: false, checked_at: now.minus(5.hours()) }).await?;
    create!(CheckResult::factory() { monitor: &monitor, checked_at: now.minus(1.hour()) }).await?;

    app.get(&url)
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.failures", 1)
        .equals("monitor.uptime", 1.0);

    // A tenth of a day down. The 24-hour range starts on a bucket edge, so it spans a little under a day.
    create!(Incident {
        monitor: &monitor,
        started_at: now.minus(4.hours()),
        resolved_at: now.minus(4.hours()).plus(144.minutes()),
    })
    .await?;

    app.get(&url)
        .acting_as(&user)
        .await
        .assert_inertia()
        .satisfies("monitor.uptime", |uptime: f64| (0.898..=0.9).contains(&uptime));

    Ok(())
}

#[laravel::test]
async fn an_http_monitor_can_be_created(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let user = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&user)
        .json(http_form())
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(monitor.name, "API");
    assert_eq!(monitor.retries, 2);
    assert_eq!(monitor.status, MonitorStatus::Pending);
    assert_eq!(
        monitor.next_check_at.as_second(),
        laravel::now().timestamp().as_second()
    );
    assert_eq!(
        *monitor.probe,
        Probe::Http(HttpProbe {
            url: "https://example.com/health".into(),
            accepted_statuses: vec!["200".parse().unwrap()],
            json: Some(JsonAssertion {
                path: "status".into(),
                operator: JsonOperator::Equals,
                value: "ok".into()
            }),
            ..HttpProbe::default()
        })
    );

    Ok(())
}

#[laravel::test]
async fn every_probe_kind_can_be_created(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let base = json!({ "interval_seconds": 60, "timeout_seconds": 10 });
    let forms = [
        json!({ "name": "tcp", "kind": "tcp", "host": "db.internal", "port": 5432 }),
        json!({ "name": "ping", "kind": "ping", "host": "10.0.0.1" }),
        json!({ "name": "dns", "kind": "dns", "host": "example.com", "record_type": "MX" }),
        json!({ "name": "certificate", "kind": "certificate", "host": "example.com" }),
        json!({ "name": "push", "kind": "push", "grace_seconds": 60 }),
    ];

    for mut form in forms {
        form.as_object_mut().unwrap().extend(base.as_object().unwrap().clone());
        app.post("/monitors")
            .acting_as(&user)
            .json(form)
            .await
            .assert_redirect();
    }

    let probe = async |name: &str| -> laravel::Result<Monitor> {
        Monitor::query().filter(Monitor::name.eq(name)).first_or_fail().await
    };

    assert_eq!(
        *probe("tcp").await?.probe,
        Probe::Tcp {
            host: "db.internal".into(),
            port: 5432
        }
    );
    assert_eq!(
        *probe("ping").await?.probe,
        Probe::Ping {
            host: "10.0.0.1".into()
        }
    );
    assert_eq!(
        *probe("dns").await?.probe,
        Probe::Dns {
            hostname: "example.com".into(),
            record_type: DnsRecordType::Mx,
            expected: None
        }
    );
    assert_eq!(
        *probe("certificate").await?.probe,
        Probe::Certificate {
            host: "example.com".into(),
            port: 443,
            min_days_remaining: 14
        }
    );

    let push = probe("push").await?;
    assert_eq!(
        *push.probe,
        Probe::Push(PushProbe {
            grace_seconds: Some(60),
            ..PushProbe::default()
        })
    );
    assert!(push.push_token.is_some_and(|token| token.len() == 32));
    assert!(push.next_check_at > laravel::now().timestamp());

    Ok(())
}

#[laravel::test]
async fn invalid_monitors_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let with = |changes: serde_json::Value| {
        let mut form = http_form();
        form.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        form
    };

    let cases = [
        (with(json!({ "url": "" })), "url"),
        (with(json!({ "url": "not a url" })), "url"),
        (with(json!({ "interval_seconds": 5 })), "interval_seconds"),
        (with(json!({ "timeout_seconds": 60 })), "timeout_seconds"),
        (with(json!({ "json_value": "" })), "json_value"),
        (
            with(json!({ "json_operator": "greater_than", "json_value": "ok" })),
            "json_value",
        ),
        (with(json!({ "max_redirects": 21 })), "max_redirects"),
        (
            with(json!({ "kind": "tcp", "host": "db.internal", "port": "" })),
            "port",
        ),
        (with(json!({ "kind": "ping", "host": "" })), "host"),
        (with(json!({ "kind": "dns", "host": "example.com" })), "record_type"),
        (with(json!({ "kind": "carrier-pigeon" })), "kind"),
    ];

    for (form, field) in cases {
        app.post("/monitors")
            .acting_as(&user)
            .json(form)
            .await
            .assert_invalid(&[field]);
    }

    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_form_with_several_mistakes_hears_about_all_of_them_at_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["name"] = json!("");
    form["url"] = json!("");
    form["timeout_seconds"] = json!(60);
    form["auth_type"] = json!("bearer");

    app.post("/monitors")
        .acting_as(&user)
        .json(form)
        .await
        .assert_invalid(&["name", "url", "timeout_seconds", "auth_token"]);

    app.post("/monitors")
        .acting_as(&user)
        .json(json!({ "name": "", "kind": "tcp", "interval_seconds": 60, "timeout_seconds": 10 }))
        .await
        .assert_invalid(&["name", "host", "port"]);

    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_edit_page_prefills_the_form(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory().push() { name: "Backup" }).await?;
    let token = monitor.push_token.clone().unwrap();

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("monitors/Edit")
        .equals("monitor.name", "Backup")
        .equals("monitor.kind", "push")
        .equals("paused", false)
        .satisfies("pushUrl", move |url: String| {
            url.ends_with(&format!("/api/push/{token}"))
        });

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_be_updated(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(json!({
            "name": "Database",
            "kind": "tcp",
            "interval_seconds": 30,
            "timeout_seconds": 5,
            "host": "db.internal",
            "port": 5432,
        }))
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(monitor.name, "Database");
    assert_eq!(monitor.interval_seconds, 30);
    assert_eq!(
        *monitor.probe,
        Probe::Tcp {
            host: "db.internal".into(),
            port: 5432
        }
    );

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_be_paused_resumed_and_deleted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    create!(CheckResult::factory() { monitor: &monitor }).await?;
    let url = format!("/monitors/{}", monitor.id);

    app.post(format!("{url}/pause"))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert!(Monitor::find_or_fail(monitor.id).await?.paused);

    app.delete(format!("{url}/pause"))
        .acting_as(&user)
        .await
        .assert_redirect();
    assert!(!Monitor::find_or_fail(monitor.id).await?.paused);

    app.delete(&url).acting_as(&user).await.assert_redirect_to("/monitors");
    app.assert_database_count("monitors", 0).await;
    app.assert_database_count("check_results", 0).await;

    Ok(())
}

#[laravel::test]
async fn the_detail_page_shows_history_and_recent_results(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { name: "API" }).await?;

    create!(CheckResult::factory() {
        monitor: &monitor,
        response_time_ms: 80,
        checked_at: laravel::now().minus(1.hour()),
    })
    .await?;
    create!(CheckResult::factory() {
        monitor: &monitor,
        up: false,
        response_time_ms: None::<i32>,
        message: "Unexpected status 503",
        checked_at: laravel::now().minus(3.days()),
    })
    .await?;

    let url = format!("/monitors/{}", monitor.id);

    app.get(&url)
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("monitors/Show")
        .equals("range", "24h")
        .equals("monitor.name", "API")
        .equals("monitor.checks", 1)
        .equals("monitor.uptime", 1.0)
        .has_count("monitor.buckets", 96)
        .has_count("results", 2)
        .equals("results.0.response_time_ms", 80)
        .equals("results.1.message", "Unexpected status 503");

    app.get(format!("{url}?range=7d"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("range", "7d")
        .equals("monitor.checks", 2)
        .equals("monitor.failures", 1)
        .equals("monitor.uptime", 1.0)
        .has_count("monitor.buckets", 84);

    app.get(format!("{url}?range=forever"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("range", "24h");

    Ok(())
}

#[laravel::test]
async fn the_detail_page_lists_the_checks_of_a_selected_bucket(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let user = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let url = format!("/monitors/{}", monitor.id);
    // The 24-hour range cuts the day into quarters of an hour.
    let bucket = laravel::now().timestamp().as_second().div_euclid(900) * 900 - 4 * 900;

    for (offset, response_time_ms) in [(60, 80), (120, 90), (1000, 300)] {
        create!(CheckResult::factory() {
            monitor: &monitor,
            response_time_ms,
            checked_at: laravel::time::Timestamp::from_second(bucket + offset)?,
        })
        .await?;
    }

    app.get(&url)
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("selected", json!(null));

    app.get(format!("{url}?at={bucket}"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("selected.starts_at", bucket)
        .equals("selected.ends_at", bucket + 900)
        .has_count("selected.results", 2)
        .equals("selected.results.0.response_time_ms", 90)
        .equals("selected.results.1.response_time_ms", 80);

    // A second moment stretches the selection up to and including its bucket.
    app.get(format!("{url}?at={bucket}&to={}", bucket + 900))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("selected.starts_at", bucket)
        .equals("selected.ends_at", bucket + 1800)
        .has_count("selected.results", 3)
        .equals("selected.results.0.response_time_ms", 300);

    // A moment between two buckets, such as one kept from another range, selects nothing.
    app.get(format!("{url}?at={}", bucket + 7))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("selected", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_detail_page_shows_incidents_and_settings(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { timeout_seconds: 7, retries: 3 }).await?;
    create!(Incident {
        monitor_id: monitor.id,
        cause: "Unexpected status 503",
        started_at: laravel::now().minus(2.hours()),
        resolved_at: laravel::now().minus(1.hour()),
    })
    .await?;
    create!(Incident {
        monitor_id: monitor.id,
        cause: "Timed out",
        started_at: laravel::now().minus(5.minutes()),
    })
    .await?;

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("incidents", 2)
        .equals("incidents.0.cause", "Timed out")
        .equals("incidents.0.resolved_at", json!(null))
        .equals("incidents.1.cause", "Unexpected status 503")
        .equals("settings.timeout_seconds", 7)
        .equals("settings.retries", 3)
        .equals("version", env!("CARGO_PKG_VERSION"));

    Ok(())
}

#[laravel::test]
async fn guests_cannot_see_a_monitor(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().create().await?;

    app.get(format!("/monitors/{}", monitor.id))
        .await
        .assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn request_options_and_alert_timing_are_saved_and_prefilled(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["method"] = json!("POST");
    form["body"] = json!(r#"{"ping":true}"#);
    form["headers"] = json!([{ "name": "X-Tenant", "value": "acme" }]);
    form["auth_type"] = json!("basic");
    form["auth_username"] = json!("uptime");
    form["auth_password"] = json!("secret");
    form["accepted_statuses"] = json!("200-299, 401");
    form["retry_interval_seconds"] = json!(20);
    form["reminder_minutes"] = json!(30);

    app.post("/monitors")
        .acting_as(&user)
        .json(&form)
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(monitor.retry_interval_seconds, Some(20));
    assert_eq!(monitor.reminder_minutes, Some(30));
    assert_eq!(
        *monitor.probe,
        Probe::Http(HttpProbe {
            url: "https://example.com/health".into(),
            method: HttpMethod::Post,
            body: Some(r#"{"ping":true}"#.into()),
            headers: vec![HttpHeader {
                name: "X-Tenant".into(),
                value: Some("acme".into()),
            }],
            auth: Some(HttpAuth::Basic {
                username: "uptime".into(),
                password: Some("secret".into()),
            }),
            accepted_statuses: vec!["200-299".parse().unwrap(), "401".parse().unwrap()],
            json: Some(JsonAssertion {
                path: "status".into(),
                operator: JsonOperator::Equals,
                value: "ok".into()
            }),
            ..HttpProbe::default()
        })
    );

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.method", "POST")
        .equals("monitor.headers.0.name", "X-Tenant")
        .equals("monitor.auth_type", "basic")
        .equals("monitor.auth_password", "secret")
        .equals("monitor.accepted_statuses", "200-299, 401")
        .equals("monitor.reminder_minutes", 30);

    Ok(())
}

#[laravel::test]
async fn unusable_request_options_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for (field, value) in [
        ("accepted_statuses", json!("200-99")),
        ("accepted_statuses", json!("ok")),
        ("auth_type", json!("bearer")),
        ("headers", json!([{ "name": "Bad Name", "value": "x" }])),
        ("retry_interval_seconds", json!(2)),
        ("reminder_minutes", json!(0)),
    ] {
        let mut form = http_form();
        form[field] = value;

        app.post("/monitors")
            .acting_as(&user)
            .json(&form)
            .await
            .assert_unprocessable();
    }

    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test]
async fn connection_options_assertions_and_inverted_mode_are_saved_and_prefilled(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["ignore_tls_errors"] = json!(true);
    form["max_redirects"] = json!(0);
    form["keyword"] = json!("error");
    form["keyword_absent"] = json!(true);
    form["json_path"] = json!("queue.depth");
    form["json_operator"] = json!("less_than");
    form["json_value"] = json!("100");
    form["inverted"] = json!(true);

    app.post("/monitors")
        .acting_as(&user)
        .json(&form)
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert!(monitor.inverted);
    assert_eq!(
        *monitor.probe,
        Probe::Http(HttpProbe {
            url: "https://example.com/health".into(),
            accepted_statuses: vec!["200".parse().unwrap()],
            ignore_tls_errors: true,
            max_redirects: Some(0),
            keyword: Some("error".into()),
            keyword_absent: true,
            json: Some(JsonAssertion {
                path: "queue.depth".into(),
                operator: JsonOperator::LessThan,
                value: "100".into()
            }),
            ..HttpProbe::default()
        })
    );

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.ignore_tls_errors", true)
        .equals("monitor.max_redirects", 0)
        .equals("monitor.keyword_absent", true)
        .equals("monitor.json_operator", "less_than")
        .equals("monitor.json_value", "100")
        .equals("monitor.inverted", true);

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_is_never_inverted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["kind"] = json!("push");
    form["grace_seconds"] = json!(60);
    form["inverted"] = json!(true);

    app.post("/monitors")
        .acting_as(&user)
        .json(&form)
        .await
        .assert_redirect();

    assert!(!Monitor::query().first_or_fail().await?.inverted);

    Ok(())
}

#[laravel::test]
async fn the_detail_page_shows_where_the_time_of_a_check_goes(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;

    for response_time_ms in [100, 200, 300] {
        create!(CheckResult::factory() {
            monitor: &monitor,
            response_time_ms,
            dns_ms: 10,
            connect_ms: 20,
            tls_ms: 30,
        })
        .await?;
    }
    // A failed check says nothing about how fast the monitor answers.
    create!(CheckResult::factory() { monitor: &monitor, up: false, response_time_ms: 9000 }).await?;

    app.get(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("timings.p50_ms", 200)
        .equals("timings.p95_ms", 290)
        .equals("timings.dns_ms", 10)
        .equals("timings.connect_ms", 20)
        .equals("timings.tls_ms", 30)
        .equals("timings.request_ms", 200);

    Ok(())
}

#[laravel::test]
async fn a_slow_threshold_is_saved_prefilled_and_validated(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["degraded_after_ms"] = json!(800);

    app.post("/monitors")
        .acting_as(&user)
        .json(form.clone())
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(monitor.degraded_after_ms, Some(800));

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.degraded_after_ms", 800);

    form["degraded_after_ms"] = json!(0);
    app.post("/monitors")
        .acting_as(&user)
        .json(form)
        .await
        .assert_invalid(&["degraded_after_ms"]);
    app.assert_database_count("monitors", 1).await;

    Ok(())
}

#[laravel::test]
async fn a_slow_monitor_shows_as_degraded_on_the_overview(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() {
        status: MonitorStatus::Up,
        degraded_after_ms: 500,
        degraded: true,
    })
    .await?;

    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals(&format!("statuses.{}.0", monitor.id), "degraded");

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_be_checked_right_away(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let user = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let url = format!("/monitors/{}/checks", monitor.id);

    app.post(&url).acting_as(&viewer).await.assert_forbidden();
    queue.assert_pushed_times::<CheckMonitor>(0);

    app.post(&url).acting_as(&user).await.assert_redirect();
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == monitor.id);

    Ok(())
}

#[laravel::test]
async fn a_monitor_can_be_duplicated_into_the_create_form(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { name: "Website", interval_seconds: 300 }).await?;

    app.get(format!("/monitors/create?from={}", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("monitors/Create")
        .equals("monitor.name", "Website (copy)")
        .equals("monitor.interval_seconds", 300)
        .missing("monitor.id");

    Ok(())
}

#[laravel::test]
async fn a_certificate_warning_is_suggested_saved_prefilled_and_validated(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let mut form = http_form();
    form["certificate_warning_days"] = json!(21);

    app.get("/monitors/create")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.certificate_warning_days", 14);

    app.post("/monitors")
        .acting_as(&user)
        .json(form.clone())
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(monitor.certificate_warning_days, Some(21));

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.certificate_warning_days", 21);

    form["certificate_warning_days"] = json!(400);
    app.post("/monitors")
        .acting_as(&user)
        .json(form)
        .await
        .assert_invalid(&["certificate_warning_days"]);

    Ok(())
}

#[laravel::test]
async fn the_overview_keeps_a_status_it_is_narrowed_to_and_still_lists_every_monitor(
    app: Application,
) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    Monitor::factory().count(2).create().await?;

    app.get("/monitors?status=down")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("status", "down")
        .has_count("monitors", 2);

    app.get("/monitors?status=nonsense")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("status", json!(null));

    Ok(())
}

#[laravel::test]
async fn pausing_or_resuming_a_monitor_that_a_configuration_switched_off_is_a_decision_of_its_own(
    app: Application,
) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let group = MonitorGroup::factory().create().await?;
    let monitor = create!(Monitor::factory() { group_id: group.id }).await?;
    let service = Service::factory().create().await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id,
    })
    .await?;
    let selection = json!({ "selection": { "monitor_ids": [monitor.id] } });
    let paths = [
        (format!("/monitors/{}/pause", monitor.id), json!({})),
        (format!("/groups/{}/pause", group.id), json!({})),
        (format!("/services/{}/pause", service.id), json!({})),
        ("/monitor-selection/pause".to_owned(), selection),
    ];

    for (path, body) in paths {
        for is_pause in [true, false] {
            update!(Monitor::query().filter(Monitor::id.eq(monitor.id)) {
                paused: true,
                pruned_at: laravel::now(),
            })
            .await?;

            let request = match is_pause {
                true => app.post(&path),
                false => app.delete(&path),
            };
            request
                .acting_as(&admin)
                .from("/")
                .json(&body)
                .await
                .assert_redirect_to("/");

            let monitor = Monitor::find_or_fail(monitor.id).await?;
            assert_eq!(
                (monitor.paused, monitor.pruned_at),
                (is_pause, None),
                "{path} {is_pause}"
            );
        }
    }

    Ok(())
}

#[test]
fn a_header_that_is_there_twice_keeps_both_its_values() {
    let probe = |values: [Option<&str>; 2]| {
        Probe::Http(HttpProbe {
            url: "https://example.com".to_owned(),
            headers: values
                .map(|value| HttpHeader {
                    name: "X-Key".to_owned(),
                    value: value.map(str::to_owned),
                })
                .into(),
            ..HttpProbe::default()
        })
    };
    let stored = probe([Some("one"), Some("two")]);

    assert_eq!(probe([None, None]).keeping_secrets_of(&stored), stored);
}
