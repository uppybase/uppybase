use app::actions::takeover::{self, Kind, Link, Progress};
use app::actions::{installation, moves, relay};
use app::models::{CheckResult, InstallationRole, LogEntry, Monitor, MonitorStatus, PageSubscriber, StatusPage, User};
use app::support::move_channel::{self, Keys};
use laravel::http::client::{self, HttpFake};
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::storage;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// The other server of the move, at an address that needs no DNS.
const OTHER: &str = "http://192.0.2.10:8000";

fn postgres_tools() -> ProcessFake {
    process::fake()
        .with("pg_dump --version", "pg_dump (PostgreSQL) 99.1\n")
        .with("pg_dump *", "PGDMP everything\n")
        .with("pg_restore --version", "pg_restore (PostgreSQL) 99.1\n")
        .with("pg_restore *", "")
}

async fn signed(app: &Application, route: &str, code: &str, body: Vec<u8>) -> TestResponse {
    let path = format!("/api/move/{route}");
    let keys = Keys::from_code(code).expect("the test signs with a real code");
    let moment = laravel::now().timestamp().as_second();
    let nonce = laravel::str::Uuid::new_v4().to_string();
    let signature = keys.sign("POST", &path, moment, &nonce, &body);

    app.post(&path)
        .header("x-move-time", moment.to_string())
        .header("x-move-nonce", nonce)
        .header("x-move-signature", signature)
        .body(body)
        .await
}

fn opened(response: &TestResponse, code: &str) -> Value {
    let answer = Keys::from_code(code)
        .unwrap()
        .open(response.bytes())
        .expect("the answer opens with the code");

    serde_json::from_slice(&answer).expect("the answer is JSON")
}

/// Makes this server the one that was left: its move is done and the other server works at [`OTHER`].
async fn left(app: &Application) -> laravel::Result<String> {
    let admin = User::factory().create().await?;
    let (_, code) = moves::prepare(&admin).await?.expect("a move can be prepared");

    signed(app, "manifest", &code, b"{}".to_vec()).await.assert_ok();
    signed(app, "handover", &code, b"{}".to_vec()).await.assert_ok();
    signed(
        app,
        "completion",
        &code,
        json!({ "address": OTHER }).to_string().into_bytes(),
    )
    .await
    .assert_ok();
    assert_eq!(installation::role().await?, InstallationRole::Retired);

    Ok(code)
}

/// Makes this server the one that took over from [`OTHER`].
async fn arrived() -> laravel::Result<String> {
    let code = move_channel::new_code();
    let keys = Keys::from_code(&code).unwrap();
    let sealed = |answer: Value| client::response().body(keys.seal(answer.to_string().as_bytes()));
    let _other = client::fake()
        .with(
            "192.0.2.10:8000/api/move/manifest",
            sealed(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "postgres": 14,
                "database_bytes": 4096,
                "address": OTHER,
                "settings": {},
                "domains": [],
                "caller": "203.0.113.9",
            })),
        )
        .with(
            "192.0.2.10:8000/api/move/handover",
            client::response().body(keys.seal(b"PGDMP the last")),
        )
        .with(
            "192.0.2.10:8000/api/move/completion",
            sealed(json!({ "status": "completed" })),
        );

    let (link, _) = takeover::connect(OTHER, &code, false).await?;
    takeover::take_over(
        &link,
        Some("https://new.example.com".into()),
        Progress::begin(Kind::Takeover).await?,
    )
    .await?;

    Ok(code)
}

fn asked(http: &HttpFake, part: &str) -> usize {
    http.sent()
        .iter()
        .filter(|request| request.url().contains(part))
        .count()
}

