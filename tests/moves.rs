use std::collections::BTreeSet;

use app::actions::moves::{self, Refused, SECRET_COLUMNS};
use app::actions::{installation, monitors};
use app::jobs::CheckMonitor;
use app::models::{CheckResult, InstallationRole, LogEntry, Monitor, MoveStatus, ServerMove, User};
use app::support::move_channel::{ChannelError, Keys};
use laravel::http::client;
use laravel::process::{self, ProcessFake};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

const DUMP: &str = "PGDMP the whole database\n";

fn working_pg_dump() -> ProcessFake {
    process::fake()
        .with(
            "pg_dump --version",
            "pg_dump (PostgreSQL) 99.1 (Debian 99.1-1.pgdg13+1)\n",
        )
        .with("pg_dump *", DUMP)
}

async fn logged(event: &str) -> laravel::Result<bool> {
    LogEntry::query().filter(LogEntry::event.eq(event)).exists().await
}

async fn prepared() -> laravel::Result<String> {
    let user = User::factory().create().await?;
    let (_, code) = moves::prepare(&user)
        .await?
        .expect("nothing stands in the way of a move");

    Ok(code)
}

async fn current() -> laravel::Result<ServerMove> {
    ServerMove::query().first_or_fail().await
}

/// A request as the new server sends it: signed with `code`, at `moment`, under `nonce`.
async fn call_at(app: &Application, route: &str, code: &str, moment: i64, nonce: &str, body: &str) -> TestResponse {
    let path = format!("/api/move/{route}");
    let keys = Keys::from_code(code).expect("the test signs with a real code");
    let signature = keys.sign("POST", &path, moment, nonce, body.as_bytes());

    app.post(&path)
        .header("content-type", "application/json")
        .header("x-move-time", moment.to_string())
        .header("x-move-nonce", nonce)
        .header("x-move-signature", signature)
        .body(body.to_owned())
        .await
}

async fn call(app: &Application, route: &str, code: &str) -> TestResponse {
    call_with(app, route, code, "{}").await
}

async fn call_with(app: &Application, route: &str, code: &str, body: &str) -> TestResponse {
    let nonce = laravel::str::Uuid::new_v4().to_string();

    call_at(app, route, code, laravel::now().timestamp().as_second(), &nonce, body).await
}

fn opened(response: &TestResponse, code: &str) -> Value {
    let keys = Keys::from_code(code).unwrap();
    let answer = keys.open(response.bytes()).expect("the answer opens with the code");

    serde_json::from_slice(&answer).expect("the answer is JSON")
}

#[laravel::test]
async fn one_move_can_be_prepared_at_a_time_and_only_on_the_active_server(_app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    let (server_move, code) = moves::prepare(&user).await?.unwrap();
    assert_eq!(server_move.status, MoveStatus::Waiting);
    assert!(Keys::from_code(&code).is_some());
    assert!(logged("move.prepared").await?);
    assert_eq!(moves::prepare(&user).await?.unwrap_err(), Refused::AlreadyOpen);

    moves::cancel(server_move).await?;
    installation::stand_by().await?;
    assert_eq!(moves::prepare(&user).await?.unwrap_err(), Refused::NotActive);

    Ok(())
}

#[laravel::test]
async fn the_code_is_stored_encrypted_and_goes_when_the_move_ends(_app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let stored = laravel::db::query!("SELECT code FROM server_moves").select().await?;
    let stored: String = stored[0].try_get("code")?;
    assert!(!stored.contains(&code));

    moves::cancel(current().await?).await?;

    let server_move = current().await?;
    assert_eq!(server_move.status, MoveStatus::Cancelled);
    assert!(server_move.code.is_none());
    assert!(server_move.ended_at.is_some());

    Ok(())
}

#[laravel::test]
async fn a_signed_manifest_connects_the_new_server(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;

    let response = call(&app, "manifest", &code).await;
    response.assert_ok();
    let manifest = opened(&response, &code);

    assert_eq!(manifest["version"], env!("CARGO_PKG_VERSION"));
    assert!(manifest["postgres"].as_i64().unwrap() >= 14);
    assert!(manifest["database_bytes"].as_i64().unwrap() > 0);
    assert!(manifest["settings"].is_object());
    assert!(manifest["settings"].get("APP_KEY").is_none());
    assert!(manifest["settings"].get("DATABASE_URL").is_none());

    let server_move = current().await?;
    assert_eq!(server_move.status, MoveStatus::Connected);
    assert!(server_move.peer_address.is_some());
    assert!(logged("move.connected").await?);

    Ok(())
}

