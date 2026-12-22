use app::models::{CheckResult, Incident, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, StatusPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn a_published_page_is_public_and_hides_internals(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { name: "Acme status", slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let web = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Down }).await?;
    let hidden = create!(Monitor::factory() { name: "Internal" }).await?;
    page.monitors().attach([&api, &web]).await?;

    create!(CheckResult::factory() { monitor: &api }).await?;
    create!(CheckResult::factory() { monitor: &web, up: false }).await?;
    create!(CheckResult::factory() { monitor: &hidden }).await?;
    create!(Incident {
        monitor: &web,
        cause: "Unexpected status 503",
        started_at: laravel::now().minus(1.hour()),
    })
    .await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .component("status/Show")
        .equals("page.name", "Acme status")
        .equals("status.overall", "partial_outage")
        .has_count("status.monitors", 2)
        .equals("status.monitors.0.name", "API")
        .equals("status.monitors.0.uptime", 1.0)
        .has_count("status.monitors.0.buckets", 90)
        .equals("status.monitors.1.status", "down")
        .missing("status.monitors.0.target")
        .missing("status.monitors.0.id")
        .has_count("status.incidents", 1)
        .equals("status.incidents.0.name", "Website")
        .missing("status.incidents.0.cause");
    response
        .assert_dont_see("Internal")
        .assert_dont_see("Unexpected status")
        .assert_dont_see("example.com");

    Ok(())
}

