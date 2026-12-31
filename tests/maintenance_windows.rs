use app::models::{DayOfWeek, Frequency, MaintenanceWindow, Monitor, MonitorStatus, StatusPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, civil};
use serde_json::Value;

#[laravel::test]
async fn an_admin_can_plan_a_window_for_chosen_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;

    app.get("/maintenance/create")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("maintenance/Create")
        .has_count("monitors", 1);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Database upgrade",
            "description": "Postgres 17.",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T11:30:00+01:00",
            "monitor_ids": [monitor.id, "01a23667-f4a3-79b4-9c4d-36eaba60ccf6"],
        }))
        .await
        .assert_redirect_to("/maintenance");

    let window = MaintenanceWindow::query().first_or_fail().await?;
    assert_eq!(window.title, "Database upgrade");
    assert_eq!(window.ends_at, "2030-01-01T10:30:00Z".parse()?);
    assert!(!window.all_monitors);
    assert_eq!(window.monitors().get().await?[0].id, monitor.id);

    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("maintenance/Index")
        .equals("windows.0.title", "Database upgrade")
        .equals("windows.0.state", "upcoming")
        .equals("windows.0.chosen.names.0", monitor.name.as_str());

    Ok(())
}

#[laravel::test]
async fn an_admin_can_plan_a_recurring_window(app: Application) -> laravel::Result<()> {
    app.travel_to("2027-01-06T12:00:00Z".parse::<Timestamp>()?);
    let admin = User::factory().create().await?;

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Patch night",
            "starts_at": null,
            "ends_at": null,
            "recurrence": {
                "frequency": "weekly",
                "weekdays": ["tuesday", "thursday"],
                "start_time": "23:30",
                "duration_minutes": 90,
                "timezone": "Europe/Amsterdam",
                "until": "2027-06-30",
            },
            "all_monitors": true,
        }))
        .await
        .assert_redirect_to("/maintenance");

    let window = MaintenanceWindow::query().first_or_fail().await?;
    let recurrence = window.recurrence.clone().expect("the window repeats");
    assert_eq!(
        recurrence.frequency,
        Frequency::Weekly {
            weekdays: vec![DayOfWeek::Tuesday, DayOfWeek::Thursday]
        }
    );
    assert_eq!(recurrence.until, Some(civil::date(2027, 6, 30)));
    assert_eq!(window.starts_at, "2027-01-07T22:30:00Z".parse()?);
    assert_eq!(window.ends_at, "2027-01-08T00:00:00Z".parse()?);

    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("windows.0.state", "upcoming")
        .equals("windows.0.recurrence.frequency", "weekly")
        .equals("windows.0.recurrence.start_time", "23:30")
        .equals("windows.0.next.starts_at", "2027-01-07T22:30:00Z");

    app.travel_to("2027-01-12T23:00:00Z".parse::<Timestamp>()?);

    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("windows.0.state", "active")
        .equals("windows.0.next.starts_at", "2027-01-12T22:30:00Z");

    app.get(format!("/maintenance/{}/edit", window.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("window.recurrence.weekdays", json!(["tuesday", "thursday"]));

    app.travel_to("2027-07-01T12:00:00Z".parse::<Timestamp>()?);

    app.get("/maintenance?past=true")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("windows", 0)
        .equals("past.data.0.state", "past")
        .equals("past.data.0.next", json!(null));

    Ok(())
}

#[laravel::test]
async fn a_window_can_be_switched_between_one_off_and_recurring(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let window = MaintenanceWindow::factory().covering_all().create().await?;
    let url = format!("/maintenance/{}", window.id);

    app.put(&url)
        .acting_as(&admin)
        .json(json!({
            "title": "Monthly",
            "starts_at": null,
            "ends_at": null,
            "recurrence": {
                "frequency": "monthly",
                "weekdays": [],
                "day_of_month": 31,
                "start_time": "04:00",
                "duration_minutes": 30,
                "until": null,
            },
            "all_monitors": true,
        }))
        .await
        .assert_redirect_to("/maintenance");

    let recurrence = MaintenanceWindow::find_or_fail(window.id).await?.recurrence;
    assert_eq!(
        recurrence.map(|recurrence| (recurrence.frequency, recurrence.timezone)),
        Some((Frequency::Monthly { day_of_month: 31 }, "UTC".to_string()))
    );

    app.put(&url)
        .acting_as(&admin)
        .json(json!({
            "title": "Once",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T11:00:00Z",
            "recurrence": null,
            "all_monitors": true,
        }))
        .await
        .assert_redirect_to("/maintenance");

    let window = MaintenanceWindow::find_or_fail(window.id).await?;
    assert!(window.recurrence.is_none());
    assert_eq!(window.starts_at, "2030-01-01T10:00:00Z".parse()?);

    Ok(())
}

#[laravel::test]
async fn a_recurring_window_needs_a_usable_schedule(app: Application) -> laravel::Result<()> {
    app.travel_to("2027-01-06T12:00:00Z".parse::<Timestamp>()?);
    let admin = User::factory().create().await?;
    let invalid = |recurrence: Value| {
        json!({
            "title": "Patch night",
            "recurrence": recurrence,
            "all_monitors": true,
        })
    };

    app.post("/maintenance")
        .acting_as(&admin)
        .json(invalid(json!({
            "frequency": "weekly",
            "weekdays": [],
            "start_time": "25:00",
            "duration_minutes": 0,
            "timezone": "Mars/Olympus_Mons",
        })))
        .await
        .assert_invalid(&[
            "recurrence.weekdays",
            "recurrence.start_time",
            "recurrence.duration_minutes",
            "recurrence.timezone",
        ]);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(invalid(json!({
            "frequency": "monthly",
            "start_time": "02:00",
            "duration_minutes": 1441,
        })))
        .await
        .assert_invalid(&["recurrence.day_of_month", "recurrence.duration_minutes"]);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(invalid(json!({
            "frequency": "hourly",
            "start_time": "02:00",
            "duration_minutes": 60,
        })))
        .await
        .assert_invalid(&["recurrence.frequency"]);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(invalid(json!({
            "frequency": "daily",
            "start_time": "02:00",
            "duration_minutes": 60,
            "until": "2027-01-05",
        })))
        .await
        .assert_invalid(&["recurrence.until"]);

    app.assert_database_count("maintenance_windows", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_window_needs_a_time_range_and_monitors(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Backwards",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T09:00:00Z",
            "all_monitors": true,
        }))
        .await
        .assert_invalid(&["ends_at"]);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Nothing covered",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T11:00:00Z",
            "monitor_ids": [],
        }))
        .await
        .assert_invalid(&["monitor_ids"]);

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({ "title": "No times", "starts_at": "2030-01-01T10:00", "all_monitors": true }))
        .await
        .assert_invalid(&["starts_at", "ends_at"]);

    app.assert_database_count("maintenance_windows", 0).await;

    Ok(())
}