#[laravel::test]
async fn a_heartbeat_that_reaches_the_old_server_is_passed_on_sealed(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    let code = left(&app).await?;
    let keys = Keys::from_code(&code).unwrap();
    let http = client::fake().with(
        "192.0.2.10:8000/api/move/heartbeat",
        client::response().body(keys.seal(br#"{"found":true}"#)),
    );

    app.get(format!("/api/push/{token}")).await.assert_ok();

    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].header("x-move-signature").is_some());
    // The token is in neither the address nor readable in the body.
    assert!(!sent[0].url().contains(&token));
    assert!(!String::from_utf8_lossy(sent[0].body()).contains(&token));
    assert_eq!(
        serde_json::from_slice::<Value>(&keys.open(sent[0].body()).unwrap())?["token"],
        token.as_str()
    );
    // Nothing is recorded here: this server no longer does the work.
    assert_eq!(CheckResult::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_failure_that_reaches_the_old_server_is_passed_on_as_a_failure(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    let code = left(&app).await?;
    let keys = Keys::from_code(&code).unwrap();
    let http = client::fake().with(
        "192.0.2.10:8000/api/move/heartbeat",
        client::response().body(keys.seal(br#"{"found":true}"#)),
    );

    app.post(format!("/api/push/{token}/3?msg=Disk%20full&ping=12"))
        .body("no space left on device")
        .await
        .assert_ok();
    app.get(format!("/api/push/{token}/start")).await.assert_ok();
    app.get(format!("/api/push/{token}/filed")).await.assert_not_found();

    let sent: Vec<Value> = http
        .sent()
        .iter()
        .map(|sent| serde_json::from_slice(&keys.open(sent.body()).unwrap()).unwrap())
        .collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[0],
        json!({
            "token": token,
            "signal": "failed",
            "exit_code": 3,
            "message": "Disk full",
            "took_ms": 12,
            "output": "no space left on device",
        })
    );
    assert_eq!(sent[1]["signal"], "started");
    assert_eq!(CheckResult::query().count().await?, 0);

    Ok(())
}

#[laravel::test]
async fn a_failure_that_was_passed_on_counts_as_one(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    let code = arrived().await?;
    let keys = Keys::from_code(&code).unwrap();

    // A server that knows no signals sends just the token, for a job that succeeded.
    for (heartbeat, found, status) in [
        (json!({ "token": token }), true, MonitorStatus::Up),
        (
            json!({ "token": token, "signal": "failed", "exit_code": 3, "output": "no space" }),
            true,
            MonitorStatus::Down,
        ),
        // One that takes everything after the address for the token must hear that it does not exist.
        (json!({ "token": format!("{token}/0") }), false, MonitorStatus::Down),
    ] {
        let response = signed(&app, "heartbeat", &code, keys.seal(heartbeat.to_string().as_bytes())).await;
        response.assert_ok();
        assert_eq!(opened(&response, &code)["found"], found);
        assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, status);
    }
    app.assert_database_has(
        "check_results",
        json!({ "message": "Reported a failure (exit code 3)", "response": "no space" }),
    )
    .await;

    Ok(())
}

#[laravel::test]
async fn a_heartbeat_that_cannot_be_passed_on_fails_where_its_sender_sees_it(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    let code = left(&app).await?;
    let keys = Keys::from_code(&code).unwrap();

    {
        let _down = client::fake().with("192.0.2.10:8000/*", client::failed_connection());
        app.post(format!("/api/push/{token}")).await.assert_status(503);
    }
    {
        // An answer that was not sealed with the pairing code is no answer.
        let _stranger = client::fake().with("192.0.2.10:8000/*", r#"{"found":true}"#);
        app.post(format!("/api/push/{token}")).await.assert_status(503);
    }
    {
        let _unknown = client::fake().with(
            "192.0.2.10:8000/*",
            client::response().body(keys.seal(br#"{"found":false}"#)),
        );
        app.post(format!("/api/push/{token}")).await.assert_not_found();
    }

    Ok(())
}

#[laravel::test]
async fn status_pages_come_from_the_new_server_and_are_kept_for_a_moment(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let page = create!(StatusPage::factory() {
        published: true,
        custom_domain: Some("status.acme.test".to_owned()),
    })
    .await?;
    StatusPage::forget_custom_domains().await?;
    left(&app).await?;
    let http = client::fake().with(
        "192.0.2.10:8000/status/*",
        client::response()
            .header("content-type", "text/html; charset=utf-8")
            .body("<html>as the new server shows it</html>"),
    );
    let path = format!("/status/{}", page.slug);

    for _ in 0..2 {
        let response = app.get(&path).await;
        response.assert_ok();
        assert_eq!(response.bytes().as_ref(), b"<html>as the new server shows it</html>");
    }
    assert_eq!(asked(&http, &path), 1);

    // On its own domain the page is the same one, asked for under the address the new server knows.
    let response = app.get("/").header("host", "status.acme.test").await;
    response.assert_ok();
    assert_eq!(response.bytes().as_ref(), b"<html>as the new server shows it</html>");
    assert_eq!(asked(&http, "192.0.2.10:8000/status/"), 1);

    app.get(format!("{path}/badge.svg")).await.assert_ok();
    assert_eq!(asked(&http, "badge.svg"), 1);
    app.get(format!("{path}/feed.xml")).await.assert_ok();
    assert_eq!(asked(&http, "feed.xml"), 1);

    // A subscription changes with every button someone presses, so it is asked for each time.
    for _ in 0..2 {
        app.get(format!("{path}/subscription/token")).await.assert_ok();
    }
    assert_eq!(asked(&http, "subscription"), 2);
    // What a visitor changes is not passed on.
    app.post(format!("{path}/subscribers"))
        .json(json!({ "email": "ann@example.com" }))
        .await
        .assert_status(503);

    Ok(())
}

/// The scheme of `APP_URL` is in the addresses the app gives, whatever the developer's own `.env` says.
fn on_plain_http() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "http://uptime.example.com")
        .create()
}

#[laravel::test(app = on_plain_http)]
async fn a_page_on_its_own_domain_is_asked_for_by_its_slug_and_keeps_its_address(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    const DOMAIN: &str = "status.acme.test";
    let _tools = postgres_tools();
    create!(StatusPage::factory() { slug: "acme", published: true, custom_domain: DOMAIN }).await?;
    StatusPage::forget_custom_domains().await?;
    left(&app).await?;
    let page = |url: &str| {
        json!({
            "component": "status/Show",
            "props": { "page": { "name": "</script> as the new server shows it", "url": "/status/acme" } },
            "url": url,
            "version": "1",
        })
    };
    let html = |url: &str| {
        let page = page(url).to_string().replace('/', "\\/").replace('<', "\\u003c");
        client::response()
            .header("content-type", "text/html; charset=utf-8")
            .body(format!(
                r#"<html><script data-page="app" type="application/json">{page}</script><div id="app"></div></html>"#
            ))
    };
    let http = client::fake()
        .with("192.0.2.10:8000/status/acme", html("/status/acme"))
        .with(
            "192.0.2.10:8000/status/acme?range=week",
            html("/status/acme?range=week"),
        )
        .with("192.0.2.10:8000/status/acme/*", "<svg>badge</svg>");

    // The browser takes over the URL in the page, and `/status/acme` does not exist on this domain.
    for path in ["/", "/?range=week"] {
        app.get(path)
            .header("host", DOMAIN)
            .await
            .assert_ok()
            .assert_inertia()
            .component("status/Show")
            .url(path)
            .equals("page.name", "</script> as the new server shows it")
            .equals("page.url", "/status/acme");
    }
    app.get("/status/acme")
        .await
        .assert_ok()
        .assert_inertia()
        .url("/status/acme");
    app.get("/badge.svg")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_see("<svg>badge</svg>");

    let urls: Vec<String> = http.sent().iter().map(|request| request.url().to_string()).collect();
    assert_eq!(
        urls,
        [
            "http://192.0.2.10:8000/status/acme",
            "http://192.0.2.10:8000/status/acme?range=week",
            "http://192.0.2.10:8000/status/acme/badge.svg",
        ]
    );

    // The refresh every open page does by itself, first answered with data and then by a newer version.
    {
        let _data = client::fake().with(
            "192.0.2.10:8000/status/acme",
            client::response()
                .header("content-type", "application/json")
                .header("x-inertia", "true")
                .body(page("/status/acme").to_string()),
        );
        let response = app
            .get("/")
            .header("host", DOMAIN)
            .header("x-inertia", "true")
            .header("x-inertia-version", "1")
            .await;
        response.assert_ok().assert_header("x-inertia", "true");
        assert_eq!(serde_json::from_slice::<Value>(response.bytes())?, page("/"));
    }
    let _newer = client::fake().with("192.0.2.10:8000/status/acme", 409);
    app.get("/")
        .header("host", DOMAIN)
        .header("x-inertia", "true")
        .header("x-inertia-version", "0")
        .await
        .assert_status(409)
        .assert_header("x-inertia-location", "http://status.acme.test/");

    Ok(())
}

#[laravel::test]
async fn only_the_page_itself_is_passed_on_from_its_own_domain(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    create!(StatusPage::factory() { slug: "acme", published: true, custom_domain: "status.acme.test" }).await?;
    StatusPage::forget_custom_domains().await?;
    left(&app).await?;
    let http = client::fake().with("192.0.2.10:8000/*", "<html>something else</html>");

    // Dots would be resolved on the way to the new server, and lead out of the page.
    for path in [
        "/login",
        "/status/acme",
        "/status/other",
        "/../other/badge.svg",
        "/%2e%2E/other/badge.svg",
        "/.%2e/../login/badge.svg",
    ] {
        app.get(path)
            .header("host", "status.acme.test")
            .await
            .assert_not_found();
    }
    app.get("/status/acme/%2e%2e/%2e%2e/login").await.assert_not_found();
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn following_a_page_on_its_own_domain_reads_from_the_new_server_and_changes_nothing(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    const DOMAIN: &str = "status.acme.test";
    let _tools = postgres_tools();
    let page = create!(StatusPage::factory() {
        slug: "acme",
        published: true,
        subscriptions_enabled: true,
        custom_domain: DOMAIN,
    })
    .await?;
    StatusPage::forget_custom_domains().await?;
    let subscriber = create!(PageSubscriber::factory().unconfirmed() { status_page_id: page.id }).await?;
    let token = &subscriber.token;
    left(&app).await?;
    let subscription = json!({
        "component": "status/Subscription",
        "props": {},
        "url": format!("/status/acme/subscription/{token}/cancellation"),
        "version": "1",
    });
    let http = client::fake()
        .with(
            "192.0.2.10:8000/status/acme/feed.xml",
            client::response()
                .header("content-type", "application/rss+xml; charset=utf-8")
                .body("<rss>news</rss>"),
        )
        .with(
            "192.0.2.10:8000/status/acme/subscription/*",
            format!(r#"<script data-page="app" type="application/json">{subscription}</script>"#),
        );

    app.get("/feed.xml")
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_header("content-type", "application/rss+xml; charset=utf-8")
        .assert_see("<rss>news</rss>");
    // The buttons post to where the page says it is, so that has to be an address this domain answers.
    app.get(format!("/subscription/{token}/cancellation"))
        .header("host", DOMAIN)
        .await
        .assert_ok()
        .assert_header("cache-control", "no-store")
        .assert_header("referrer-policy", "no-referrer")
        .assert_header("x-robots-tag", "noindex")
        .assert_inertia()
        .url(&format!("/subscription/{token}/cancellation"));
    assert_eq!(http.sent().len(), 2);

    // A yes from this server would be lost, as the other one holds the list.
    for path in [
        "/subscribers".to_owned(),
        format!("/subscription/{token}/confirmation"),
        format!("/subscription/{token}/cancellation"),
    ] {
        app.post(path)
            .header("host", DOMAIN)
            .json(json!({ "email": "ann@example.com" }))
            .await
            .assert_status(503);
    }
    assert_eq!(http.sent().len(), 2);
    assert_eq!(PageSubscriber::query().count().await?, 1);
    assert!(PageSubscriber::query().first_or_fail().await?.confirmed_at.is_none());

    Ok(())
}

#[laravel::test]
async fn a_status_page_the_new_server_cannot_give_says_so(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let page = create!(StatusPage::factory() { published: true }).await?;
    left(&app).await?;
    let _down = client::fake().with("192.0.2.10:8000/*", client::failed_connection());

    app.get(format!("/status/{}", page.slug)).await.assert_status(503);

    Ok(())
}

#[laravel::test]
async fn the_rest_api_of_a_server_that_was_left_says_the_installation_moved(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    left(&app).await?;
    let http = client::fake();

    let response = app.get("/api/v1/monitors").await;
    response.assert_status(503);

    assert!(String::from_utf8_lossy(response.bytes()).contains("moved to another server"));
    http.assert_nothing_sent();
    // The interface stays, so the way back can be found.
    app.get("/login").await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_server_retired_by_hand_passes_nothing_on(app: Application) -> laravel::Result<()> {
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    installation::retire(None).await?;
    let http = client::fake();

    assert!(relay::destination().await?.is_none());
    app.post(format!("/api/push/{token}")).await.assert_ok();
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn the_new_server_records_a_heartbeat_only_from_the_server_it_took_over_from(
    app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    let code = arrived().await?;
    let keys = Keys::from_code(&code).unwrap();
    let heartbeat = |token: &str| keys.seal(json!({ "token": token }).to_string().as_bytes());

    // Signed with another code, and not signed at all.
    signed(&app, "heartbeat", &move_channel::new_code(), heartbeat(&token))
        .await
        .assert_not_found();
    app.post("/api/move/heartbeat")
        .body(heartbeat(&token))
        .await
        .assert_not_found();
    assert_eq!(CheckResult::query().count().await?, 0);

    let response = signed(&app, "heartbeat", &code, heartbeat(&token)).await;
    response.assert_ok();
    assert_eq!(opened(&response, &code)["found"], true);
    assert_eq!(Monitor::find_or_fail(monitor.id).await?.status, MonitorStatus::Up);

    let response = signed(&app, "heartbeat", &code, heartbeat("no-such-token")).await;
    response.assert_ok();
    assert_eq!(opened(&response, &code)["found"], false);

    Ok(())
}

#[laravel::test]
async fn each_server_says_which_one_it_is_to_whoever_holds_the_code(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();

    // Without a finished move there is nothing to say.
    signed(&app, "arrival", &move_channel::new_code(), b"{}".to_vec())
        .await
        .assert_not_found();

    let code = arrived().await?;
    let response = signed(&app, "arrival", &code, b"{}".to_vec()).await;
    response.assert_ok();
    assert_eq!(opened(&response, &code)["role"], "active");
    // The servers find each other on any name, so the name is not checked for these.
    let path = "/api/move/arrival";
    let keys = Keys::from_code(&code).unwrap();
    let moment = laravel::now().timestamp().as_second();
    app.post(path)
        .header("host", "status.old-name.test")
        .header("x-move-time", moment.to_string())
        .header("x-move-nonce", "another-name")
        .header(
            "x-move-signature",
            keys.sign("POST", path, moment, "another-name", b"{}"),
        )
        .body("{}")
        .await
        .assert_ok();

    Ok(())
}

#[laravel::test]
async fn the_names_of_the_installation_show_which_server_answers(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let code = arrived().await?;
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;
    let keys = Keys::from_code(&code).unwrap();
    let _other = client::fake().with(
        "192.0.2.10:8000/api/move/arrival",
        client::response().body(keys.seal(br#"{"role":"retired"}"#)),
    );

    app.post("/settings/move/arrivals")
        .acting_as(&viewer)
        .await
        .assert_forbidden();
    app.post("/settings/move/arrivals")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("names.0.name", "192.0.2.10")
        .assert_json_path("names.0.is_status_page", false)
        .assert_json_path("names.0.answers", "there");

    // Once the move is closed there is no other server left to ask about.
    relay::close_here().await?;
    app.post("/settings/move/arrivals")
        .acting_as(&admin)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn closing_the_move_on_the_old_server_ends_the_passing_on(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().push().create().await?;
    let token = monitor.push_token.clone().unwrap();
    left(&app).await?;
    let http = client::fake().with("192.0.2.10:8000/*", client::failed_connection());

    app.get("/settings/move")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/Move")
        .equals("server_move.status", "completed")
        .equals("took_over_from", json!(null));
    assert!(relay::destination().await?.is_some());

    app.post("/settings/move/closure")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/move");

    // The other server was told, and not being able to reach it did not stop the closing.
    assert_eq!(asked(&http, "/api/move/closure"), 1);
    assert!(relay::destination().await?.is_none());
    assert!(
        LogEntry::query()
            .filter(LogEntry::event.eq("move.closed"))
            .exists()
            .await?
    );
    app.post(format!("/api/push/{token}")).await.assert_ok();
    assert_eq!(asked(&http, "/api/move/heartbeat"), 0);
    app.post("/settings/move/closure")
        .acting_as(&admin)
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn the_other_server_closing_the_move_closes_it_here_too(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let code = arrived().await?;
    assert!(Link::arrived().await?.is_some());

    signed(&app, "closure", &code, b"{}".to_vec()).await.assert_ok();

    assert!(Link::arrived().await?.is_none());
    signed(&app, "arrival", &code, b"{}".to_vec()).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn passing_on_ends_by_itself_after_thirty_days(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    left(&app).await?;
    let http = client::fake();

    app.travel(29.days());
    assert!(relay::destination().await?.is_some());

    app.travel(2.days());
    assert!(relay::destination().await?.is_none());
    http.assert_nothing_sent();
    assert!(
        LogEntry::query()
            .filter(LogEntry::event.eq("move.closed"))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test]
async fn the_old_server_tries_the_address_it_will_pass_things_on_to(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let admin = User::factory().create().await?;
    let (_, code) = moves::prepare(&admin).await?.expect("a move can be prepared");
    let keys = Keys::from_code(&code).unwrap();
    let says = |role: &str| client::response().body(keys.seal(json!({ "role": role }).to_string().as_bytes()));
    let _http = client::fake()
        .with("192.0.2.10:8000/api/move/arrival", says("standby"))
        // An address that leads back to this server: it works, so it is not the one that waits.
        .with("192.0.2.20:8000/api/move/arrival", says("active"))
        .with("192.0.2.30:8000/api/move/arrival", 404);
    signed(&app, "manifest", &code, b"{}".to_vec()).await.assert_ok();

    for (address, reached) in [
        (OTHER, true),
        ("http://192.0.2.20:8000", false),
        ("http://192.0.2.30:8000", false),
        ("192.0.2.10:8000", false),
    ] {
        let body = json!({ "address": address }).to_string().into_bytes();
        let response = signed(&app, "reach", &code, body).await;

        response.assert_ok();
        assert_eq!(opened(&response, &code)["reached"], reached, "{address}");
    }

    signed(&app, "reach", &move_channel::new_code(), b"{}".to_vec())
        .await
        .assert_not_found();

    Ok(())
}

/// Pairs this server with [`OTHER`], which answers `reached` when asked to try an address.
async fn paired(reached: bool) -> laravel::Result<(Link, HttpFake)> {
    let code = move_channel::new_code();
    let keys = Keys::from_code(&code).unwrap();
    let sealed = |answer: Value| client::response().body(keys.seal(answer.to_string().as_bytes()));
    let http = client::fake()
        .with(
            "192.0.2.10:8000/api/move/manifest",
            sealed(json!({
                "version": env!("CARGO_PKG_VERSION"),
                "postgres": 14,
                "database_bytes": 4096,
                "address": OTHER,
                "settings": {},
                "domains": [],
                "caller": "203.0.113.9",
            })),
        )
        .with("192.0.2.10:8000/api/move/reach", sealed(json!({ "reached": reached })));
    let (link, _) = takeover::connect(OTHER, &code, false).await?;

    Ok((link, http))
}

#[laravel::test]
async fn nothing_is_taken_over_while_the_old_server_cannot_reach_this_one(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let (_, http) = paired(false).await?;
    let admin = User::factory().create().await?;

    app.post("/settings/move/takeover")
        .json(json!({ "address": "http://localhost:8000" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["address"]);
    app.post("/settings/move/takeover")
        .json(json!({ "address": "new.example.com" }))
        .acting_as(&admin)
        .await
        .assert_invalid(&["address"]);

    http.assert_sent(|request| {
        request.url().ends_with("/api/move/reach") && request.data()["address"] == "http://localhost:8000"
    });
    assert_eq!(asked(&http, "handover"), 0);
    assert!(Link::current().await?.is_some());
    assert!(takeover::Progress::current().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn an_address_the_old_server_reaches_is_the_one_it_is_given(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let (link, _http) = paired(true).await?;

    assert_eq!(
        takeover::ensure_reached_at(&link, " http://203.0.113.9:8000/ ").await?,
        "http://203.0.113.9:8000"
    );

    Ok(())
}

#[laravel::test]
async fn a_server_that_was_left_takes_nothing_that_is_passed_on(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();
    let monitor = Monitor::factory().push().create().await?;
    let code = left(&app).await?;
    let keys = Keys::from_code(&code).unwrap();
    let http = client::fake();

    // What an address that leads back here would bring: its own heartbeat, and its own page request.
    let heartbeat = keys.seal(json!({ "token": monitor.push_token }).to_string().as_bytes());
    signed(&app, "heartbeat", &code, heartbeat).await.assert_not_found();
    assert_eq!(CheckResult::query().count().await?, 0);

    app.get("/status/no-such-page")
        .header(relay::PASSED_ON, "1")
        .await
        .assert_not_found();
    http.assert_nothing_sent();

    Ok(())
}

#[laravel::test]
async fn the_new_server_answers_on_the_address_it_took_over_on(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _tools = postgres_tools();

    app.get("/login")
        .header("host", "new.example.com")
        .await
        .assert_status(400);

    arrived().await?;
    User::factory().create().await?;

    app.get("/login").header("host", "new.example.com").await.assert_ok();
    app.get("/login")
        .header("host", "other.example.com")
        .await
        .assert_status(400);

    Ok(())
}

#[laravel::test]
async fn a_mail_webhook_that_reaches_the_old_server_is_passed_on_as_it_came(app: Application) -> laravel::Result<()> {
    let _process = postgres_tools();
    left(&app).await?;
    let send = async || {
        app.post("/webhooks/mail/shipmail")
            .header("x-shipmail-timestamp", "1700000000")
            .header("x-shipmail-signature", "abc123")
            .body(r#"{"event_type":  "message.sent"}"#)
            .await
    };

    let http = client::fake().with("*", client::response().status(200));
    send().await.assert_ok();
    http.assert_sent(|request| {
        request.url() == format!("{OTHER}/webhooks/mail/shipmail")
            && request.body() == br#"{"event_type":  "message.sent"}"#
            && request.header("x-shipmail-signature") == Some("abc123")
            && request.header("x-move-passed-on") == Some("1")
    });

    // The provider keeps it and tries again.
    let _http = client::fake().with("*", client::failed_connection());
    send().await.assert_status(503);

    Ok(())
}