#[laravel::test]
async fn grouped_monitors_are_listed_under_their_group_without_environments(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let shop = create!(MonitorGroup::factory() { name: "Shop" }).await?;
    let billing = create!(MonitorGroup::factory() { name: "billing" }).await?;
    let staging = create!(MonitorEnvironment::factory() { name: "Staging" }).await?;
    let checkout = create!(Monitor::factory() {
        name: "Checkout",
        group_id: Some(shop.id),
        environment_id: Some(staging.id),
    })
    .await?;
    let invoices = create!(Monitor::factory() { name: "Invoices", group_id: Some(billing.id) }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    page.monitors().attach([&checkout, &invoices, &api]).await?;

    let response = app.get("/status/acme").await;

    response
        .assert_inertia()
        .has_count("status.monitors", 3)
        .equals("status.monitors.0.name", "Invoices")
        .equals("status.monitors.0.group", "billing")
        .equals("status.monitors.1.name", "Checkout")
        .equals("status.monitors.1.group", "Shop")
        .equals("status.monitors.2.name", "API")
        .equals("status.monitors.2.group", json!(null))
        .missing("status.monitors.1.environment");
    response.assert_dont_see("Staging");

    Ok(())
}

#[laravel::test]
async fn a_page_without_groups_lists_its_monitors_by_name(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "plain" }).await?;
    let web = create!(Monitor::factory() { name: "Website" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    page.monitors().attach([&web, &api]).await?;

    app.get("/status/plain")
        .await
        .assert_inertia()
        .equals("status.monitors.0.name", "API")
        .equals("status.monitors.0.group", json!(null))
        .equals("status.monitors.1.name", "Website")
        .equals("status.monitors.1.group", json!(null));

    Ok(())
}

#[laravel::test]
async fn unpublished_and_unknown_pages_are_not_found(app: Application) -> laravel::Result<()> {
    create!(StatusPage::factory().unpublished() { slug: "draft" }).await?;

    app.get("/status/draft").await.assert_not_found();
    app.get("/status/nope").await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn the_overall_status_follows_the_monitors(app: Application) -> laravel::Result<()> {
    let cases = [
        ("all-up", vec![MonitorStatus::Up, MonitorStatus::Up], "operational"),
        (
            "all-down",
            vec![MonitorStatus::Down, MonitorStatus::Down],
            "major_outage",
        ),
        ("new", vec![MonitorStatus::Pending], "unknown"),
        ("empty", vec![], "unknown"),
    ];

    for (slug, statuses, overall) in cases {
        let page = create!(StatusPage::factory() { slug }).await?;

        for status in statuses {
            let monitor = create!(Monitor::factory() { status }).await?;
            page.monitors().attach(&monitor).await?;
        }

        app.get(format!("/status/{slug}"))
            .await
            .assert_inertia()
            .equals("status.overall", overall);
    }

    Ok(())
}

#[laravel::test]
async fn guests_cannot_manage_status_pages(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    app.get("/status-pages").await.assert_redirect_to("/login");

    Ok(())
}

#[laravel::test]
async fn a_status_page_can_be_created_with_monitors(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let monitor = create!(Monitor::factory() { status: MonitorStatus::Down }).await?;

    app.post("/status-pages")
        .acting_as(&user)
        .json(json!({
            "name": "Acme status",
            "slug": "Acme",
            "description": "Live status of Acme services.",
            "published": true,
            "monitor_ids": [monitor.id, "01a23667-f4a3-79b4-9c4d-36eaba60ccf6"],
        }))
        .await
        .assert_redirect_to("/status-pages");

    let page = StatusPage::query().first_or_fail().await?;
    assert_eq!(page.slug, "acme");
    assert!(page.published);
    assert_eq!(page.monitors().get().await?.len(), 1);

    app.get("/status-pages")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("status-pages/Index")
        .equals("pages.0.slug", "acme")
        .equals("pages.0.monitors_count", 1)
        .equals("pages.0.overall", "major_outage");

    Ok(())
}

#[laravel::test]
async fn invalid_or_taken_addresses_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    create!(StatusPage::factory() { slug: "taken" }).await?;

    for slug in ["taken", "has spaces", "-leading", ""] {
        app.post("/status-pages")
            .acting_as(&user)
            .json(json!({ "name": "A", "slug": slug }))
            .await
            .assert_invalid(&["slug"]);
    }

    app.assert_database_count("status_pages", 1).await;

    Ok(())
}

#[laravel::test]
async fn a_status_page_can_be_updated_and_deleted(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let first = Monitor::factory().create().await?;
    let second = Monitor::factory().create().await?;
    page.monitors().attach(&first).await?;
    let url = format!("/status-pages/{}", page.id);

    app.get(format!("{url}/edit"))
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("status-pages/Edit")
        .equals("page.slug", "acme")
        .has_count("page.monitor_ids", 1)
        .has_count("monitors", 2);

    app.put(&url)
        .acting_as(&user)
        .json(json!({ "name": "Renamed", "slug": "acme", "published": false, "monitor_ids": [second.id] }))
        .await
        .assert_redirect_to("/status-pages");

    let page = StatusPage::find_or_fail(page.id).await?;
    assert_eq!(page.name, "Renamed");
    assert!(!page.published);
    assert_eq!(page.monitors().get().await?[0].id, second.id);

    app.delete(&url)
        .acting_as(&user)
        .await
        .assert_redirect_to("/status-pages");
    app.assert_database_count("status_pages", 0).await;
    app.assert_database_count("monitors", 2).await;

    Ok(())
}

#[laravel::test]
async fn the_logo_theme_and_footer_are_saved_and_shown_to_visitors(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/status-pages")
        .acting_as(&user)
        .json(json!({
            "name": "Acme status",
            "slug": "acme",
            "published": true,
            "logo_url": "https://cdn.acme.test/logo.svg",
            "theme": "light",
            "footer_text": "Questions? Mail support@acme.test",
        }))
        .await
        .assert_redirect_to("/status-pages");

    let page = StatusPage::query().first_or_fail().await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .equals("page.logo_url", "https://cdn.acme.test/logo.svg")
        .equals("page.theme", "light")
        .equals("page.footer_text", "Questions? Mail support@acme.test");

    app.get(format!("/status-pages/{}/edit", page.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("page.theme", "light")
        .equals("page.logo_url", "https://cdn.acme.test/logo.svg")
        .equals(
            "badges.page",
            format!("{}/status/acme/badge.svg", laravel::config().app.url),
        );

    app.post("/status-pages")
        .acting_as(&user)
        .json(json!({ "name": "Other", "slug": "other", "logo_url": "http://cdn.acme.test/logo.svg" }))
        .await
        .assert_invalid(&["logo_url"]);

    Ok(())
}

#[laravel::test]
async fn monitors_are_listed_in_the_order_they_were_placed(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let shop = create!(MonitorGroup::factory() { name: "Shop" }).await?;
    let billing = create!(MonitorGroup::factory() { name: "Billing" }).await?;
    let api = create!(Monitor::factory() { name: "API" }).await?;
    let checkout = create!(Monitor::factory() { name: "Checkout", group_id: Some(shop.id) }).await?;
    let cart = create!(Monitor::factory() { name: "Cart", group_id: Some(shop.id) }).await?;
    let invoices = create!(Monitor::factory() { name: "Invoices", group_id: Some(billing.id) }).await?;

    app.post("/status-pages")
        .acting_as(&user)
        .json(json!({
            "name": "Acme status",
            "slug": "acme",
            "published": true,
            "monitor_ids": [checkout.id, api.id, invoices.id, cart.id, checkout.id],
        }))
        .await
        .assert_redirect_to("/status-pages");

    // A group stays together in the place of its first monitor, and monitors outside any group come last...
    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.monitors", 4)
        .equals("status.monitors.0.name", "Checkout")
        .equals("status.monitors.1.name", "Cart")
        .equals("status.monitors.2.name", "Invoices")
        .equals("status.monitors.3.name", "API");

    let page = StatusPage::query().first_or_fail().await?;

    app.get(format!("/status-pages/{}/edit", page.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("page.monitor_ids", json!([checkout.id, cart.id, invoices.id, api.id]))
        .equals("badges.monitors.0.name", "Checkout");

    Ok(())
}

#[laravel::test]
async fn a_published_page_has_a_badge_of_its_overall_status(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let web = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Down }).await?;
    page.monitors().attach([&api, &web]).await?;
    create!(StatusPage::factory().unpublished() { slug: "draft" }).await?;

    app.get("/status/acme/badge.svg")
        .await
        .assert_ok()
        .assert_header("content-type", "image/svg+xml; charset=utf-8")
        .assert_header("cache-control", "public, max-age=60")
        .assert_header_missing("set-cookie")
        .assert_see("status: partial outage");

    app.get("/status/acme/badge.svg?label=Acme%20%3Cb%3E")
        .await
        .assert_ok()
        .assert_see("Acme &lt;b&gt;: partial outage");

    app.get("/status/draft/badge.svg").await.assert_not_found();
    app.get("/status/unknown/badge.svg").await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn only_monitors_on_the_page_have_a_badge(app: Application) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    let web = create!(Monitor::factory() { name: "Website", status: MonitorStatus::Down }).await?;
    let paused = create!(Monitor::factory().paused() { name: "Batch", status: MonitorStatus::Up }).await?;
    let hidden = create!(Monitor::factory() { name: "Internal", status: MonitorStatus::Up }).await?;
    page.monitors().attach([&api, &web, &paused]).await?;

    for (monitor, expected) in [(&api, "API: up"), (&web, "Website: down"), (&paused, "Batch: paused")] {
        app.get(format!("/status/acme/monitors/{}/badge.svg", monitor.id))
            .await
            .assert_ok()
            .assert_header("content-type", "image/svg+xml; charset=utf-8")
            .assert_see(expected);
    }

    app.get(format!("/status/acme/monitors/{}/badge.svg?label=uptime", api.id))
        .await
        .assert_see("uptime: up");
    app.get(format!("/status/acme/monitors/{}/badge.svg", hidden.id))
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn an_incident_that_is_not_about_one_monitor_stays_off_the_page_and_out_of_its_uptime(
    app: Application,
) -> laravel::Result<()> {
    let page = create!(StatusPage::factory() { slug: "acme" }).await?;
    let api = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    page.monitors().attach(&api).await?;
    create!(CheckResult::factory() { monitor: &api }).await?;
    create!(Incident {
        started_at: laravel::now().minus(1.hour())
    })
    .await?;

    app.get("/status/acme")
        .await
        .assert_inertia()
        .has_count("status.incidents", 0)
        .equals("status.monitors.0.uptime", 1.0);

    Ok(())
}