#[laravel::test]
async fn a_window_can_be_changed_and_deleted(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let window = MaintenanceWindow::factory().create().await?;
    window.monitors().attach(&monitor).await?;
    let url = format!("/maintenance/{}", window.id);

    app.get(format!("{url}/edit"))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .component("maintenance/Edit")
        .equals("window.title", window.title.as_str())
        .has_count("window.monitor_ids", 1);

    app.put(&url)
        .acting_as(&admin)
        .json(json!({
            "title": "Everything",
            "starts_at": "2030-01-01T10:00:00Z",
            "ends_at": "2030-01-01T11:00:00Z",
            "all_monitors": true,
            "monitor_ids": [monitor.id],
        }))
        .await
        .assert_redirect_to("/maintenance");

    let window = MaintenanceWindow::find_or_fail(window.id).await?;
    assert_eq!(window.title, "Everything");
    assert!(window.all_monitors);
    assert!(window.monitors().get().await?.is_empty());

    app.delete(&url)
        .acting_as(&admin)
        .await
        .assert_redirect_to("/maintenance");
    app.assert_database_count("maintenance_windows", 0).await;
    app.assert_database_count("monitors", 1).await;

    Ok(())
}

#[laravel::test]
async fn viewers_can_see_windows_but_not_change_them(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let window = MaintenanceWindow::factory().covering_all().create().await?;
    let url = format!("/maintenance/{}", window.id);
    let form = json!({
        "title": "Sneaky",
        "starts_at": "2030-01-01T10:00:00Z",
        "ends_at": "2030-01-01T11:00:00Z",
        "all_monitors": true,
    });

    app.get("/maintenance")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("windows.0.state", "active");

    app.get("/maintenance/create")
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.get(format!("{url}/edit"))
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post("/maintenance")
        .acting_as(&viewer)
        .json(form.clone())
        .await
        .assert_forbidden();
    app.put(&url).acting_as(&viewer).json(form).await.assert_forbidden();
    app.delete(&url).acting_as(&viewer).await.assert_forbidden();

    app.assert_database_count("maintenance_windows", 1).await;
    assert_eq!(MaintenanceWindow::find_or_fail(window.id).await?.title, window.title);

    Ok(())
}

