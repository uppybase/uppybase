use std::time::Duration;

use app::actions::installation;
use app::actions::takeover::{self, Failure, Kind, Link, Progress, Step};
use app::models::{InstallationRole, LogEntry, MailProvider, MailWebhook, Monitor, Probe, User};
use app::support::move_channel::{self, Keys};
use laravel::http::client::{self, HttpFake};
use laravel::model::create;
use laravel::process::{self, ProcessFake};
use laravel::storage;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const OLD: &str = "https://old.example.com";

fn manifest(version: &str) -> Value {
    json!({
        "version": version,
        "postgres": 14,
        "database_bytes": 4096,
        "address": OLD,
        "settings": { "MAIL_MAILER": "smtp" },
        "domains": [],
        "caller": "203.0.113.9",
    })
}

/// The server that is being left, answering as it would to whoever signs with `code`.
fn old_server(code: &str, version: &str, secrets: Value) -> HttpFake {
    let keys = Keys::from_code(code).expect("the test pairs with a real code");
    let sealed = |answer: &Value| client::response().body(keys.seal(answer.to_string().as_bytes()));

    client::fake()
        .with("old.example.com/api/move/manifest", sealed(&manifest(version)))
        .with(
            "old.example.com/api/move/key",
            sealed(&json!({ "key": "base64:the-old-key" })),
        )
        .with("old.example.com/api/move/secrets", sealed(&secrets))
        .with(
            "old.example.com/api/move/dump",
            client::response().body(keys.seal(b"PGDMP a copy")),
        )
        .with(
            "old.example.com/api/move/handover",
            client::response().body(keys.seal(b"PGDMP the last")),
        )
        .with(
            "old.example.com/api/move/completion",
            sealed(&json!({ "status": "completed" })),
        )
        .with(
            "old.example.com/api/move/cancellation",
            sealed(&json!({ "status": "cancelled" })),
        )
}

fn working_pg_restore() -> ProcessFake {
    process::fake()
        .with("pg_restore --version", "pg_restore (PostgreSQL) 99.1\n")
        .with("pg_restore *", "")
}

fn asked(http: &HttpFake, route: &str) -> bool {
    http.sent()
        .iter()
        .any(|request| request.url().ends_with(&format!("/api/move/{route}")))
}

/// Why pairing with the other server was refused.
async fn refusal(from: &str, code: &str) -> Failure {
    match takeover::connect(from, code, true).await {
        Ok(_) => panic!("pairing was expected to be refused"),
        Err(error) => error
            .downcast_ref::<Failure>()
            .cloned()
            .expect("a refusal in words for the person moving"),
    }
}

fn no_secrets() -> Value {
    json!({ "monitors": [], "notification_channels": [], "mail_settings": [], "backup_settings": [], "users": [] })
}

#[laravel::test]
async fn pairing_checks_the_address_the_code_and_that_this_server_is_empty(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let code = move_channel::new_code();
    let _http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets());

    assert_eq!(refusal("ftp://old.example.com", &code).await, Failure::BadAddress);
    assert_eq!(refusal(OLD, "not a code").await, Failure::NotACode);
    assert!(Link::current().await?.is_none());

    let (link, manifest) = takeover::connect(&format!("{OLD}/"), &code, true).await?;
    assert_eq!(link.from, OLD);
    assert_eq!(manifest.caller, "203.0.113.9");
    assert!(Link::current().await?.is_some());

    // The code is not kept where it can be read.
    let stored = String::from_utf8_lossy(&storage::get("move/link.json").await?).into_owned();
    assert!(!stored.contains(&code));

    User::factory().create().await?;
    assert_eq!(refusal(OLD, &code).await, Failure::InUse);

    Ok(())
}

#[laravel::test]
async fn a_server_on_another_version_is_refused_before_anything_is_copied(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let code = move_channel::new_code();
    let http = old_server(&code, "0.0.1", no_secrets());

    let failure = refusal(OLD, &code).await;

    assert!(failure.to_string().contains("0.0.1"), "{failure}");
    assert!(!asked(&http, "dump"));
    assert!(Link::current().await?.is_none());

    Ok(())
}

#[laravel::test]
async fn an_answer_sealed_with_another_code_is_refused(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _http = old_server(&move_channel::new_code(), env!("CARGO_PKG_VERSION"), no_secrets());

    assert_eq!(refusal(OLD, &move_channel::new_code()).await, Failure::Tampered);

    Ok(())
}

