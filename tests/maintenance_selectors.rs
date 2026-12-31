use app::actions::{coverage, maintenance, monitors, services};
use app::events::MonitorStatusChanged;
use app::jobs::CheckMonitor;
use app::models::{
    ApiKey, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, Service, ServiceRole,
    ServiceRoleMember, ServiceStatus, StatusPage, Tag, User,
};
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::{event, queue};
use serde_json::Value;

const WINDOWS: &str = "/api/v1/maintenance-windows";

async fn token() -> laravel::Result<String> {
    let user = User::factory().create().await?;
    let token = ApiKey::generate_token();

    create!(ApiKey {
        user: &user,
        name: "CI",
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
    })
    .await?;

    Ok(token)
}

async fn tag(name: &str) -> laravel::Result<Tag> {
    create!(Tag::factory() { name: name }).await
}

async fn tagged(name: &str, tags: &[&Tag]) -> laravel::Result<Monitor> {
    let monitor = create!(Monitor::factory() { name: name, status: MonitorStatus::Up }).await?;

    for tag in tags {
        monitor.tags().attach(*tag).await?;
    }

    Ok(monitor)
}

async fn service_with(name: &str, monitor: &Monitor) -> laravel::Result<Service> {
    let service = create!(Service::factory() { name: name }).await?;
    let role = create!(ServiceRole::factory() { service_id: service.id }).await?;
    create!(ServiceRoleMember {
        service_role_id: role.id,
        monitor_id: monitor.id
    })
    .await?;

    Ok(service)
}

/// Starts work over what a selector matches, and returns the window.
async fn start(app: &Application, token: &str, selector: Value) -> laravel::Result<MaintenanceWindow> {
    let window = app
        .post(WINDOWS)
        .token(token)
        .json(json!({ "title": "Deploy", "duration_minutes": 15, "selector": selector }))
        .await
        .assert_created()
        .json();

    MaintenanceWindow::find_or_fail(window["id"].as_str().unwrap().parse::<laravel::str::Uuid>()?).await
}

#[laravel::test]
async fn fields_narrow_a_selector_down_and_names_within_one_widen_it(app: Application) -> laravel::Result<()> {
    let token = token().await?;
    let (acme, globex) = (tag("Acme").await?, tag("Globex").await?);
    let customers = create!(MonitorGroup::factory() { name: "Customers" }).await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let mut shop = tagged("Shop", &[&acme, &globex]).await?;
    update!(shop {
        group_id: customers.id,
        environment_id: production.id,
        key: Some("shop")
    })
    .await?;
    let mut blog = tagged("Blog", &[&globex]).await?;
    update!(blog {
        environment_id: production.id
    })
    .await?;
    let staging = tagged("Staging", &[&acme]).await?;
    let other = tagged("Other", &[]).await?;
    let service = service_with("Webshop", &shop).await?;
    let mut keyed = service_with("Weblog", &blog).await?;
    update!(keyed { key: Some("weblog") }).await?;

    let counts = [
        (json!({ "selector": { "tags": ["acme"] } }), 2),
        (json!({ "selector": { "tags": ["ACME", " globex "] } }), 3),
        (
            json!({ "selector": { "tags": ["acme"], "environments": ["production"] } }),
            1,
        ),
        (json!({ "selector": { "groups": ["customers"], "tags": null } }), 1),
        (json!({ "selector": { "services": [service.id, "weblog"] } }), 2),
        (
            json!({ "selector": { "services": [service.id], "groups": ["customers"], "tags": ["acme"] } }),
            1,
        ),
        // Monitors named one by one come on top, whatever they are labelled with.
        (
            json!({ "selector": { "tags": ["acme"] }, "monitor_ids": [other.id, staging.id] }),
            3,
        ),
        (json!({ "monitor_keys": ["shop"], "monitor_ids": [other.id] }), 2),
        (json!({ "all_monitors": true }), 4),
        (json!({}), 0),
    ];

    for (body, expected) in counts {
        app.post(format!("{WINDOWS}/preview"))
            .token(&token)
            .json(body.clone())
            .await
            .assert_ok()
            .assert_exact_json(json!({ "monitor_count": expected }));
    }
    app.assert_database_count("maintenance_windows", 0).await;

    let window = start(
        &app,
        &token,
        json!({ "tags": ["acme", "globex"], "environments": ["production"] }),
    )
    .await?;
    let covered = maintenance::current().await?;
    assert!(covered.covers(shop.id) && covered.covers(blog.id));
    assert!(!covered.covers(staging.id) && !covered.covers(other.id));
    for (monitor, expected) in [(&shop, true), (&staging, false)] {
        assert_eq!(maintenance::is_over(monitor.id).await?, expected);
    }
    app.get(format!("{WINDOWS}/{}", window.id))
        .token(&token)
        .await
        .assert_ok()
        .assert_json_path("monitor_count", 2)
        .assert_json_path("monitor_ids", json!([]))
        .assert_json_path(
            "selector",
            json!({
                "tags": ["Acme", "Globex"],
                "groups": null,
                "environments": ["Production"],
                "services": null,
            }),
        );

    Ok(())
}

