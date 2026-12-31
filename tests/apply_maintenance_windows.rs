//! The maintenance windows of a configuration that is sent as a whole.

mod support;

use app::models::{MaintenanceWindow, Monitor, MonitorGroup, StatusPage, Tag};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;
use support::{Client, actions, changes, document, ours, paths, ping};

async fn window(key: &str) -> laravel::Result<MaintenanceWindow> {
    MaintenanceWindow::query()
        .filter(MaintenanceWindow::key.eq(key))
        .first_or_fail()
        .await
}

fn in_minutes(minutes: i64) -> Timestamp {
    laravel::now().plus(minutes.minutes()).timestamp()
}

/// Work on the monitor `web`, from and until so many minutes from now.
fn work(key: &str, from: i64, until: i64) -> Value {
    json!({ "key": key, "title": key, "starts_at": in_minutes(from), "ends_at": in_minutes(until), "monitors": ["web"] })
}

fn nightly() -> Value {
    json!({
        "key": "nightly", "title": "Backups", "all_monitors": true,
        "recurrence": { "frequency": "daily", "start_time": "02:00", "duration_minutes": 30, "timezone": "Europe/London" },
    })
}

fn with_windows(windows: Value) -> Value {
    let mut web = ping("web");
    web["tags"] = json!(["customer"]);
    web["group"] = json!("Example");
    let shop =
        json!({ "key": "shop", "name": "Shop", "roles": [{ "kind": "database", "monitors": [{ "key": "db" }] }] });

    document(json!({ "monitors": [web, ping("db")], "services": [shop], "maintenance_windows": windows }))
}

fn fields<'a>(answer: &'a Value, key: &str) -> Vec<&'a str> {
    let changes = changes(answer, key).as_array().unwrap();

    changes.iter().map(|change| change["field"].as_str().unwrap()).collect()
}

async fn monitor_count(app: &Application, client: &Client<'_>, key: &str) -> Value {
    let answer = app
        .get(format!("/api/v1/maintenance-windows/by-key/{key}"))
        .token(&client.read)
        .await;

    answer.assert_ok().json()["monitor_count"].clone()
}

#[laravel::test]
async fn windows_cover_what_the_same_document_makes(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let client = Client::new(&app).await?;
    let selecting = |key: &str, selector: Value| json!({ "key": key, "title": key, "starts_at": in_minutes(-5), "ends_at": in_minutes(60), "selector": selector });
    let all = with_windows(json!([
        work("update", 60, 90),
        nightly(),
        selecting("tag", json!({ "tags": ["Customer"], "groups": ["example"] })),
        selecting("service", json!({ "services": ["shop"] })),
        { "key": "weekly", "title": "Weekly", "monitors": ["db", "web"], "description": "Every week",
          "recurrence": { "frequency": "weekly", "weekdays": ["friday", "monday"], "start_time": "23:30", "duration_minutes": 60, "until": "2199-01-31" } },
        { "key": "monthly", "title": "Monthly", "monitors": ["db"],
          "recurrence": { "frequency": "monthly", "day_of_month": 31, "start_time": "00:00", "duration_minutes": 1440 } },
    ]));

    let applied = client.settle(&all).await;
    assert_eq!(applied["summary"]["create"], 9);
    assert_eq!(fields(&applied, "nightly"), ["title", "recurrence", "all_monitors"]);
    assert_eq!(
        changes(&applied, "tag")[3],
        json!({ "field": "selector", "from": null, "to": { "tags": ["customer"], "groups": ["Example"] } })
    );
    assert_eq!(changes(&applied, "service")[3]["to"], json!({ "services": ["shop"] }));
    assert_eq!(changes(&applied, "weekly")[3]["to"], json!(["db", "web"]));
    for (key, count) in [
        ("update", 1),
        ("nightly", 2),
        ("tag", 1),
        ("service", 1),
        ("weekly", 2),
        ("monthly", 1),
    ] {
        assert_eq!(monitor_count(&app, &client, key).await, count, "{key}");
    }

    let made = window("update").await?;
    assert_eq!((made.starts_at, made.managed_by), (in_minutes(60), Some(ours())));
    assert!(made.api_key_id.is_some());
    app.assert_database_has(
        "log_entries",
        json!({ "event": "maintenance.created", "subject_name": "Backups" }),
    )
    .await;

    // Weekdays have no order, and a label by another name is still that label...
    update!(Tag::query() { name: "client" }).await?;
    let mut same = all.clone();
    same["maintenance_windows"][4]["recurrence"]["weekdays"] = json!(["monday", "friday"]);
    same["maintenance_windows"][2]["selector"]["tags"] = json!(["client"]);
    same["monitors"][0]["tags"] = json!(["client"]);
    assert_eq!(client.apply(&same).await["changed"], false);

    let mut other = same.clone();
    other["maintenance_windows"][2]["selector"] = json!({ "services": ["shop"] });
    other["maintenance_windows"][0]["description"] = json!("Moving to a new server");
    other["maintenance_windows"][0]["monitors"] = json!(["db"]);
    let applied = client.settle(&other).await;
    assert_eq!(actions(&applied), [("tag", "update"), ("update", "update")]);
    assert_eq!(fields(&applied, "update"), ["description", "monitors"]);
    assert_eq!(
        changes(&applied, "tag")[0],
        json!({ "field": "selector", "from": { "tags": ["client"], "groups": ["Example"] }, "to": { "services": ["shop"] } })
    );

    Ok(())
}