#[laravel::test]
async fn an_answer_cannot_be_read_without_the_code(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let response = call(&app, "key", &code).await;
    let key = laravel::config().app.key.clone().expect("tests run with a key");

    assert!(!String::from_utf8_lossy(response.bytes()).contains(&key));
    assert_eq!(opened(&response, &code)["key"], key);
    assert!(logged("move.key_sent").await?);

    let other = Keys::from_code(&app::support::move_channel::new_code()).unwrap();
    assert_eq!(other.open(response.bytes()), Err(ChannelError::Tampered));

    Ok(())
}

#[laravel::test]
async fn nothing_answers_without_a_move_or_without_the_code(app: Application) -> laravel::Result<()> {
    let stranger = app::support::move_channel::new_code();

    call(&app, "manifest", &stranger).await.assert_not_found();

    let code = prepared().await?;
    app.post("/api/move/manifest").await.assert_not_found();
    app.post("/api/move/key").await.assert_not_found();
    assert_eq!(current().await?.failed_attempts, 2);
    assert_eq!(current().await?.status, MoveStatus::Waiting);

    call(&app, "manifest", &code).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn three_wrong_signatures_withdraw_a_code_nobody_used_yet(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let stranger = app::support::move_channel::new_code();

    for _ in 0..3 {
        call(&app, "manifest", &stranger).await.assert_not_found();
    }

    assert_eq!(current().await?.status, MoveStatus::Cancelled);
    assert!(logged("move.code_revoked").await?);
    call(&app, "manifest", &code).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_stranger_cannot_call_off_a_move_that_is_underway(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let stranger = app::support::move_channel::new_code();
    call(&app, "manifest", &code).await.assert_ok();

    for _ in 0..5 {
        call(&app, "cancellation", &stranger).await.assert_not_found();
    }

    assert_eq!(current().await?.status, MoveStatus::Connected);
    call(&app, "manifest", &code).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn a_request_is_accepted_once_and_only_while_fresh(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let now = laravel::now().timestamp().as_second();

    call_at(&app, "manifest", &code, now, "once", "{}").await.assert_ok();
    call_at(&app, "manifest", &code, now, "once", "{}")
        .await
        .assert_not_found();
    call_at(&app, "manifest", &code, now - 120, "old", "{}")
        .await
        .assert_not_found();
    call_at(&app, "manifest", &code, now + 120, "early", "{}")
        .await
        .assert_not_found();

    // Signed for one route, sent to another.
    let keys = Keys::from_code(&code).unwrap();
    let signature = keys.sign("POST", "/api/move/manifest", now, "moved", b"{}");
    app.post("/api/move/key")
        .header("content-type", "application/json")
        .header("x-move-time", now.to_string())
        .header("x-move-nonce", "moved")
        .header("x-move-signature", signature)
        .body("{}")
        .await
        .assert_not_found();

    Ok(())
}

#[laravel::test]
async fn a_code_nobody_used_within_the_hour_expires(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;

    app.travel(61.minutes());
    call(&app, "manifest", &code).await.assert_not_found();

    assert_eq!(current().await?.status, MoveStatus::Expired);
    assert!(current().await?.code.is_none());
    assert!(logged("move.expired").await?);

    Ok(())
}

#[laravel::test]
async fn a_connected_move_outlives_the_hour_but_not_the_week(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();

    app.travel(3.days());
    call(&app, "manifest", &code).await.assert_ok();

    app.travel(5.days());
    call(&app, "manifest", &code).await.assert_not_found();
    assert_eq!(current().await?.status, MoveStatus::Expired);

    Ok(())
}

#[laravel::test]
async fn the_dump_arrives_sealed_and_whole(app: Application) -> laravel::Result<()> {
    let _processes = working_pg_dump();
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();

    let response = call(&app, "dump", &code).await;
    response.assert_ok();

    assert!(!String::from_utf8_lossy(response.bytes()).contains("PGDMP"));
    let dump = Keys::from_code(&code).unwrap().open(response.bytes()).unwrap();
    assert_eq!(String::from_utf8_lossy(&dump), DUMP);
    assert_eq!(installation::role().await?, InstallationRole::Active);

    Ok(())
}

#[laravel::test]
async fn a_failing_pg_dump_cuts_the_dump_short(app: Application) -> laravel::Result<()> {
    let _processes = process::fake()
        .with("pg_dump --version", "pg_dump (PostgreSQL) 99.1\n")
        .with(
            "pg_dump *",
            process::result()
                .output("PGDMP half of it\n")
                .error_output("pg_dump: error: out of disk\n")
                .exit_code(1),
        );
    let code = prepared().await?;

    // The connection is cut, and what did arrive lacks its last piece: the reader refuses both.
    call(&app, "dump", &code).await.assert_body_failed();

    Ok(())
}

#[laravel::test]
async fn the_secrets_arrive_readable_for_a_server_with_its_own_key(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    let monitor = Monitor::factory().create().await?;

    let response = call(&app, "secrets", &code).await;
    let secrets = opened(&response, &code);

    assert_eq!(secrets["monitors"][0]["id"], json!(monitor.id));
    assert_eq!(secrets["monitors"][0]["probe"], serde_json::to_value(&*monitor.probe)?);
    for table in [
        "notification_channels",
        "mail_settings",
        "mail_webhooks",
        "backup_settings",
        "users",
    ] {
        assert!(secrets[table].is_array(), "{table}");
    }
    assert!(logged("move.secrets_sent").await?);

    Ok(())
}

#[laravel::test]
async fn handing_over_retires_this_server_and_sends_the_last_dump(app: Application) -> laravel::Result<()> {
    let _processes = working_pg_dump();
    let code = prepared().await?;

    call(&app, "handover", &code).await.assert_status(409);
    assert_eq!(installation::role().await?, InstallationRole::Active);

    call(&app, "manifest", &code).await.assert_ok();
    let response = call(&app, "handover", &code).await;
    response.assert_ok();

    let dump = Keys::from_code(&code).unwrap().open(response.bytes()).unwrap();
    assert_eq!(String::from_utf8_lossy(&dump), DUMP);
    assert_eq!(installation::role().await?, InstallationRole::Retired);
    assert_eq!(current().await?.status, MoveStatus::HandedOver);
    assert!(logged("move.handed_over").await?);

    // The new server may ask again when the first answer got lost on the way.
    call(&app, "handover", &code).await.assert_ok();

    Ok(())
}

#[laravel::test]
async fn completing_keeps_this_server_retired_and_says_where_the_installation_went(
    app: Application,
) -> laravel::Result<()> {
    let _processes = working_pg_dump();
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();

    call(&app, "completion", &code).await.assert_status(409);
    call(&app, "handover", &code).await.assert_ok();

    let response = call_with(&app, "completion", &code, r#"{"address":"https://new.example.com"}"#).await;
    assert_eq!(opened(&response, &code)["status"], "completed");

    let server_move = current().await?;
    assert_eq!(server_move.status, MoveStatus::Completed);
    assert_eq!(server_move.new_address.as_deref(), Some("https://new.example.com"));
    // Kept until the move is closed: what still reaches this server is passed on signed with it.
    assert!(server_move.code.is_some());
    assert_eq!(installation::role().await?, InstallationRole::Retired);
    assert_eq!(
        app::models::Installation::current().await?.moved_to.as_deref(),
        Some("https://new.example.com")
    );
    assert!(logged("move.completed").await?);

    call(&app, "manifest", &code).await.assert_not_found();

    Ok(())
}

#[laravel::test]
async fn cancelling_after_the_handover_puts_this_server_back_to_work(app: Application) -> laravel::Result<()> {
    let _processes = working_pg_dump();
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();
    call(&app, "handover", &code).await.assert_ok();

    let response = call(&app, "cancellation", &code).await;
    assert_eq!(opened(&response, &code)["status"], "cancelled");

    assert_eq!(installation::role().await?, InstallationRole::Active);
    assert_eq!(current().await?.status, MoveStatus::Cancelled);
    assert!(logged("move.cancelled").await?);
    assert!(logged("installation.activated").await?);

    Ok(())
}

#[laravel::test]
async fn cancelling_before_the_handover_changes_nothing_about_the_work(app: Application) -> laravel::Result<()> {
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();

    call(&app, "cancellation", &code).await.assert_ok();

    assert_eq!(installation::role().await?, InstallationRole::Active);
    assert!(!logged("installation.activated").await?);

    Ok(())
}

#[laravel::test]
async fn a_retired_server_records_no_check(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", "OK");
    let monitor = Monitor::factory().create().await?;
    installation::retire(None).await?;

    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();
    assert_eq!(CheckResult::query().count().await?, 0);

    installation::activate().await?;
    app.job(CheckMonitor { monitor_id: monitor.id })
        .await
        .assert_succeeded();
    assert_eq!(CheckResult::query().count().await?, 1);
    let _ = monitors::dispatch_due().await;

    Ok(())
}

/// A server that keeps its own key gets the secrets sent apart. A field that is encrypted but not
/// in the list would arrive as a row nobody can read.
#[test]
fn every_encrypted_column_is_carried_by_a_move() {
    let tables = [
        ("BackupSettings", "backup_settings"),
        ("MailSettings", "mail_settings"),
        ("MailWebhook", "mail_webhooks"),
        ("Monitor", "monitors"),
        ("NotificationChannel", "notification_channels"),
        ("ServerMove", "server_moves"),
        ("User", "users"),
    ];
    let mut found = BTreeSet::new();

    for entry in std::fs::read_dir("src/models").unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let mut model = None;

        for line in source.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix("pub struct ") {
                model = name.split([' ', '{', '<']).next().map(str::to_owned);
            }
            if !line.starts_with("pub ") || !line.contains("Encrypted<") {
                continue;
            }

            let model = model.clone().expect("a field belongs to a struct");
            let field = line.trim_start_matches("pub ").split(':').next().unwrap();
            let table = tables
                .iter()
                .find(|(name, _)| *name == model)
                .unwrap_or_else(|| panic!("{model} has an encrypted field; add its table here and to SECRET_COLUMNS"))
                .1;

            found.insert(format!("{table}.{field}"));
        }
    }

    // The pairing code belongs to the server that is left and means nothing on the other one.
    found.remove("server_moves.code");

    assert_eq!(
        found,
        SECRET_COLUMNS.iter().map(|column| (*column).to_owned()).collect()
    );
}

async fn admin() -> laravel::Result<User> {
    User::factory().create().await
}

#[laravel::test]
async fn only_admins_reach_the_move_page(app: Application) -> laravel::Result<()> {
    let member = User::factory().viewer().create().await?;

    app.get("/settings/move").await.assert_redirect_to("/login");
    app.get("/settings/move").acting_as(&member).await.assert_forbidden();
    app.post("/settings/move")
        .acting_as(&member)
        .json(json!({ "password": "password" }))
        .await
        .assert_forbidden();

    app.get("/settings/move")
        .acting_as(&admin().await?)
        .await
        .assert_ok()
        .assert_inertia()
        .component("settings/Move")
        .equals("server_move", json!(null))
        .equals("role", "active");

    Ok(())
}

#[laravel::test]
async fn preparing_a_move_takes_the_password_and_shows_the_code_once(app: Application) -> laravel::Result<()> {
    let admin = admin().await?;

    app.post("/settings/move")
        .acting_as(&admin)
        .json(json!({ "password": "not it" }))
        .await
        .assert_invalid(&["password"]);
    assert_eq!(ServerMove::query().count().await?, 0);

    let response = app
        .post("/settings/move")
        .acting_as(&admin)
        .json(json!({ "password": "password" }))
        .await;
    response.assert_ok().assert_header("cache-control", "no-store");
    let answer: Value = serde_json::from_slice(response.bytes())?;
    let code = answer["code"].as_str().unwrap().to_owned();
    assert!(Keys::from_code(&code).is_some());

    // The page that follows knows a move is open, and never says the code again.
    let page = app.get("/settings/move").acting_as(&admin).await;
    page.assert_ok()
        .assert_inertia()
        .equals("server_move.status", "waiting");
    assert!(!page.text().contains(&code));

    app.post("/settings/move")
        .acting_as(&admin)
        .json(json!({ "password": "password" }))
        .await
        .assert_invalid(&["password"]);
    assert_eq!(ServerMove::query().count().await?, 1);

    Ok(())
}

#[laravel::test]
async fn an_admin_cancels_a_move_from_the_page(app: Application) -> laravel::Result<()> {
    let _processes = working_pg_dump();
    let admin = admin().await?;
    let code = prepared().await?;
    call(&app, "manifest", &code).await.assert_ok();
    call(&app, "handover", &code).await.assert_ok();

    app.delete("/settings/move")
        .acting_as(&admin)
        .await
        .assert_redirect_to("/settings/move");

    assert_eq!(current().await?.status, MoveStatus::Cancelled);
    assert_eq!(installation::role().await?, InstallationRole::Active);
    call(&app, "manifest", &code).await.assert_not_found();

    Ok(())
}
