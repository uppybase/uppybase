use app::models::{Monitor, MonitorStatus, StatusPage, User};
use laravel::model::create;
use laravel::testing::prelude::*;

const DOMAIN: &str = "status.acme.test";

async fn acme_page() -> laravel::Result<StatusPage> {
    let page = create!(StatusPage::factory() { name: "Acme status", slug: "acme", custom_domain: DOMAIN }).await?;
    let monitor = create!(Monitor::factory() { name: "API", status: MonitorStatus::Up }).await?;
    page.monitors().attach(&monitor).await?;

    Ok(page)
}

fn behind_a_proxy() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "https://uptime.example.com")
        .with_env("TRUSTED_PROXIES", "10.0.0.0/8")
        .create()
}

#[laravel::test]
async fn a_custom_domain_serves_its_page_at_the_root(app: Application) -> laravel::Result<()> {
    acme_page().await?;

    let response = app.get("/").header("host", DOMAIN).await;

    response
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("status/Show")
        .url("/")
        .equals("page.name", "Acme status")
        .equals("status.monitors.0.name", "API")
        .reload_only(&["status"])
        .await
        .equals("status.overall", "operational");

    Ok(())
}

#[laravel::test]
async fn nothing_of_the_admin_app_is_reachable_on_a_custom_domain(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let page = acme_page().await?;
    create!(StatusPage::factory() { slug: "other" }).await?;

    for path in [
        "/login",
        "/setup",
        "/settings",
        "/status-pages",
        &format!("/status-pages/{}/edit", page.id),
        "/monitors/create",
        "/status/acme",
        "/status/other",
        "/status/acme/feed.xml",
        "/api/v1/monitors",
        "/nope",
        "/nope/feed.xml",
    ] {
        app.get(path)
            .header("host", DOMAIN)
            .acting_as(&user)
            .await
            .assert_not_found();
    }

    app.post("/").header("host", DOMAIN).await.assert_not_found();
    // Next to the paths of a subscription, and the right paths with the wrong method.
    for path in [
        "/subscribers",
        "/subscription",
        "/subscription/",
        "/subscription/token/confirmation",
        "/subscription/token/other",
        "/subscription/token/cancellation/more",
        "/x/subscription/token",
    ] {
        app.get(path).header("host", DOMAIN).await.assert_not_found();
    }
    for path in [
        "/feed.xml",
        "/subscription/token",
        "/subscribers/1",
        "/login",
        "/status/acme/subscribers",
    ] {
        app.post(path).header("host", DOMAIN).await.assert_not_found();
    }
    app.delete("/subscription/token")
        .header("host", DOMAIN)
        .await
        .assert_not_found();
    app.post("/logout")
        .header("host", DOMAIN)
        .acting_as(&user)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn assets_and_the_health_check_work_on_a_custom_domain(app: Application) -> laravel::Result<()> {
    acme_page().await?;

    app.get("/favicon.svg").header("host", DOMAIN).await.assert_ok();
    app.get("/up").header("host", DOMAIN).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_main_hosts_session_is_not_used_on_a_custom_domain(app: Application) -> laravel::Result<()> {
    let user = create!(User::factory() { password: "password" }).await?;
    acme_page().await?;

    let login = app
        .post("/login")
        .form([("email", user.email.as_str()), ("password", "password")])
        .await;
    login.assert_redirect_to("/");

    app.get("/")
        .header("host", DOMAIN)
        .with_cookies_from(&login)
        .await
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("status/Show")
        .equals("auth.user", serde_json::Value::Null);
    app.get("/settings")
        .header("host", DOMAIN)
        .with_cookies_from(&login)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn an_unpublished_pages_domain_serves_nothing(app: Application) -> laravel::Result<()> {
    create!(StatusPage::factory().unpublished() { custom_domain: DOMAIN }).await?;

    app.get("/").header("host", DOMAIN).await.assert_not_found();
    app.get("/login").header("host", DOMAIN).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn domain_changes_take_effect_at_once(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let page = acme_page().await?;
    app.get("/").header("host", DOMAIN).await.assert_ok();

    app.put(format!("/status-pages/{}", page.id))
        .acting_as(&user)
        .json(json!({ "name": "Acme", "slug": "acme", "published": true, "custom_domain": "status.acme.example" }))
        .await
        .assert_redirect_to("/status-pages");

    app.get("/").header("host", DOMAIN).await.assert_status(400);
    app.get("/")
        .header("host", "status.acme.example")
        .await
        .assert_inertia()
        .component("status/Show");

    page.delete().await?;

    app.get("/")
        .header("host", "status.acme.example")
        .await
        .assert_status(400);

    Ok(())
}

#[laravel::test]
async fn the_main_host_keeps_its_status_page_address(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    acme_page().await?;

    app.get("/status/acme")
        .await
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_inertia()
        .component("status/Show")
        .url("/status/acme");
    app.get("/")
        .acting_as(&user)
        .await
        .assert_inertia()
        .component("dashboard/Show");

    Ok(())
}

#[laravel::test(app = behind_a_proxy)]
async fn only_the_apps_own_hosts_and_custom_domains_are_answered(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;
    acme_page().await?;
    create!(StatusPage::factory().unpublished() { custom_domain: "draft.acme.test" }).await?;

    app.get("/")
        .header("host", "uptime.example.com")
        .await
        .assert_redirect_to("/login");
    app.get("/login")
        .header("host", "eu.uptime.example.com")
        .await
        .assert_ok();
    app.get("/")
        .header("host", DOMAIN)
        .await
        .assert_inertia()
        .component("status/Show");

    for host in ["evil.test", "example.com", "uptime.example.com.evil.test"] {
        app.get("/login").header("host", host).await.assert_status(400);
    }
    app.get("/favicon.svg")
        .header("host", "evil.test")
        .await
        .assert_status(400);
    app.get("/").header("host", "draft.acme.test").await.assert_not_found();

    Ok(())
}

#[laravel::test(app = behind_a_proxy)]
async fn a_forwarded_host_counts_only_from_a_trusted_proxy(app: Application) -> laravel::Result<()> {
    acme_page().await?;

    app.get("/")
        .header("host", "uptime.example.com")
        .header("x-forwarded-host", DOMAIN)
        .with_ip([10, 0, 0, 1])
        .await
        .assert_inertia()
        .component("status/Show");

    app.get("/")
        .header("host", "uptime.example.com")
        .header("x-forwarded-host", DOMAIN)
        .with_ip([203, 0, 113, 7])
        .await
        .assert_redirect_to("/login");

    app.get("/")
        .header("host", "uptime.example.com")
        .header("x-forwarded-host", "evil.test")
        .with_ip([10, 0, 0, 1])
        .await
        .assert_status(400);

    Ok(())
}

#[laravel::test]
async fn a_custom_domain_is_saved_lowercased(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let app_host = app::http::middleware::host_of(&laravel::config().app.url);

    app.get("/status-pages/create")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("app_host", app_host)
        .equals("page.custom_domain", "");

    app.post("/status-pages")
        .acting_as(&user)
        .json(json!({ "name": "Acme", "slug": "acme", "custom_domain": "Status.Acme.COM" }))
        .await
        .assert_redirect_to("/status-pages");

    let page = StatusPage::query().first_or_fail().await?;
    assert_eq!(page.custom_domain.as_deref(), Some("status.acme.com"));

    app.get("/status-pages")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("pages.0.custom_domain", "status.acme.com");

    app.put(format!("/status-pages/{}", page.id))
        .acting_as(&user)
        .json(json!({ "name": "Acme", "slug": "acme", "custom_domain": "" }))
        .await
        .assert_redirect_to("/status-pages");
    assert_eq!(StatusPage::find_or_fail(page.id).await?.custom_domain, None);

    Ok(())
}

#[laravel::test]
async fn invalid_taken_or_own_domains_are_rejected(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let page = acme_page().await?;
    let app_host = app::http::middleware::host_of(&laravel::config().app.url);

    for domain in [
        "https://status.example.com",
        "status.example.com/path",
        "status.example.com:8443",
        "localhost",
        "203.0.113.7",
        "-status.example.com",
        "status..example.com",
        "status example.com",
        DOMAIN,
        &app_host,
    ] {
        app.post("/status-pages")
            .acting_as(&user)
            .json(json!({ "name": "A", "slug": "a", "custom_domain": domain }))
            .await
            .assert_invalid(&["custom_domain"]);
    }

    app.assert_database_count("status_pages", 1).await;

    app.put(format!("/status-pages/{}", page.id))
        .acting_as(&user)
        .json(json!({ "name": "Acme", "slug": "acme", "custom_domain": DOMAIN }))
        .await
        .assert_redirect_to("/status-pages");

    Ok(())
}

#[laravel::test]
async fn an_unknown_host_is_told_which_address_to_use(app: Application) {
    let response = app.get("/login").header("host", "10.0.0.5").await;

    response.assert_status(400);
    response.assert_see("is set up for");
    response.assert_see("not for 10.0.0.5");
    response.assert_see("set APP_URL");
}

#[laravel::test]
async fn heartbeats_are_accepted_on_any_host(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();

    app.post(format!("/api/push/{token}"))
        .header("host", "10.0.0.5")
        .await
        .assert_ok();
    app.get("/api/v1/monitors")
        .header("host", "10.0.0.5")
        .await
        .assert_status(400);

    Ok(())
}

#[laravel::test]
async fn a_custom_domain_serves_the_badges_of_its_page(app: Application) -> laravel::Result<()> {
    let page = acme_page().await?;
    let monitor = page.monitors().query().first_or_fail().await?;

    app.get("/badge.svg")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_header("content-type", "image/svg+xml; charset=utf-8")
        .assert_see("status: operational");
    app.get(format!("/monitors/{}/badge.svg", monitor.id))
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_see("API: up");
    app.get("/status/acme/badge.svg")
        .header("host", DOMAIN)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_custom_domain_serves_the_feed_of_its_page(app: Application) -> laravel::Result<()> {
    acme_page().await?;

    app.get("/feed.xml")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_header_missing("set-cookie")
        .assert_see("<link>https://status.acme.test</link>")
        .assert_dont_see("/status/acme");
    app.post("/feed.xml").header("host", DOMAIN).await.assert_not_found();

    Ok(())
}
