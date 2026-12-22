use app::models::{ApiKey, CheckResult, Incident, Monitor, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;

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

/// Follows `next_page_url` from `first` and returns every item's `field`, in order.
async fn collect(app: &Application, token: &str, first: &str, field: &str) -> Vec<Value> {
    let mut url = Some(first.to_string());
    let mut items = Vec::new();

    while let Some(next) = url {
        let page = app.get(&next).token(token).await.assert_ok().json();
        items.extend(page["data"].as_array().unwrap().iter().map(|item| item[field].clone()));
        url = page["next_page_url"]
            .as_str()
            .map(|url| url[url.find("/api/").unwrap()..].to_string());
    }

    items
}

#[laravel::test]
async fn results_are_paginated_newest_first(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;
    let token = token_for(&user).await?;
    let monitor = Monitor::factory().create().await?;
    let other = Monitor::factory().create().await?;
    create!(CheckResult::factory() { monitor: &other }).await?;

    for minutes_ago in 0..5 {
        create!(CheckResult::factory() {
            monitor: &monitor,
            response_time_ms: 100 + minutes_ago,
            checked_at: laravel::now().minus(i64::from(minutes_ago).minutes()),
        })
        .await?;
    }

    let url = format!("/api/v1/monitors/{}/results", monitor.id);

    app.get(&url)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 5)
        .assert_json_path("per_page", 50)
        .assert_json_path("next_page_url", json!(null))
        .assert_json_path("data.0.response_time_ms", 100);

    let times = collect(&app, &token, &format!("{url}?per_page=2"), "response_time_ms").await;
    assert_eq!(times, [100, 101, 102, 103, 104].map(Value::from));

    app.get(format!("{url}?limit=3"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(3)
        .assert_json_path("0.response_time_ms", 100);

    app.get("/api/v1/monitors/01a23667-f4a3-79b4-9c4d-36eaba60ccf6/results")
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn incidents_are_listed_newest_first_and_filtered(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;
    let token = token_for(&user).await?;
    let api = Monitor::factory().create().await?;
    let web = Monitor::factory().create().await?;
    let now = laravel::now();

    let old = create!(Incident {
        monitor: &api,
        cause: "Connection refused",
        started_at: now.minus(3.days()),
        resolved_at: now.minus(3.days()).plus(5.minutes()),
    })
    .await?;
    let recent = create!(Incident {
        monitor: &web,
        cause: "Unexpected status 503",
        started_at: now.minus(2.hours()),
        resolved_at: now.minus(1.hour()),
    })
    .await?;
    let open = create!(Incident {
        monitor: &api,
        cause: "Timed out",
        started_at: now.minus(10.minutes()),
    })
    .await?;

    app.get("/api/v1/incidents")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 3)
        .assert_json_path("data.0.id", open.id.to_string())
        .assert_json_path("data.0.resolved_at", json!(null))
        .assert_json_path("data.0.cause", "Timed out")
        .assert_json_path("data.1.id", recent.id.to_string())
        .assert_json_path("data.2.id", old.id.to_string());

    app.get(format!("/api/v1/monitors/{}/incidents", api.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2)
        .assert_json_path("data.0.monitor_id", api.id.to_string());

    app.get("/api/v1/incidents?open=true")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.id", open.id.to_string());

    let since = now.minus(1.day()).timestamp().to_string();
    app.get(format!("/api/v1/incidents?since={since}"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 2);

    app.get(format!("/api/v1/monitors/{}/incidents?open=true&since={since}", web.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 0);

    let ids = collect(&app, &token, "/api/v1/incidents?per_page=1", "id").await;
    assert_eq!(
        ids,
        [&open, &recent, &old].map(|incident| Value::from(incident.id.to_string()))
    );

    let filtered = collect(
        &app,
        &token,
        "/api/v1/incidents?per_page=1&open=false&since=2000-01-01T00:00:00Z",
        "id",
    )
    .await;
    assert_eq!(filtered.len(), 3);

    Ok(())
}

#[laravel::test]
async fn incident_filters_reject_an_unreadable_since(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let token = token_for(&user).await?;
    let monitor = Monitor::factory().create().await?;

    for url in [
        "/api/v1/incidents?since=yesterday".to_string(),
        format!("/api/v1/monitors/{}/incidents?since=2026-13-01", monitor.id),
    ] {
        app.get(url)
            .token(&token)
            .await
            .assert_unprocessable()
            .assert_invalid(&["since"]);
    }

    app.get("/api/v1/monitors/01a23667-f4a3-79b4-9c4d-36eaba60ccf6/incidents")
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn uptime_sums_up_a_range_like_the_dashboard(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;
    let token = token_for(&user).await?;
    let monitor = Monitor::factory().create().await?;

    create!(CheckResult::factory() { monitor: &monitor, response_time_ms: 100 }).await?;
    create!(CheckResult::factory() { monitor: &monitor, response_time_ms: 300 }).await?;
    create!(CheckResult::factory() { monitor: &monitor, up: false, response_time_ms: None::<i32> }).await?;
    create!(CheckResult::factory() {
        monitor: &monitor,
        up: false,
        checked_at: laravel::now().minus(3.days()),
    })
    .await?;

    let url = format!("/api/v1/monitors/{}/uptime", monitor.id);

    app.get(&url)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("monitor_id", monitor.id.to_string())
        .assert_json_path("range", "24h")
        .assert_json_path("bucket_seconds", 900)
        .assert_json_count_at("buckets", 96)
        .assert_json_path("checks", 3)
        .assert_json_path("failures", 1)
        .assert_json_path("uptime", 1.0)
        .assert_json_path("avg_response_ms", 200);

    app.get(format!("{url}?range=7d"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("range", "7d")
        .assert_json_path("bucket_seconds", 7200)
        .assert_json_count_at("buckets", 84)
        .assert_json_path("checks", 4)
        .assert_json_path("failures", 2);

    app.get(format!("{url}?range=1y"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("range", "24h");

    app.get("/api/v1/monitors/01a23667-f4a3-79b4-9c4d-36eaba60ccf6/uptime")
        .token(&token)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn an_incident_that_is_not_about_one_monitor_is_listed_without_one(app: Application) -> laravel::Result<()> {
    let user = User::factory().viewer().create().await?;
    let token = token_for(&user).await?;
    let monitor = Monitor::factory().create().await?;
    create!(Incident {
        started_at: laravel::now()
    })
    .await?;

    app.get("/api/v1/incidents")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 1)
        .assert_json_path("data.0.monitor_id", json!(null));

    app.get(format!("/api/v1/monitors/{}/incidents", monitor.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count_at("data", 0);

    Ok(())
}
