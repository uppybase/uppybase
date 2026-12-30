use app::models::{CheckResult, Incident, MaintenanceWindow, Monitor, MonitorStatus, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn the_dashboard_counts_monitors_and_lists_the_ones_needing_attention(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    create!(Monitor::factory() { name: "Website", status: MonitorStatus::Up }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    create!(Monitor::factory() { name: "Checkout", status: MonitorStatus::Up, degraded: true }).await?;
    create!(Monitor::factory().paused() { name: "Staging", status: MonitorStatus::Down }).await?;
    let incident = create!(Incident {
        monitor_id: api.id,
        cause: "Timed out",
        started_at: laravel::now().minus(5.minutes()),
    })
    .await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("dashboard/Show")
        .equals("total", 4)
        .equals("counts.up", 1)
        .equals("counts.down", 1)
        .equals("counts.degraded", 1)
        .equals("counts.paused", 1)
        .has_count("attention", 2)
        .equals("attention.0.name", "API")
        .equals("attention.0.status", "down")
        .equals("attention.0.incident.id", incident.id.to_string().as_str())
        .equals("attention.0.incident.cause", "Timed out")
        .equals("attention.1.name", "Checkout")
        .equals("attention.1.status", "degraded")
        .equals("attention.1.incident", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_dashboard_lists_what_went_down_and_came_back_in_the_last_day(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let incident = create!(Incident {
        monitor_id: api.id,
        cause: "Unexpected status 503",
        started_at: laravel::now().minus(2.hours()),
        resolved_at: laravel::now().minus(1.hour()),
    })
    .await?;
    create!(Incident {
        monitor_id: api.id,
        cause: "Timed out",
        started_at: laravel::now().minus(3.days()),
        resolved_at: laravel::now().minus(2.days()),
    })
    .await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("events", 2)
        .equals("events.0.incident_id", incident.id.to_string().as_str())
        .equals("events.0.recovered", true)
        .equals("events.1.recovered", false)
        .equals("events.1.monitor", "API")
        .equals("events.1.cause", "Unexpected status 503");

    Ok(())
}

#[laravel::test]
async fn the_dashboard_shows_maintenance_in_progress(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let covered = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;
    let window = create!(MaintenanceWindow::factory() { title: "Switch swap" }).await?;
    window.monitors().attach(&covered).await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("counts.maintenance", 1)
        .has_count("attention", 0)
        .has_count("maintenance", 1)
        .equals("maintenance.0.title", "Switch swap")
        .equals("maintenance.0.active", true)
        .equals("maintenance.0.monitors", 1);

    Ok(())
}

#[laravel::test]
async fn the_monitor_overview_lives_under_monitors(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/").await.assert_redirect_to("/login");
    app.get("/monitors")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("monitors/Index");

    Ok(())
}

#[laravel::test]
async fn a_bookmark_of_the_old_overview_lands_on_the_filtered_overview(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;

    app.get("/?group=Client%20sites&tag=production")
        .acting_as(&viewer)
        .await
        .assert_redirect_to("/monitors?tag=production&group=Client%20sites");

    app.get("/?range=7d")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("dashboard/Show");

    Ok(())
}

#[laravel::test]
async fn an_incident_that_is_not_about_one_monitor_leaves_the_monitors_on_the_dashboard_alone(
    app: Application,
) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    create!(Monitor::factory() { name: "API", status: MonitorStatus::Down }).await?;
    create!(Incident {
        started_at: laravel::now().minus(1.hour())
    })
    .await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("events", 0)
        .has_count("attention", 1)
        .equals("attention.0.incident", json!(null));

    Ok(())
}

#[laravel::test]
async fn the_dashboard_averages_uptime_and_response_times(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let now = laravel::now();
    let viewer = User::factory().viewer().create().await?;
    let created_at = now.minus(60.days());
    let api = create!(Monitor::factory() { created_at: created_at.clone(), last_checked_at: now.clone() }).await?;
    // Last checked within the month but not in the last day, so it counts for the month only.
    create!(Monitor::factory() { created_at: created_at.clone(), last_checked_at: now.minus(3.days()) }).await?;
    // Never checked, so it says nothing about uptime.
    create!(Monitor::factory() { created_at }).await?;
    create!(CheckResult::factory() { monitor: &api, response_time_ms: 100, checked_at: now.minus(2.hours()) }).await?;
    create!(CheckResult::factory() { monitor: &api, response_time_ms: 300, checked_at: now.minus(1.hour()) }).await?;
    create!(Incident {
        monitor_id: api.id,
        started_at: now.minus(12.hours())
    })
    .await?;

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        // The day starts on a half-hour, so it is a little shorter than 24 hours.
        .satisfies("uptime.day", |uptime: f64| (0.48..=0.5).contains(&uptime))
        .satisfies("uptime.month", |uptime: f64| (0.99..0.993).contains(&uptime))
        .missing("avgResponseMs")
        .load_deferred_props()
        .await
        .equals("avgResponseMs", 200);

    Ok(())
}

#[laravel::test]
async fn a_large_outage_names_the_most_alarming_monitors_only(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    create!(Monitor::factory() { name: "A slow one", status: MonitorStatus::Up, degraded: true }).await?;
    for number in 0..51 {
        create!(Monitor::factory() { name: format!("Site {number:02}"), status: MonitorStatus::Down }).await?;
    }

    app.get("/")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("counts.down", 51)
        .has_count("attention", 50)
        .equals("attention.0.name", "Site 00");

    Ok(())
}
