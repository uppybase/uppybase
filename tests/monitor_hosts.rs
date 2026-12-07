//! Saving a monitor looks its host up. The tests that need a real DNS answer are ignored by default;
//! run them with `cargo test -- --ignored`.

use app::models::{HttpProbe, Monitor, Probe, User};
use laravel::model::create;
use laravel::testing::prelude::*;

fn verifying_hosts() -> Application {
    app::testing::configure()
        .with_env("VERIFY_MONITOR_HOSTS", "true")
        .create()
}

fn http_form(url: &str) -> serde_json::Value {
    json!({
        "name": "API",
        "kind": "http",
        "interval_seconds": 60,
        "timeout_seconds": 10,
        "retries": 2,
        "url": url,
    })
}

#[laravel::test(app = verifying_hosts)]
async fn an_address_is_saved_without_a_lookup(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    for url in ["http://192.0.2.10:8080/health", "http://[2001:db8::1]/health"] {
        app.post("/monitors")
            .acting_as(&user)
            .json(http_form(url))
            .await
            .assert_redirect_to("/monitors");
    }

    app.post("/monitors")
        .acting_as(&user)
        .json(json!({
            "name": "Database",
            "kind": "tcp",
            "interval_seconds": 60,
            "timeout_seconds": 10,
            "retries": 0,
            "host": "192.0.2.10",
            "port": 5432,
        }))
        .await
        .assert_redirect_to("/monitors");

    app.assert_database_count("monitors", 3).await;

    Ok(())
}

#[laravel::test(app = verifying_hosts)]
#[ignore = "requires network access"]
async fn a_host_that_does_not_exist_is_refused(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&user)
        .json(http_form("https://does-not-exist.invalid/health"))
        .await
        .assert_invalid(&["url"]);

    app.post("/monitors")
        .acting_as(&user)
        .json(json!({
            "name": "Ping",
            "kind": "ping",
            "interval_seconds": 60,
            "timeout_seconds": 10,
            "retries": 0,
            "host": "does-not-exist.invalid",
        }))
        .await
        .assert_invalid(&["host"]);

    app.assert_database_count("monitors", 0).await;

    Ok(())
}

#[laravel::test(app = verifying_hosts)]
#[ignore = "requires network access"]
async fn a_host_that_exists_is_saved(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    app.post("/monitors")
        .acting_as(&user)
        .json(http_form("https://example.com/health"))
        .await
        .assert_redirect_to("/monitors");

    Ok(())
}

#[laravel::test(app = verifying_hosts)]
#[ignore = "requires network access"]
async fn a_monitor_keeps_a_host_that_stopped_existing(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let url = "https://does-not-exist.invalid/health";
    let monitor = create!(Monitor::factory() {
        probe: Probe::Http(HttpProbe { url: url.into(), ..Default::default() }),
    })
    .await?;

    let mut form = http_form(url);
    form["name"] = json!("Renamed");

    app.put(format!("/monitors/{}", monitor.id))
        .acting_as(&user)
        .json(form)
        .await
        .assert_redirect_to("/monitors");

    assert_eq!(Monitor::query().first_or_fail().await?.name, "Renamed");

    Ok(())
}