#[laravel::test]
async fn work_that_is_over_is_not_started_again(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let client = Client::new(&app).await?;
    let planned = with_windows(json!([work("update", -10, 60), nightly()]));
    client.settle(&planned).await;

    let finish = || {
        app.post("/api/v1/maintenance-windows/by-key/update/completion")
            .token(&client.write)
            .json(json!({}))
    };
    finish().await.assert_ok();
    let ended_at = window("update").await?.ends_at;
    assert_eq!(client.apply(&planned).await["changed"], false);

    // Its other fields can still change without that...
    let mut renamed = planned.clone();
    renamed["maintenance_windows"][0]["title"] = json!("Another title");
    client.settle(&renamed).await;
    assert_eq!(window("update").await?.ends_at, ended_at);
    app.travel(2.hours());
    assert_eq!(client.apply(&renamed).await["changed"], false);

    // Another end is another plan...
    renamed["maintenance_windows"][0]["ends_at"] = json!(in_minutes(30));
    let applied = client.settle(&renamed).await;
    assert_eq!(fields(&applied, "update"), ["ends_at"]);
    assert!(window("update").await?.is_active());

    Ok(())
}

#[laravel::test]
async fn a_time_finer_than_what_is_stored_is_the_same_time(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let mut fine = work("update", 60, 90);
    fine["starts_at"] = json!("2199-01-01T10:00:00.123456789+02:00");
    fine["ends_at"] = json!("2199-01-01T12:00:00.987654321Z");
    client.settle(&with_windows(json!([fine]))).await;

    Ok(())
}

#[laravel::test]
async fn work_that_goes_on_now_has_to_find_its_monitors(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let client = Client::new(&app).await?;
    create!(Tag {
        name: "nobody",
        color: app::models::TagColor::Blue
    })
    .await?;
    let old = create!(Monitor::factory() { key: "old", managed_by: ours(), group: MonitorGroup::factory().state(|group, _| group.name("Old")) }).await?;
    let selecting = |from: i64, selector: Value| {
        with_windows(json!([
            { "key": "update", "title": "Update", "starts_at": in_minutes(from), "ends_at": in_minutes(60), "selector": selector },
        ]))
    };

    let refusal = client
        .refused(422, "invalid_document", &selecting(-5, json!({ "tags": ["nobody"] })))
        .await;
    assert_eq!(paths(&refusal), ["maintenance_windows[0].selector"]);
    client
        .refused(
            422,
            "invalid_document",
            &selecting(-5, json!({ "tags": ["customer"], "services": ["shop"] })),
        )
        .await;
    client.preview(&selecting(-5, json!({ "groups": ["old"] }))).await;
    // Later on there may be some...
    client.preview(&selecting(5, json!({ "tags": ["nobody"] }))).await;

    // One that goes in the same run is not there anymore...
    let mut last = selecting(-5, json!({ "groups": ["old"] }));
    last["options"] = json!({ "prune": "delete" });
    client.refused(422, "invalid_document", &last).await;
    old.delete().await?;
    client.refused(422, "invalid_document", &last).await;

    Ok(())
}

#[laravel::test]
async fn a_window_that_is_gone_is_deleted_unless_it_goes_on(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let client = Client::new(&app).await?;
    let all = with_windows(json!([
        work("over", -90, -60),
        work("now", -10, 60),
        work("later", 60, 90),
        nightly(),
        work("stays", 60, 90)
    ]));
    client.settle(&all).await;

    let mut fewer = with_windows(json!([work("stays", 60, 90)]));
    fewer["options"] = json!({ "prune": "pause" });
    let applied = client.apply(&fewer).await;
    assert_eq!(
        actions(&applied),
        [("later", "delete"), ("nightly", "delete"), ("now", "keep")]
    );
    assert_eq!(applied["warnings"][0]["code"], "in_progress");
    assert_eq!(MaintenanceWindow::query().count().await?, 3);

    // Once it is over nobody has to clear it up...
    app.travel(2.hours());
    fewer["maintenance_windows"] = json!([]);
    let applied = client.apply(&fewer).await;
    assert_eq!(
        (&applied["changed"], applied["items"].as_array().unwrap().len()),
        (&json!(false), 0)
    );

    // What a window covers is still used by it...
    let mut other = with_windows(json!([nightly()]));
    other["maintenance_windows"][0] = work("ahead", 60, 90);
    client.apply(&other).await;
    let mut without = document(json!({ "monitors": [ping("db")] }));
    without["options"] = json!({ "prune": "delete" });
    assert_eq!(
        actions(&client.apply(&without).await),
        [("web", "keep"), ("shop", "orphaned"), ("ahead", "orphaned")]
    );

    Ok(())
}