#[laravel::test]
async fn a_selector_that_does_not_say_what_was_meant_is_refused(app: Application) -> laravel::Result<()> {
    let token = token().await?;
    let monitor = tagged("Shop", &[&tag("acme").await?]).await?;
    tag("empty").await?;
    let refusals = [
        (json!({ "selector": { "tags": ["acme", "acne"] } }), "selector.tags"),
        (json!({ "selector": { "groups": ["nope"] } }), "selector.groups"),
        (
            json!({ "selector": { "environments": ["nope"] } }),
            "selector.environments",
        ),
        (json!({ "selector": { "services": [monitor.id] } }), "selector.services"),
        // An empty variable or a typing error would otherwise cover everything the other field matches.
        (json!({ "selector": { "tags": [], "services": null } }), "selector.tags"),
        (json!({ "selector": { "tags": ["acme"], "tag": ["acme"] } }), "selector"),
        (json!({ "selector": {} }), "monitor_ids"),
        (json!({}), "monitor_ids"),
        (json!({ "monitor_keys": ["nope"] }), "monitor_keys"),
        (json!({ "selector": { "tags": ["empty"] } }), "selector"),
        (
            json!({ "selector": { "tags": ["acme"] }, "all_monitors": true }),
            "selector",
        ),
    ];

    for (mut body, field) in refusals {
        body["title"] = json!("Deploy");
        body["duration_minutes"] = json!(15);
        app.post(WINDOWS)
            .token(&token)
            .json(body.clone())
            .await
            .assert_unprocessable()
            .assert_invalid(&[field]);
    }
    app.assert_database_count("maintenance_windows", 0).await;
    app.assert_database_count("tags", 2).await;

    // Work for later may still be waiting for its monitors, and says so.
    app.post(WINDOWS)
        .token(&token)
        .json(json!({
            "title": "Patches",
            "recurrence": { "frequency": "daily", "start_time": "02:00", "duration_minutes": 60 },
            "selector": { "tags": ["empty"] },
        }))
        .await
        .assert_created()
        .assert_json_path("monitor_count", 0);

    Ok(())
}

#[laravel::test]
async fn a_window_follows_the_tag_while_it_runs(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let token = token().await?;
    let acme = tag("acme").await?;
    let shop = tagged("Shop", &[&acme]).await?;
    let blog = tagged("Blog", &[]).await?;
    start(&app, &token, json!({ "tags": ["acme"] })).await?;

    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(1);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == blog.id);

    blog.tags().attach(&acme).await?;
    shop.tags().detach(&acme).await?;
    assert!(maintenance::is_over(blog.id).await?);
    assert!(!maintenance::is_over(shop.id).await?);
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(2);
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == shop.id);

    Ok(())
}

