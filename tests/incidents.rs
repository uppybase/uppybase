use app::models::{
    AlertDelivery, ChannelKind, CheckResult, DeliveryKind, DeliveryStatus, Incident, Monitor, MonitorEnvironment,
    MonitorGroup, Service, Tag, User,
};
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
async fn incidents_can_be_narrowed_to_one_monitor_and_a_period(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let website = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    for (monitor, days_ago) in [(&website, 2), (&website, 20), (&api, 1)] {
        create!(Incident {
            monitor_id: monitor.id,
            cause: "Timed out",
            started_at: laravel::now().minus(days_ago.days()),
            resolved_at: laravel::now().minus(days_ago.days()).plus(5.minutes()),
        })
        .await?;
    }

    app.get(format!("/incidents?monitor={}", website.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 2)
        .equals("incidents.0.monitor.name", "Website")
        .equals("monitor.id", website.id.to_string())
        .equals("monitor.name", "Website");

    app.get(format!("/incidents?monitor={}&period=7d", website.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("period", "7d");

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

#[laravel::test]
async fn an_incident_tells_its_story_from_the_first_failed_check_to_the_recovery(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    let incident = create!(Incident {
        monitor_id: monitor.id,
        cause: "Timed out",
        started_at: laravel::now().minus(60.minutes()),
        resolved_at: laravel::now().minus(10.minutes()),
    })
    .await?;

    // An earlier blip that recovered, then the two failures that used up the retries and the one that opened the incident.
    for (minutes_ago, up) in [
        (90, false),
        (80, true),
        (62, false),
        (61, false),
        (60, false),
        (10, true),
    ] {
        create!(CheckResult::factory() {
            monitor: &monitor,
            up,
            message: (!up).then(|| "Timed out".to_string()),
            checked_at: laravel::now().minus(minutes_ago.minutes()),
        })
        .await?;
    }

    for (minutes_ago, event, kind, name, status, error) in [
        (
            59,
            "monitor.down",
            DeliveryKind::Alert,
            "Ops email",
            DeliveryStatus::Sent,
            None,
        ),
        (
            58,
            "monitor.down",
            DeliveryKind::Alert,
            "Slack",
            DeliveryStatus::Failed,
            Some("HTTP 500: channel_not_found"),
        ),
        (
            30,
            "monitor.still_down",
            DeliveryKind::Reminder,
            "Ops email",
            DeliveryStatus::Held,
            None,
        ),
        (
            9,
            "monitor.up",
            DeliveryKind::Recovery,
            "Ops email",
            DeliveryStatus::Queued,
            None,
        ),
    ] {
        create!(AlertDelivery {
            incident_id: incident.id,
            channel_name: name,
            channel_kind: ChannelKind::Email,
            event,
            kind,
            status,
            error: error.map(str::to_string),
            created_at: laravel::now().minus(minutes_ago.minutes()),
        })
        .await?;
    }

    let url = format!("/incidents/{}", incident.id);

    app.get(&url)
        .acting_as(&admin)
        .await
        .assert_inertia()
        .has_count("timeline", 8)
        .equals("timeline.0.kind", "failed_check")
        .equals("timeline.0.first", true)
        .equals("timeline.0.message", "Timed out")
        .equals("timeline.1.kind", "failed_check")
        .equals("timeline.1.first", false)
        .equals("timeline.2.kind", "down")
        .equals("timeline.2.cause", "Timed out")
        .equals("timeline.3.kind", "alert")
        .equals("timeline.3.event", "monitor.down")
        .equals("timeline.3.channel_name", "Ops email")
        .equals("timeline.3.alert", "alert")
        .equals("timeline.3.status", "sent")
        .equals("timeline.4.status", "failed")
        .equals("timeline.4.error", "HTTP 500: channel_not_found")
        .equals("timeline.5.alert", "reminder")
        .equals("timeline.5.status", "held")
        .equals("timeline.6.kind", "recovered")
        .equals("timeline.7.alert", "recovery")
        .equals("timeline.7.status", "queued");

    // What a channel answered is for admins only.
    app.get(&url)
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("timeline.4.status", "failed")
        .equals("timeline.4.error", json!(null));

    Ok(())
}

#[laravel::test]
async fn a_long_list_of_incidents_says_how_many_there_are_and_shows_more_on_request(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    for hours_ago in 1..=105 {
        create!(Incident {
            monitor_id: monitor.id,
            started_at: laravel::now().minus(hours_ago.hours()),
            resolved_at: laravel::now().minus(hours_ago.hours()).plus(5.minutes()),
        })
        .await?;
    }

    app.get("/incidents")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 100)
        .equals("total", 105)
        .equals("more", 200);

    app.get("/incidents?shown=200")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 105)
        .equals("more", serde_json::Value::Null);

    Ok(())
}

#[laravel::test]
async fn incidents_download_as_a_spreadsheet_with_the_filters_of_the_page(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let website = create!(Monitor::factory() { name: "Website, main" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    create!(Incident {
        monitor_id: website.id,
        cause: "Timed out",
        started_at: laravel::now().minus(2.hours()),
        resolved_at: laravel::now().minus(2.hours()).plus(5.minutes()),
    })
    .await?;
    create!(Incident {
        monitor_id: api.id,
        cause: "=HYPERLINK(1)",
        started_at: laravel::now().minus(1.hours())
    })
    .await?;

    app.get("/incidents/export").await.assert_redirect_to("/login");

    app.get("/incidents/export")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_header_contains("content-type", "text/csv")
        .assert_header_contains("content-disposition", "attachment; filename=\"uppybase-incidents-")
        .assert_see("monitor,target,cause,started_at,resolved_at,duration_seconds,service,reported_as")
        .assert_see("\"Website, main\",")
        .assert_see(",Timed out,")
        .assert_see(",300,,\r\n")
        // A cause that starts like a formula cannot run in a spreadsheet.
        .assert_see(",'=HYPERLINK(1),");

    app.get("/incidents/export?open=true")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_see("API,")
        .assert_dont_see("Website, main");

    Ok(())
}

#[laravel::test]
async fn an_incident_that_is_not_about_one_monitor_is_listed_shown_and_downloaded(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let viewer = User::factory().viewer().create().await?;
    let monitor = Monitor::factory().create().await?;
    create!(CheckResult::factory() { monitor: &monitor, up: false }).await?;
    let incident = create!(Incident {
        cause: "The load balancer is down",
        started_at: laravel::now().minus(5.minutes()),
    })
    .await?;

    app.get("/incidents")
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 1)
        .equals("incidents.0.cause", "The load balancer is down")
        .equals("incidents.0.monitor", json!(null));

    app.get(format!("/incidents?monitor={}", monitor.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .has_count("incidents", 0);

    app.get(format!("/incidents/{}", incident.id))
        .acting_as(&viewer)
        .await
        .assert_inertia()
        .equals("incident.monitor", json!(null))
        .equals("service", json!(null))
        .has_count("results", 0)
        .has_count("timeline", 1)
        .equals("timeline.0.kind", "down");

    app.get("/incidents/export")
        .acting_as(&viewer)
        .await
        .assert_ok()
        .assert_see("\r\n,,The load balancer is down,");

    Ok(())
}

#[laravel::test]
async fn incidents_can_be_narrowed_by_group_tag_and_environment(app: Application) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let host = create!(Tag::factory() { name: "host-ams1" }).await?;
    let website = create!(Monitor::factory() { name: "Website", group_id: Some(acme.id) }).await?;
    let api = create!(Monitor::factory() {
        name: "API",
        group_id: Some(acme.id),
        environment_id: Some(production.id),
    })
    .await?;
    let other = create!(Monitor::factory() { name: "Elsewhere" }).await?;
    host.monitors().attach([&api, &other]).await?;
    for (monitor, minutes, resolved_at) in [
        (&website, 3, None),
        (&api, 2, None),
        (&other, 1, Some(laravel::now().timestamp())),
    ] {
        create!(Incident {
            monitor_id: monitor.id,
            started_at: laravel::now().minus(minutes.minutes()),
            resolved_at,
        })
        .await?;
    }

    for (filters, names, open) in [
        ("group=Acme", vec!["API", "Website"], 2),
        ("tag=host-ams1", vec!["Elsewhere", "API"], 1),
        ("environment=Production", vec!["API"], 1),
        ("group=Acme&tag=host-ams1", vec!["API"], 1),
        ("tag=host-ams1&open=true", vec!["API"], 1),
        // Someone renamed or deleted it since the link was made.
        ("group=Gone", vec!["Elsewhere", "API", "Website"], 2),
    ] {
        let page = app
            .get(format!("/incidents?{filters}"))
            .acting_as(&viewer)
            .await
            .assert_inertia();
        page.has_count("incidents", names.len())
            .equals("openCount", open)
            .missing("monitors");
        let export = app.get(format!("/incidents/export?{filters}")).acting_as(&viewer).await;

        for (index, name) in names.iter().enumerate() {
            page.equals(&format!("incidents.{index}.monitor.name"), *name);
        }
        for name in ["API", "Website", "Elsewhere"] {
            match names.contains(&name) {
                true => export.assert_see(&format!("{name},")),
                false => export.assert_dont_see(&format!("{name},")),
            };
        }
    }

    Ok(())
}

#[laravel::test]
async fn a_service_incident_is_found_by_the_monitors_in_it_and_the_group_of_its_service(
    app: Application,
) -> laravel::Result<()> {
    let viewer = User::factory().viewer().create().await?;
    let acme = create!(MonitorGroup::factory() { name: "Acme" }).await?;
    create!(MonitorGroup::factory() { name: "Empty" }).await?;
    let host = create!(Tag::factory() { name: "host-ams1" }).await?;
    let monitor = Monitor::factory().create().await?;
    monitor.tags().attach(&host).await?;
    let service = create!(Service::factory() { name: "Shop", group_id: Some(acme.id) }).await?;
    let incident = create!(Incident {
        service_id: service.id,
        started_at: laravel::now()
    })
    .await?;
    create!(Incident {
        monitor_id: monitor.id,
        parent_incident_id: incident.id,
        started_at: laravel::now(),
    })
    .await?;

    for (filter, found) in [("tag=host-ams1", 1), ("group=Acme", 1), ("group=Empty", 0)] {
        app.get(format!("/incidents?{filter}"))
            .acting_as(&viewer)
            .await
            .assert_inertia()
            .has_count("incidents", found);
    }

    Ok(())
}