#[laravel::test]
async fn visitors_read_of_the_work_at_once(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    client.apply(&with_windows(json!([]))).await;
    let page = create!(StatusPage::factory() { slug: "example" }).await?;
    let web = Monitor::query().filter(Monitor::key.eq("web")).first_or_fail().await?;
    page.monitors().attach(web.id).await?;
    app.get("/status/example")
        .await
        .assert_ok()
        .assert_dont_see("Moving house");

    let mut moving = work("moving", 60, 90);
    moving["title"] = json!("Moving house");
    client.apply(&with_windows(json!([moving]))).await;
    app.get("/status/example").await.assert_ok().assert_see("Moving house");

    Ok(())
}

#[laravel::test]
async fn windows_that_make_no_sense_are_refused(app: Application) -> laravel::Result<()> {
    let client = Client::new(&app).await?;
    let repeating =
        |recurrence: Value| json!({ "key": "k", "title": "t", "all_monitors": true, "recurrence": recurrence });
    let daily = json!({ "frequency": "daily", "start_time": "02:00", "duration_minutes": 30 });
    let with = |mut window: Value, field: &str, value: Value| {
        window[field] = value;
        window
    };
    let recurring = |field: &str, value: Value| repeating(with(daily.clone(), field, value));
    let cases = [
        (with(work("k", 1, 2), "duration_minutes", json!(30)), "duration_minutes"),
        (
            with(work("k", 1, 2), "ends_at", json!("2020-01-01T00:00:00Z")),
            "ends_at",
        ),
        (with(work("k", 1, 2), "starts_at", json!("tomorrow")), "starts_at"),
        (
            with(work("k", 1, 2), "starts_at", json!("-004000-01-01T00:00:00Z")),
            "starts_at",
        ),
        (with(work("k", 1, 2), "starts_at", Value::Null), "starts_at"),
        (with(work("k", 1, 2), "recurrence", daily.clone()), "starts_at"),
        (with(work("k", 1, 2), "monitors", json!([])), "monitors"),
        (with(work("k", 1, 2), "monitors", json!(["nothing"])), "monitors[0]"),
        (with(work("k", 1, 2), "all_monitors", json!(true)), "monitors"),
        (with(work("k", 1, 2), "selector", json!({})), "selector"),
        (
            with(work("k", 1, 2), "selector", json!({ "tags": [] })),
            "selector.tags",
        ),
        (
            with(work("k", 1, 2), "selector", json!({ "tags": ["nothing"] })),
            "selector.tags[0]",
        ),
        (
            with(work("k", 1, 2), "selector", json!({ "services": ["nothing"] })),
            "selector.services[0]",
        ),
        (
            with(work("k", 1, 2), "selector", json!({ "names": ["a"] })),
            "selector.names",
        ),
        (recurring("start_time", json!("2:00")), "recurrence.start_time"),
        (recurring("start_time", json!("25:00")), "recurrence.start_time"),
        (recurring("timezone", json!("Mars/Olympus")), "recurrence.timezone"),
        (recurring("until", json!("2020-01-01")), "recurrence.until"),
        (recurring("weekdays", json!(["monday"])), "recurrence.weekdays"),
        (recurring("frequency", json!("weekly")), "recurrence.weekdays"),
        (recurring("frequency", json!("monthly")), "recurrence.day_of_month"),
        (
            recurring("duration_minutes", json!(1441)),
            "recurrence.duration_minutes",
        ),
    ];

    for (window, field) in cases {
        let refusal = client
            .refused(422, "invalid_document", &with_windows(json!([window])))
            .await;
        assert_eq!(
            paths(&refusal)[0],
            format!("maintenance_windows[0].{field}"),
            "{refusal}"
        );
    }

    // A mistake in the defaults is one mistake...
    let mut wrong = with_windows(json!([work("a", 1, 2), work("b", 1, 2)]));
    wrong["defaults"] = json!({ "maintenance_windows": { "selector": { "tags": ["nothing"] } } });
    let refusal = client.refused(422, "invalid_document", &wrong).await;
    assert_eq!(paths(&refusal), ["defaults.maintenance_windows.selector.tags[0]"]);

    Ok(())
}