#[laravel::test]
async fn a_code_the_other_server_does_not_know_is_explained(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _http = client::fake().with("old.example.com/*", 404);

    assert_eq!(refusal(OLD, &move_channel::new_code()).await, Failure::Refused);

    Ok(())
}

#[laravel::test]
async fn a_copy_leaves_this_server_on_standby_with_the_secrets_sealed_with_its_own_key(
    _app: Application,
) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _processes = working_pg_restore();
    let kept = Monitor::factory().create().await?;
    let gone = Monitor::factory().create().await?;
    let webhook = create!(MailWebhook {
        provider: MailProvider::Shipmail,
        secret: "whsec_old".to_owned()
    })
    .await?;
    let probe = json!({ "type": "tcp", "host": "db.internal", "port": 5432 });
    let code = move_channel::new_code();
    let http = old_server(
        &code,
        env!("CARGO_PKG_VERSION"),
        json!({
            "monitors": [{ "id": kept.id, "probe": probe }],
            "notification_channels": [],
            "mail_settings": [],
            "mail_webhooks": [{ "id": webhook.id, "secret": "whsec_moved" }],
            "backup_settings": [],
            "users": [],
        }),
    );

    let (link, _) = takeover::connect(OLD, &code, true).await?;
    takeover::copy(&link, Progress::begin(Kind::Copy).await?).await?;

    assert_eq!(installation::role().await?, InstallationRole::Standby);
    assert!(!installation::is_held().await?);
    assert!(asked(&http, "dump") && asked(&http, "secrets") && !asked(&http, "key"));

    // What the other server sent is what this server reads, with its own key.
    let monitor = Monitor::find_or_fail(kept.id).await?;
    assert_eq!(
        serde_json::to_value(&*monitor.probe)?,
        serde_json::to_value(serde_json::from_value::<Probe>(probe)?)?
    );
    assert_eq!(&*MailWebhook::find_or_fail(webhook.id).await?.secret, "whsec_moved");
    // A row the other server no longer had cannot be read here, so it is not kept.
    assert!(Monitor::find(gone.id).await?.is_none());

    let progress = Progress::current().await?.expect("the copy wrote where it stands");
    assert_eq!(
        (progress.kind, progress.step, progress.error),
        (Kind::Copy, Step::Done, None)
    );
    assert!(progress.received_bytes > 0);
    assert!(storage::missing("move/incoming.dump").await?);
    assert!(
        LogEntry::query()
            .filter(LogEntry::event.eq("move.copied"))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test]
async fn a_server_that_takes_the_key_over_asks_for_no_secrets(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _processes = working_pg_restore();
    let monitor = Monitor::factory().create().await?;
    let code = move_channel::new_code();
    let http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets());

    let (link, _) = takeover::connect(OLD, &code, false).await?;
    takeover::copy(&link, Progress::begin(Kind::Copy).await?).await?;

    assert!(!asked(&http, "secrets"));
    assert!(Monitor::find(monitor.id).await?.is_some());

    Ok(())
}

#[laravel::test]
async fn taking_over_starts_the_work_here_and_tells_the_other_server(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _processes = working_pg_restore();
    let code = move_channel::new_code();
    let http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets());
    let (link, _) = takeover::connect(OLD, &code, false).await?;

    takeover::take_over(
        &link,
        Some("https://new.example.com".into()),
        Progress::begin(Kind::Takeover).await?,
    )
    .await?;

    assert_eq!(installation::role().await?, InstallationRole::Active);
    assert!(asked(&http, "handover") && !asked(&http, "dump") && !asked(&http, "cancellation"));
    http.assert_sent(|request| {
        request.url().ends_with("/api/move/completion") && request.data()["address"] == "https://new.example.com"
    });
    assert!(Link::current().await?.is_none());
    assert_eq!(
        Progress::current().await?.map(|progress| progress.step),
        Some(Step::Done)
    );
    assert!(
        LogEntry::query()
            .filter(LogEntry::event.eq("move.taken_over"))
            .exists()
            .await?
    );

    Ok(())
}

