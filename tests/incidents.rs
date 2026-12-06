use app::models::{CheckResult, Incident, Monitor, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn guests_cannot_see_incidents(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/incidents").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn incidents_are_listed_newest_first_across_monitors(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    create!(Incident {
        monitor_id: website.id,
        cause: "Unexpected status 503",
        started_at: laravel::now().minus(2.hours()),
        resolved_at: laravel::now().minus(1.hour()),
    })
    .await?;
    create!(Incident {
        monitor_id: api.id,
        cause: "Timed out",
        started_at: laravel::now().minus(5.minutes()),
    })
    .await?;

    app.get("/incidents")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("incidents/Index")
        .has_count("incidents", 2)
        .equals("incidents.0.cause", "Timed out")
        .equals("incidents.0.monitor.name", "API")
        .equals("incidents.1.monitor.name", "Website")
        .equals("open", false)
        .equals("openCount", 1);

    app.get("/incidents?open=true")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.monitor.name", "API")
        .equals("open", true);

    Ok(())
}

#[laravel::test]
async fn an_incident_shows_the_checks_around_it(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let incident = create!(Incident {
        monitor_id: monitor.id,
        cause: "Timed out",
        started_at: laravel::now().minus(2.hours()),
        resolved_at: laravel::now().minus(1.hour()),
    })
    .await?;

    for (minutes_ago, up) in [(125, true), (110, false), (55, true), (30, true), (180, true)] {
        create!(CheckResult::factory() {
            monitor: &monitor,
            up,
            checked_at: laravel::now().minus(minutes_ago.minutes()),
        })
        .await?;
    }

    app.get(format!("/incidents/{}", incident.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .component("incidents/Show")
        .equals("incident.cause", "Timed out")
        .equals("incident.monitor.id", monitor.id.to_string())
        .has_count("results", 3)
        .equals("results.0.up", true)
        .equals("results.1.up", false);

    Ok(())
}