#[laravel::test]
async fn renaming_a_tag_changes_nothing_and_deleting_it_never_widens_the_window(
    app: Application,
) -> laravel::Result<()> {
    let token = token().await?;
    let mut acme = tag("acme").await?;
    let production = create!(MonitorEnvironment::factory() { name: "Production" }).await?;
    let mut shop = tagged("Shop", &[&acme]).await?;
    let mut blog = tagged("Blog", &[]).await?;
    update!(shop {
        environment_id: production.id
    })
    .await?;
    update!(blog {
        environment_id: production.id
    })
    .await?;
    let url = format!("{WINDOWS}/by-key/patches");
    let plan = |tag: &str| {
        json!({
            "title": "Patches",
            "starts_at": laravel::now().minus(1.minute()).timestamp(),
            "ends_at": "2099-01-01T00:00:00Z",
            "selector": { "tags": [tag], "environments": ["Production"] },
        })
    };
    app.freeze_second();
    let before = app
        .put(&url)
        .token(&token)
        .json(plan("acme"))
        .await
        .assert_created()
        .json();

    update!(acme { name: "Acme Corp" }).await?;
    app.travel(1.minute());
    let mut renamed = plan("acme corp");
    renamed["starts_at"] = before["starts_at"].clone();
    app.put(&url)
        .token(&token)
        .json(renamed.clone())
        .await
        .assert_ok()
        .assert_json_path("selector.tags", json!(["Acme Corp"]))
        .assert_json_path("updated_at", before["updated_at"].clone());
    assert!(maintenance::is_over(shop.id).await?);

    acme.delete().await?;
    let covered = maintenance::current().await?;
    assert!(!covered.covers(shop.id) && !covered.covers(blog.id));
    // What is read can be sent back, and then says that the tag is gone instead of dropping it.
    let shown = app.get(&url).token(&token).await.assert_ok().json();
    assert_eq!(shown["selector"]["tags"], json!(["acme"]));
    assert_eq!(shown["monitor_count"], 0);
    renamed["selector"] = shown["selector"].clone();
    app.put(&url)
        .token(&token)
        .json(renamed)
        .await
        .assert_unprocessable()
        .assert_invalid(&["selector.tags"]);

    Ok(())
}