#[laravel::test]
async fn a_takeover_that_fails_puts_the_other_server_back_to_work(_app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _processes = process::fake()
        .with("pg_restore --version", "pg_restore (PostgreSQL) 99.1\n")
        .with(
            "pg_restore *",
            process::result()
                .error_output("pg_restore: error: out of disk\n")
                .exit_code(1),
        );
    let code = move_channel::new_code();
    let http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets());
    let (link, _) = takeover::connect(OLD, &code, false).await?;

    let failed = takeover::take_over(&link, None, Progress::begin(Kind::Takeover).await?).await;

    assert!(failed.is_err());
    assert!(asked(&http, "cancellation") && !asked(&http, "completion"));
    // Half a database may be in place, so this server stays quiet whatever its rows say.
    assert!(!installation::is_active().await?);
    assert!(
        Progress::current()
            .await?
            .is_some_and(|progress| progress.error.is_some())
    );
    assert!(Link::current().await?.is_some());

    Ok(())
}

#[laravel::test]
async fn a_server_that_is_held_does_nothing_and_says_so(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let admin = User::factory().create().await?;

    installation::hold().await?;

    assert_eq!(installation::role().await?, InstallationRole::Standby);
    assert!(!installation::is_active().await?);
    app.get("/monitors").acting_as(&admin).await.assert_status(503);
    app.get("/up").await.assert_ok();
    app.get("/api/move/progress").await.assert_ok();

    // Activating by hand is the way out when a copy died half way.
    assert!(installation::activate().await?);
    assert!(installation::is_active().await?);
    app.get("/monitors").acting_as(&admin).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn progress_is_readable_without_signing_in(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;

    app.get("/api/move/progress")
        .await
        .assert_ok()
        .assert_json_path("progress", json!(null))
        .assert_json_path("running", false);

    Progress::begin(Kind::Takeover).await?;

    app.get("/api/move/progress")
        .await
        .assert_ok()
        .assert_json_path("progress.kind", "takeover")
        .assert_json_path("progress.step", "connecting")
        .assert_json_path("running", true);

    Ok(())
}

/// The copy that setup starts runs beside the test, and until it ends every page answers 503.
async fn wait_for_the_copy() -> laravel::Result<()> {
    for _ in 0..500 {
        if !Progress::current().await?.is_some_and(|progress| progress.is_running()) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    panic!("the copy did not end within ten seconds")
}

#[laravel::test]
async fn setup_offers_a_move_only_while_the_installation_is_empty(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let _processes = working_pg_restore();
    let code = move_channel::new_code();
    let _http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets());

    app.post("/setup/move")
        .json(json!({ "address": OLD, "code": "not a code" }))
        .await
        .assert_invalid(&["code"]);
    app.post("/setup/move")
        .json(json!({ "address": "old.example.com", "code": code }))
        .await
        .assert_invalid(&["address"]);
    assert!(Link::current().await?.is_none());

    app.post("/setup/move")
        .json(json!({ "address": OLD, "code": code }))
        .await
        .assert_ok()
        .assert_json_path("started", true);
    let link = Link::current().await?.expect("the pairing is remembered");
    assert!(link.keeps_own_key);
    wait_for_the_copy().await?;

    User::factory().create().await?;
    installation::activate().await?;
    app.post("/setup/move")
        .json(json!({ "address": OLD, "code": code }))
        .await
        .assert_status(409);

    Ok(())
}

#[laravel::test]
async fn only_an_admin_of_a_copy_takes_over_copies_again_or_rehearses(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let admin = User::factory().create().await?;
    let viewer = User::factory().viewer().create().await?;

    for route in ["takeover", "copy", "rehearsal"] {
        let path = format!("/settings/move/{route}");

        app.post(&path).acting_as(&viewer).await.assert_forbidden();
        // This server copies from nobody, so there is nothing to take over or rehearse.
        app.post(&path).acting_as(&admin).await.assert_not_found();
    }

    Ok(())
}

#[laravel::test]
async fn a_rehearsal_checks_from_here_and_records_nothing(app: Application) -> laravel::Result<()> {
    let _disk = storage::fake("local")?;
    let code = move_channel::new_code();
    let _http = old_server(&code, env!("CARGO_PKG_VERSION"), no_secrets()).with("*", 503);
    takeover::connect(OLD, &code, false).await?;
    // A server that holds a copy has the other server's people and still remembers where it copies from.
    let admin = User::factory().create().await?;
    let monitor = Monitor::factory().create().await?;
    installation::stand_by().await?;

    app.post("/settings/move/rehearsal")
        .acting_as(&admin)
        .await
        .assert_ok()
        .assert_json_path("monitors.0.id", json!(monitor.id))
        .assert_json_path("monitors.0.works_here", false);

    assert_eq!(app::models::CheckResult::query().count().await?, 0);
    assert_eq!(installation::role().await?, InstallationRole::Standby);

    Ok(())
}