#[laravel::test]
async fn guests_cannot_see_windows(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/maintenance").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn the_dashboard_shows_monitors_under_maintenance(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let covered = create!(Monitor::factory() { name: "A", status: MonitorStatus::Down }).await?;
    let other = create!(Monitor::factory() { name: "B" }).await?;
    let window = create!(MaintenanceWindow::factory() { title: "Switch swap" }).await?;
    window.monitors().attach(&covered).await?;

    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals(&format!("statuses.{}.0", covered.id), "maintenance")
        .equals(&format!("statuses.{}.0", other.id), "pending");

    app.get(format!("/monitors/{}", covered.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("monitor.maintenance", true)
        .equals("maintenance.0.title", "Switch swap")
        .equals("maintenance.0.active", true);

    Ok(())
}

#[laravel::test]
async fn the_status_page_shows_maintenance_without_leaking_other_monitors(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    let hidden = create!(Monitor::factory() { name: "Internal" }).await?;
    page.monitors().attach(&api).await?;

    let active = create!(MaintenanceWindow::factory() {
        title: "Database upgrade",
        description: "Read-only for a few minutes.",
    })
    .await?;
    active.monitors().attach([&api, &hidden]).await?;
    let upcoming = create!(MaintenanceWindow::factory() {
        title: "Network work",
        starts_at: laravel::now().plus(1.day()),
        ends_at: laravel::now().plus(25.hours()),
    })
    .await?;
    upcoming.monitors().attach(&api).await?;
    let elsewhere = create!(MaintenanceWindow::factory() { title: "Private work" }).await?;
    elsewhere.monitors().attach(&hidden).await?;
    let past = create!(MaintenanceWindow::factory() {
        title: "Old work",
        starts_at: laravel::now().minus(2.days()),
        ends_at: laravel::now().minus(1.day()),
    })
    .await?;
    past.monitors().attach(&api).await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .equals("status.overall", "maintenance")
        .equals("status.monitors.0.maintenance", true)
        .has_count("status.maintenance", 2)
        .equals("status.maintenance.0.title", "Database upgrade")
        .equals("status.maintenance.0.description", "Read-only for a few minutes.")
        .equals("status.maintenance.0.active", true)
        .equals("status.maintenance.0.affects", json!(["API"]))
        .missing("status.maintenance.0.id")
        .equals("status.maintenance.1.title", "Network work")
        .equals("status.maintenance.1.active", false);
    response
        .assert_dont_see("Internal")
        .assert_dont_see("Private work")
        .assert_dont_see("Old work");

    Ok(())
}

#[laravel::test]
async fn planning_a_window_refreshes_cached_status_pages(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Up }).await?;
    page.monitors().attach(&monitor).await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.overall", "operational");

    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Now",
            "starts_at": laravel::now().minus(1.minute()).timestamp(),
            "ends_at": laravel::now().plus(1.hour()).timestamp(),
            "all_monitors": true,
        }))
        .await
        .assert_redirect();

    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("status.overall", "maintenance")
        .has_count("status.maintenance", 1);

    Ok(())
}

#[laravel::test]
async fn earlier_work_can_be_planned_again_with_its_details_filled_in(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    let window = create!(MaintenanceWindow::factory() { title: "Database upgrade" }).await?;
    window.monitors().attach(&monitor).await?;

    app.get(format!("/maintenance/create?from={}", window.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("window.title", "Database upgrade")
        .equals("window.starts_at", Value::Null)
        .equals("window.monitor_ids.0", json!(monitor.id));

    Ok(())
}
