use app::jobs::CheckMonitor;
use app::models::{CheckResult, Monitor, MonitorStatus, Probe, User};
use laravel::http::client::{self, HttpFake};
use laravel::testing::prelude::*;

fn registries() -> HttpFake {
    client::fake().with(
        "data.iana.org/rdap/dns.json",
        json!({
            "services": [
                [["com", "net"], ["https://rdap.registry.test/com/v1/"]],
                [["nl"], ["https://rdap.registry.test/nl/"]],
            ],
        }),
    )
}

fn registration(expires_in_days: i64) -> serde_json::Value {
    json!({
        "events": [
            { "eventAction": "registration", "eventDate": "1995-08-14T04:00:00Z" },
            { "eventAction": "expiration", "eventDate": laravel::now().plus(expires_in_days.days()).timestamp() },
        ],
    })
}

async fn monitor(domain: &str) -> laravel::Result<Monitor> {
    Monitor::factory()
        .probing(Probe::Domain {
            domain: domain.into(),
            min_days_remaining: 30,
        })
        .create()
        .await
}

async fn check(app: &Application, monitor: &Monitor) -> laravel::Result<(MonitorStatus, Option<String>)> {
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();

    let result = monitor
        .check_results()
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .first_or_fail()
        .await?;

    Ok((Monitor::find_or_fail(monitor.id).await?.status, result.message))
}

#[laravel::test]
async fn a_domain_registered_long_enough_is_up(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let http = registries().with("rdap.registry.test/com/v1/domain/acme.com", registration(200));

    let (status, message) = check(&app, &monitor("Acme.com").await?).await?;

    assert_eq!(status, MonitorStatus::Up);
    assert_eq!(message.as_deref(), Some("Domain registered for 200 more days"));
    http.assert_sent(|request| request.has_header("accept", "application/rdap+json"));

    Ok(())
}

#[laravel::test]
async fn a_domain_about_to_expire_or_already_expired_is_down(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let _http = registries()
        .with("rdap.registry.test/com/v1/domain/soon.com", registration(12))
        .with("rdap.registry.test/com/v1/domain/gone.com", registration(-3));

    assert_eq!(
        check(&app, &monitor("soon.com").await?).await?,
        (MonitorStatus::Down, Some("Domain expires in 12 days".into()))
    );
    assert_eq!(
        check(&app, &monitor("gone.com").await?).await?,
        (MonitorStatus::Down, Some("Domain expired 3 days ago".into()))
    );

    Ok(())
}

#[laravel::test]
async fn the_registry_is_asked_once_however_often_the_monitor_checks(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let http = registries().with("rdap.registry.test/com/v1/domain/acme.com", registration(200));
    let monitor = monitor("acme.com").await?;

    check(&app, &monitor).await?;
    app.travel(1.hour());
    check(&app, &monitor).await?;
    http.assert_sent_count(2);

    app.travel(6.hours());
    check(&app, &monitor).await?;
    http.assert_sent_count(3);

    Ok(())
}

#[laravel::test]
async fn a_domain_whose_expiry_cannot_be_looked_up_says_why(app: Application) -> laravel::Result<()> {
    let _http = registries()
        .with("rdap.registry.test/nl/domain/acme.nl", json!({ "events": [] }))
        .with("rdap.registry.test/com/v1/domain/www.acme.com", 404)
        .with("rdap.registry.test/com/v1/domain/busy.com", 429);

    for (domain, expected) in [
        ("acme.nl", "The .nl registry does not publish expiry dates"),
        (
            "acme.io",
            "The .io registry has no RDAP service, so its expiry dates cannot be looked up",
        ),
        (
            "www.acme.com",
            "www.acme.com is not registered at the .com registry. Enter the registered domain, such as example.com",
        ),
        ("busy.com", "The .com registry answered 429 Too Many Requests"),
    ] {
        assert_eq!(
            check(&app, &monitor(domain).await?).await?,
            (MonitorStatus::Down, Some(expected.into())),
            "{domain}"
        );
    }

    Ok(())
}

#[laravel::test]
async fn a_domain_monitor_is_created_from_the_form_and_prefilled(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let form = |host: &str| {
        json!({
            "name": "Domain",
            "kind": "domain",
            "host": host,
            "min_days_remaining": 45,
            "interval_seconds": 3600,
            "timeout_seconds": 20,
        })
    };

    for host in ["https://acme.com", "acme", "acme.com/pricing"] {
        app.post("/monitors")
            .acting_as(&user)
            .json(form(host))
            .await
            .assert_invalid(&["host"]);
    }

    app.post("/monitors")
        .acting_as(&user)
        .json(form("Acme.com"))
        .await
        .assert_redirect_to("/monitors");

    let monitor = Monitor::query().first_or_fail().await?;
    assert_eq!(
        *monitor.probe,
        Probe::Domain {
            domain: "acme.com".into(),
            min_days_remaining: 45,
        }
    );

    app.get(format!("/monitors/{}/edit", monitor.id))
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitor.kind", "domain")
        .equals("monitor.host", "acme.com")
        .equals("monitor.min_days_remaining", 45);
    app.get("/monitors")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("monitors.0.target", "acme.com");

    Ok(())
}