#[laravel::test]
async fn every_screen_shows_what_a_selector_covers(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let token = token().await?;
    let acme = tag("acme").await?;
    let shop = tagged("Shop", &[&acme]).await?;
    let blog = tagged("Blog", &[]).await?;
    let service = service_with("Webshop", &shop).await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    page.monitors().attach([&shop, &blog]).await?;
    let window = start(&app, &token, json!({ "tags": ["acme"] })).await?;

    app.get("/")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("counts.maintenance", 1)
        .equals("counts.up", 1)
        .equals("maintenance.0.monitors", 1);
    for (monitor, covered) in [(&shop, true), (&blog, false)] {
        app.get(format!("/monitors/{}", monitor.id))
            .acting_as(&admin)
            .await
            .assert_inertia()
            .equals("monitor.maintenance", covered)
            .has_count("maintenance", usize::from(covered));
    }
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.maintenance", 1)
        .equals("status.maintenance.0.affects", json!(["Shop"]))
        .equals("status.monitors.0.maintenance", false)
        .equals("status.monitors.1.maintenance", true);
    let current = maintenance::current().await?;
    let overview = services::overview(&current).await?;
    assert_eq!(overview.reading(service.id).status, ServiceStatus::Maintenance);
    app.get("/maintenance")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("windows.0.covered", 1)
        .equals("windows.0.selector.tags.0.name", "acme")
        .equals("windows.0.selector.tags.0.is_deleted", false);
    app.get(format!("/maintenance/{}/edit", window.id))
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("window.selector.tags.0.name", "acme")
        .equals("labels.tags.0.name", "acme");

    // Of work that is over nobody knows what it covered, so no number is made up. The log still has it.
    app.travel(16.minutes());
    app.get("/maintenance?past=true")
        .acting_as(&admin)
        .await
        .assert_inertia()
        .equals("past.data.0.state", "past")
        .equals("past.data.0.covered", json!(null));
    app.assert_database_has(
        "log_entries",
        json!({ "event": "maintenance.started", "context": { "monitors": 1 } }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn admins_plan_with_a_selector_in_the_form(app: Application) -> laravel::Result<()> {
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let shop = tagged("Shop", &[&tag("acme").await?]).await?;
    let selector = json!({ "tags": ["acme"], "groups": null, "environments": null, "services": null });

    app.post("/maintenance/preview")
        .acting_as(&viewer)
        .json(json!({ "selector": selector }))
        .await
        .assert_forbidden();
    app.post("/maintenance/preview")
        .acting_as(&admin)
        .json(json!({ "selector": selector }))
        .await
        .assert_exact_json(json!({ "monitor_count": 1 }));
    app.post("/maintenance")
        .acting_as(&admin)
        .json(json!({
            "title": "Patches",
            "starts_at": laravel::now().minus(1.minute()).timestamp(),
            "ends_at": laravel::now().plus(1.hour()).timestamp(),
            "selector": selector,
        }))
        .await
        .assert_redirect_to("/maintenance");
    let window = MaintenanceWindow::query().first_or_fail().await?;
    assert!(coverage::of_one(&window).await?.covers(shop.id));

    Ok(())
}

#[laravel::test]
async fn a_site_that_is_down_after_a_deploy_alerts_as_usual(app: Application) -> laravel::Result<()> {
    let queue = queue::fake();
    let events = event::fake();
    let _http = client::fake().with("example.com/health", 503);
    app.freeze_second();
    let token = token().await?;
    let acme = tag("acme").await?;
    let mut shop = tagged("Shop", &[&acme]).await?;
    update!(shop {
        retries: 0,
        interval_seconds: 3600,
        next_check_at: laravel::now().plus(50.minutes())
    })
    .await?;
    let first = start(&app, &token, json!({ "tags": ["acme"] })).await?;
    let second = start(&app, &token, json!({ "tags": ["acme"] })).await?;
    let finish = async |window: &MaintenanceWindow| {
        app.post(format!("{WINDOWS}/{}/completion", window.id))
            .token(&token)
            .await
            .assert_ok();
    };

    // Between two rounds of the scheduler, and still under the other window.
    finish(&first).await;
    monitors::dispatch_due().await?;
    queue.assert_nothing_pushed();
    app.job(CheckMonitor { monitor_id: shop.id }).await.assert_succeeded();
    app.assert_database_count("check_results", 0).await;

    finish(&second).await;
    monitors::dispatch_due().await?;
    queue.assert_pushed_where::<CheckMonitor>(|job| job.monitor_id == shop.id);
    app.job(CheckMonitor { monitor_id: shop.id }).await.assert_succeeded();
    assert_eq!(Monitor::find_or_fail(shop.id).await?.status, MonitorStatus::Down);
    app.assert_database_count("incidents", 1).await;
    events.assert_dispatched_times::<MonitorStatusChanged>(1);

    Ok(())
}

#[laravel::test]
async fn a_crowd_that_comes_out_of_maintenance_is_checked_at_once_and_spread_after_that(
    app: Application,
) -> laravel::Result<()> {
    let queue = queue::fake();
    app.freeze_second();
    let token = token().await?;
    let acme = tag("acme").await?;
    for _ in 0..40 {
        let mut monitor = tagged("Site", &[&acme]).await?;
        update!(monitor {
            interval_seconds: 600,
            next_check_at: laravel::now().plus(9.minutes())
        })
        .await?;
    }
    start(&app, &token, json!({ "tags": ["acme"] })).await?;
    monitors::dispatch_due().await?;
    queue.assert_nothing_pushed();

    // Nobody ends it: the deploy broke off.
    app.travel(15.minutes());
    monitors::dispatch_due().await?;
    queue.assert_pushed_times::<CheckMonitor>(40);
    let mut next: Vec<_> = Monitor::query().pluck(Monitor::next_check_at).await?;
    next.sort();
    next.dedup();
    assert!(
        next.len() > 20,
        "the next checks of 40 monitors come at {} moments",
        next.len()
    );

    Ok(())
}

async fn push_monitor(tag: &Tag) -> laravel::Result<Monitor> {
    let monitor = create!(Monitor::factory().push() {
        status: MonitorStatus::Up,
        interval_seconds: 86_400,
        timeout_seconds: 600,
        expected_at: Some(laravel::now().plus(23.hours()).timestamp()),
        next_check_at: laravel::now().plus(23.hours()).plus(10.minutes()),
    })
    .await?;
    monitor.tags().attach(tag).await?;

    Ok(monitor)
}

#[laravel::test]
async fn deploys_do_not_put_off_the_moment_a_daily_job_is_missed(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_second();
    let token = token().await?;
    let acme = tag("acme").await?;
    let monitor = push_monitor(&acme).await?;
    let window = start(&app, &token, json!({ "tags": ["acme"] })).await?;
    monitors::dispatch_due().await?;
    assert!(Monitor::find_or_fail(monitor.id).await?.next_check_at <= laravel::now().timestamp());

    app.travel(5.minutes());
    app.post(format!("{WINDOWS}/{}/completion", window.id))
        .token(&token)
        .await
        .assert_ok();
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();
    let waiting = Monitor::find_or_fail(monitor.id).await?;
    assert_eq!(waiting.status, MonitorStatus::Up);
    assert_eq!(waiting.expected_at, monitor.expected_at);
    assert_eq!(waiting.next_check_at, monitor.next_check_at);

    app.travel(24.hours());
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Down);

    Ok(())
}

#[laravel::test]
async fn a_push_monitor_that_leaves_a_window_gets_time_to_report(app: Application) -> laravel::Result<()> {
    let _queue = queue::fake();
    app.freeze_second();
    let token = token().await?;
    let acme = tag("acme").await?;
    let untagged = push_monitor(&acme).await?;
    let mut missed = push_monitor(&acme).await?;
    // This one had to report during the work, when nobody listened.
    let soon = laravel::now().plus(1.minute()).timestamp();
    update!(missed {
        expected_at: Some(soon),
        next_check_at: soon + 10.minutes()
    })
    .await?;
    let window = start(&app, &token, json!({ "tags": ["acme"] })).await?;
    monitors::dispatch_due().await?;

    app.travel(12.minutes());
    untagged.tags().detach(&acme).await?;
    app.job(CheckMonitor {
        monitor_id: untagged.id,
    })
    .await
    .assert_succeeded();
    let waiting = Monitor::find_or_fail(untagged.id).await?;
    assert_eq!(waiting.status, MonitorStatus::Up);
    assert_eq!(waiting.next_check_at, untagged.next_check_at);

    app.delete(format!("{WINDOWS}/{}", window.id))
        .token(&token)
        .await
        .assert_no_content();
    app.job(CheckMonitor { monitor_id: missed.id }).await.assert_succeeded();
    let waiting = Monitor::find_or_fail(missed.id).await?;
    assert_eq!(waiting.status, MonitorStatus::Up);
    assert_eq!(
        waiting.next_check_at,
        laravel::now().plus(1.day()).plus(10.minutes()).timestamp()
    );

    app.travel(25.hours());
    app.job(CheckMonitor { monitor_id: missed.id }).await.assert_succeeded();
    assert_eq!(Monitor::find_or_fail(missed.id).await?.status, MonitorStatus::Down);

    Ok(())
}
