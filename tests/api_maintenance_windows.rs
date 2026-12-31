use app::models::{ApiKey, Frequency, MaintenanceWindow, Monitor, Recurrence, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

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

fn at(timestamp: &str) -> Timestamp {
    timestamp.parse().unwrap()
}

#[laravel::test]
async fn windows_are_listed_with_their_schedule_and_monitors(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let web = create!(Monitor::factory() { name: "Website" }).await?;
    let once = create!(MaintenanceWindow::factory() {
        title: "Database upgrade",
        starts_at: at("2027-01-05T11:00:00Z"),
        ends_at: at("2027-01-05T13:00:00Z"),
    })
    .await?;
    once.monitors().attach([&web, &api]).await?;
    let nightly = Recurrence {
        frequency: Frequency::Daily,
        start_time: "02:00".parse().unwrap(),
        duration_minutes: 60,
        timezone: "UTC".into(),
        until: None,
    };
    let repeating = create!(MaintenanceWindow::factory().covering_all().repeating(nightly) {
        title: "Nightly backup",
    })
    .await?;

    app.get("/api/v1/maintenance-windows")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(2)
        .assert_json_path("0.title", "Nightly backup")
        .assert_json_path("0.active", false)
        .assert_json_path("0.all_monitors", true)
        .assert_json_path("0.monitor_ids", json!([]))
        .assert_json_path(
            "0.recurrence",
            json!({
                "frequency": "daily",
                "start_time": "02:00",
                "duration_minutes": 60,
                "timezone": "UTC",
                "until": null,
            }),
        )
        .assert_json_path("0.next_occurrence.starts_at", "2027-01-06T02:00:00Z")
        .assert_json_path("1.title", "Database upgrade")
        .assert_json_path("1.active", true)
        .assert_json_path("1.recurrence", json!(null))
        .assert_json_path("1.monitor_ids", json!([api.id, web.id]))
        .assert_json_path("1.next_occurrence.ends_at", "2027-01-05T13:00:00Z");

    app.travel_to(at("2027-01-09T02:30:00Z"));

    app.get(format!("/api/v1/maintenance-windows/{}", repeating.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("active", true)
        .assert_json_path("next_occurrence.starts_at", "2027-01-09T02:00:00Z");

    app.get(format!("/api/v1/maintenance-windows/{}", once.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("active", false)
        .assert_json_path("next_occurrence", json!(null));

    Ok(())
}

#[laravel::test]
async fn a_window_can_be_created_updated_and_deleted(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-06T12:00:00Z"));
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(json!({
            "title": "Patch night",
            "recurrence": {
                "frequency": "weekly",
                "weekdays": ["tuesday", "thursday"],
                "start_time": "02:00",
                "duration_minutes": 60,
                "timezone": "America/New_York",
            },
            "monitor_ids": [api.id],
        }))
        .await
        .assert_created()
        .assert_json_path("recurrence.frequency", "weekly")
        .assert_json_path("recurrence.weekdays", json!(["tuesday", "thursday"]))
        .assert_json_path("recurrence.timezone", "America/New_York")
        .assert_json_path("starts_at", "2027-01-07T07:00:00Z")
        .assert_json_path("ends_at", "2027-01-07T08:00:00Z")
        .assert_json_path("all_monitors", false)
        .assert_json_path("monitor_ids", json!([api.id]));

    let window = MaintenanceWindow::query().first_or_fail().await?;
    let url = format!("/api/v1/maintenance-windows/{}", window.id);

    app.put(&url)
        .token(&token)
        .json(json!({
            "title": "Database upgrade",
            "description": "Read-only for a few minutes.",
            "starts_at": "2027-02-01T10:00:00Z",
            "ends_at": "2027-02-01T11:00:00Z",
            "all_monitors": true,
        }))
        .await
        .assert_ok()
        .assert_json_path("title", "Database upgrade")
        .assert_json_path("recurrence", json!(null))
        .assert_json_path("starts_at", "2027-02-01T10:00:00Z")
        .assert_json_path("next_occurrence.starts_at", "2027-02-01T10:00:00Z")
        .assert_json_path("all_monitors", true)
        .assert_json_path("monitor_ids", json!([]));

    let window = MaintenanceWindow::find_or_fail(window.id).await?;
    assert!(window.recurrence.is_none());
    assert!(window.monitors().get().await?.is_empty());

    app.delete(&url).token(&token).await.assert_no_content();
    app.assert_database_count("maintenance_windows", 0).await;
    app.assert_database_count("monitors", 1).await;

    app.get(&url).token(&token).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn invalid_windows_are_rejected(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(json!({ "title": "" }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["title", "starts_at", "ends_at"]);

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(json!({
            "title": "Backwards",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T09:00:00Z",
            "monitor_ids": [],
        }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["ends_at"]);

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(json!({
            "title": "Nothing covered",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T11:00:00Z",
        }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["monitor_ids"]);

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(json!({
            "title": "Patch night",
            "recurrence": { "frequency": "weekly", "start_time": "2am", "duration_minutes": 60 },
            "all_monitors": true,
        }))
        .await
        .assert_unprocessable()
        .assert_invalid(&["recurrence.weekdays", "recurrence.start_time"]);

    app.assert_database_count("maintenance_windows", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_viewers_key_can_read_windows_but_not_change_them(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let token = token_for(&viewer).await?;
    let window = MaintenanceWindow::factory().covering_all().create().await?;
    let url = format!("/api/v1/maintenance-windows/{}", window.id);
    let body = json!({
        "title": "Sneaky",
        "starts_at": "2030-01-01T10:00:00Z",
        "ends_at": "2030-01-01T11:00:00Z",
        "all_monitors": true,
    });

    app.get("/api/v1/maintenance-windows")
        .token(&token)
        .await
        .assert_ok()
        .assert_json_count(1);
    app.get(&url).token(&token).await.assert_ok();

    app.post("/api/v1/maintenance-windows")
        .token(&token)
        .json(body.clone())
        .await
        .assert_forbidden();
    app.put(&url).token(&token).json(body).await.assert_forbidden();
    app.delete(&url).token(&token).await.assert_forbidden();

    app.get("/api/v1/maintenance-windows").await.assert_unauthorized();

    app.assert_database_count("maintenance_windows", 1).await;
    assert_eq!(MaintenanceWindow::find_or_fail(window.id).await?.title, window.title);

    Ok(())
}

#[laravel::test]
async fn work_in_progress_is_extended_and_finished_through_the_api(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T12:00:00Z"));
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let viewer_token = token_for(&User::factory().viewer().create().await?).await?;
    let window = create!(MaintenanceWindow::factory().covering_all() {
        title: "Database upgrade",
        starts_at: at("2027-01-05T11:00:00Z"),
        ends_at: at("2027-01-05T13:00:00Z"),
    })
    .await?;
    let extension = format!("/api/v1/maintenance-windows/{}/extension", window.id);
    let completion = format!("/api/v1/maintenance-windows/{}/completion", window.id);

    app.post(&completion).token(&viewer_token).await.assert_forbidden();
    app.post(&extension)
        .token(&token)
        .json(json!({ "minutes": 1441 }))
        .await
        .assert_invalid(&["minutes"]);
    app.post(&extension)
        .token(&token)
        .json(json!({ "minutes": 30 }))
        .await
        .assert_ok()
        .assert_json_path("ends_at", json!(at("2027-01-05T13:30:00Z")))
        .assert_json_path("active", true);
    app.post(&completion)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("ends_at", json!(at("2027-01-05T12:00:00Z")))
        .assert_json_path("active", false);

    for event in ["maintenance.extended", "maintenance.finished"] {
        app.assert_database_has(
            "log_entries",
            json!({ "event": event, "subject_name": "Database upgrade" }),
        )
        .await;
    }

    // Over now: ending it again does no harm, and there is nothing left to stretch.
    app.travel(1.minute());
    app.post(&completion)
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("ends_at", json!(at("2027-01-05T12:00:00Z")));
    app.post(&extension)
        .token(&token)
        .json(json!({ "minutes": 30 }))
        .await
        .assert_status(409);

    Ok(())
}

#[laravel::test]
async fn a_repeating_window_is_finished_until_its_next_occurrence_but_not_extended(
    app: Application,
) -> laravel::Result<()> {
    app.travel_to(at("2027-01-05T02:30:00Z"));
    let admin = User::factory().create().await?;
    let token = token_for(&admin).await?;
    let nightly = Recurrence {
        frequency: Frequency::Daily,
        start_time: "02:00".parse().unwrap(),
        duration_minutes: 60,
        timezone: "UTC".into(),
        until: None,
    };
    let window = create!(MaintenanceWindow::factory().covering_all().repeating(nightly) {
        starts_at: at("2027-01-05T02:00:00Z"),
        ends_at: at("2027-01-05T03:00:00Z"),
    })
    .await?;
    let url = format!("/api/v1/maintenance-windows/{}", window.id);

    app.post(format!("{url}/extension"))
        .token(&token)
        .json(json!({ "minutes": 30 }))
        .await
        .assert_status(409);
    app.post(format!("{url}/completion"))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("active", false)
        .assert_json_path("next_occurrence.starts_at", json!(at("2027-01-06T02:00:00Z")));

    Ok(())
}
