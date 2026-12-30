//! Moving the installation to another server, as the server that is being left sees it.

use std::sync::{Arc, Mutex};

use laravel::cache;
use laravel::db;
use laravel::http::Streamed;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::process::OutputKind;
use laravel::stream::StreamExt;
use serde_json::{Value, json};

use crate::actions::backups::DUMP_OPTIONS;
use crate::actions::installation;
use crate::actions::logs::{self, Event};
use crate::models::{
    BackupSettings, InstallationRole, MailSettings, MailWebhook, Monitor, MoveStatus, NotificationChannel, ServerMove,
    StatusPage, User,
};
use crate::support::move_channel::{self, CHUNK, Keys};
use crate::support::postgres::{self, Postgres};

/// How long a code that no server used yet is accepted.
const CODE_LIFETIME_MINUTES: i64 = 60;
/// How long a copy may stand by before the move is called off.
const STANDBY_DAYS: i64 = 7;
/// How far the other server's clock may be off, and how long a request stays fresh.
const FRESHNESS_SECONDS: i64 = 60;
/// A code is pasted and never typed, so a wrong signature is an attack or a bug and never a typo.
const ATTEMPTS: i32 = 3;

/// The settings a move carries from one `.env` to the other. A fixed list and never "everything
/// but": a variable nobody thought about stays where it is. `APP_URL` is not among them: until
/// the DNS points to it, the new server is reached on an address of its own.
pub const CARRIED_SETTINGS: [&str; 18] = [
    "APP_NAME",
    "TRUSTED_PROXIES",
    "CHECK_RESULTS_RETENTION_DAYS",
    "CHECK_ROLLUPS_RETENTION_DAYS",
    "LOG_RETENTION_DAYS",
    "AUDIT_LOG_RETENTION_DAYS",
    "VERIFY_MONITOR_HOSTS",
    "MAIL_MAILER",
    "MAIL_FROM_ADDRESS",
    "MAIL_FROM_NAME",
    "MAIL_HOST",
    "MAIL_PORT",
    "MAIL_ENCRYPTION",
    "MAIL_USERNAME",
    "MAIL_PASSWORD",
    "RESEND_API_KEY",
    "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
    "OTEL_EXPORTER_OTLP_TRACES_HEADERS",
];

/// Why a move was not prepared.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum Refused {
    #[error("A move is already prepared. Cancel it before you prepare another.")]
    AlreadyOpen,
    #[error("Only the server that does the work can be moved. This one is on standby or retired.")]
    NotActive,
}

/// The move that is underway, if there is one. A code nobody used in time and a copy that stood
/// by too long end here, so nothing has to watch the clock for them.
pub async fn open() -> laravel::Result<Option<ServerMove>> {
    let Some(mut server_move) = ServerMove::query()
        .filter(ServerMove::status.is_in(MoveStatus::OPEN))
        .order_by(ServerMove::created_at.desc())
        .first()
        .await?
    else {
        return Ok(None);
    };
    let now = laravel::now().timestamp();

    let ran_out = match server_move.status {
        MoveStatus::Waiting => server_move.expires_at < now,
        MoveStatus::Connected => server_move
            .connected_at
            .is_some_and(|connected| connected < laravel::now().minus(STANDBY_DAYS.days()).timestamp()),
        _ => false,
    };

    if ran_out {
        end(&mut server_move, MoveStatus::Expired).await?;
        logs::record(Event::MoveExpired).by_system().await?;

        return Ok(None);
    }

    Ok(Some(server_move))
}

/// The latest move, underway or over, for the page that shows where things stand.
pub async fn latest() -> laravel::Result<Option<ServerMove>> {
    open().await?;

    ServerMove::query()
        .order_by(ServerMove::created_at.desc())
        .first()
        .await
}

/// Opens a move and returns the code that pairs the other server with this one. The code is not
/// kept anywhere it can be read back, so it is shown this once.
pub async fn prepare(user: &User) -> laravel::Result<Result<(ServerMove, String), Refused>> {
    if !installation::is_active().await? {
        return Ok(Err(Refused::NotActive));
    }
    if open().await?.is_some() {
        return Ok(Err(Refused::AlreadyOpen));
    }

    let code = move_channel::new_code();
    let server_move = create!(ServerMove {
        status: MoveStatus::Waiting,
        code: code.clone(),
        started_by: user.name.clone(),
        expires_at: laravel::now().plus(CODE_LIFETIME_MINUTES.minutes()).timestamp(),
    })
    .await?;

    logs::record(Event::MovePrepared).await?;

    Ok(Ok((server_move, code)))
}

/// Calls the move off. A server that already stopped working for it starts again, so a move never
/// ends with nobody checking.
pub async fn cancel(mut server_move: ServerMove) -> laravel::Result<ServerMove> {
    if !server_move.status.is_open() {
        return Ok(server_move);
    }

    let handed_over = server_move.status == MoveStatus::HandedOver;
    end(&mut server_move, MoveStatus::Cancelled).await?;

    if handed_over && installation::role().await? == InstallationRole::Retired {
        installation::activate().await?;
    }

    logs::record(Event::MoveCancelled).await?;

    Ok(server_move)
}

/// The move a request belongs to and the keys to answer it with. Anything that does not prove it
/// knows the code gets the same answer as when no move exists.
pub async fn authenticate(request: &Request) -> laravel::Result<(ServerMove, Keys)> {
    let Some(mut server_move) = open().await? else {
        laravel::abort!(404);
    };
    let Some(keys) = server_move.code.as_deref().and_then(|code| Keys::from_code(code)) else {
        laravel::abort!(404);
    };

    let Some(moment) = signed_at(&keys, request) else {
        reject(&mut server_move, request).await?;
        laravel::abort!(404);
    };

    if !is_fresh(moment, request).await? {
        laravel::abort!(404);
    }

    Ok((server_move, keys))
}

/// When a request says it was signed, if its signature holds for these keys.
pub(crate) fn signed_at(keys: &Keys, request: &Request) -> Option<i64> {
    let moment = request.header("x-move-time")?.parse::<i64>().ok()?;
    let body = request.content().map(|body| body.as_ref()).unwrap_or_default();

    keys.verifies(
        request.method().as_str(),
        request.path(),
        moment,
        request.header("x-move-nonce").unwrap_or_default(),
        body,
        request.header("x-move-signature").unwrap_or_default(),
    )
    .then_some(moment)
}

/// Whether a signed request is recent and was not seen before. Asked after the signature, so only
/// a server that knows the code can fill the list of seen requests.
pub(crate) async fn is_fresh(moment: i64, request: &Request) -> laravel::Result<bool> {
    let age = (laravel::now().timestamp().as_second() - moment).abs();
    let nonce = request.header("x-move-nonce").unwrap_or_default();

    Ok(age <= FRESHNESS_SECONDS
        && cache::add(&format!("move:seen:{nonce}"), true, (2 * FRESHNESS_SECONDS).seconds()).await?)
}

/// What the other server needs to know before it copies anything.
pub async fn manifest(mut server_move: ServerMove, request: &Request) -> laravel::Result<Value> {
    if server_move.status == MoveStatus::Waiting {
        update!(server_move {
            status: MoveStatus::Connected,
            connected_at: Some(laravel::now().timestamp()),
            peer_address: Some(request.ip().to_string()),
        })
        .await?;

        logs::record(Event::MoveConnected)
            .by_system()
            .with("address", request.ip().to_string())
            .await?;
    }

    let settings: serde_json::Map<String, Value> = CARRIED_SETTINGS
        .iter()
        .filter_map(|name| Some(((*name).to_owned(), Value::String(std::env::var(name).ok()?))))
        .collect();
    let domains: Vec<String> = StatusPage::query()
        .filter(StatusPage::custom_domain.is_not_null())
        .get()
        .await?
        .into_iter()
        .filter_map(|page| page.custom_domain)
        .collect();

    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "postgres": postgres::server_major().await?,
        "database_bytes": database_bytes().await?,
        "status": server_move.status,
        "address": laravel::config().app.url.trim_end_matches('/'),
        "settings": settings,
        "domains": domains,
        "caller": request.ip().to_string(),
    }))
}

/// `APP_KEY`, for a server that will run with this one's key.
pub async fn key() -> laravel::Result<Value> {
    let Some(key) = &laravel::config().app.key else {
        laravel::abort!(404);
    };

    logs::record(Event::MoveKeySent).by_system().await?;

    Ok(json!({ "key": key }))
}

/// Everything that is stored encrypted with `APP_KEY`, readable, for a server that keeps its own
/// key and seals these again itself. [`SECRET_COLUMNS`] names what this must cover.
pub async fn secrets() -> laravel::Result<Value> {
    let monitors: Vec<Value> = Monitor::query()
        .get()
        .await?
        .iter()
        .map(|monitor| json!({ "id": monitor.id, "probe": &*monitor.probe }))
        .collect();
    let channels: Vec<Value> = NotificationChannel::query()
        .get()
        .await?
        .iter()
        .map(|channel| json!({ "id": channel.id, "config": &*channel.config }))
        .collect();
    let mail: Vec<Value> = MailSettings::query()
        .get()
        .await?
        .iter()
        .map(|settings| json!({ "id": settings.id, "config": &*settings.config }))
        .collect();
    let webhooks: Vec<Value> = MailWebhook::query()
        .get()
        .await?
        .iter()
        .map(|webhook| json!({ "id": webhook.id, "secret": &*webhook.secret }))
        .collect();
    let backups: Vec<Value> = BackupSettings::query()
        .get()
        .await?
        .iter()
        .map(|settings| json!({ "id": settings.id, "s3": settings.s3.as_deref() }))
        .collect();
    let users: Vec<Value> = User::query()
        .filter(User::two_factor_secret.is_not_null())
        .get()
        .await?
        .iter()
        .map(|user| {
            json!({
                "id": user.id,
                "two_factor_secret": user.two_factor_secret.as_deref(),
                "two_factor_recovery_codes": user.two_factor_recovery_codes.as_deref(),
            })
        })
        .collect();

    logs::record(Event::MoveSecretsSent).by_system().await?;

    Ok(json!({
        "monitors": monitors,
        "notification_channels": channels,
        "mail_settings": mail,
        "mail_webhooks": webhooks,
        "backup_settings": backups,
        "users": users,
    }))
}

/// Every column that is encrypted with `APP_KEY`, as `table.column`. [`secrets`] sends these and
/// `tests/moves.rs` fails when a model gains an encrypted field that is not listed here.
pub const SECRET_COLUMNS: [&str; 7] = [
    "backup_settings.s3",
    "mail_settings.config",
    "mail_webhooks.secret",
    "monitors.probe",
    "notification_channels.config",
    "users.two_factor_recovery_codes",
    "users.two_factor_secret",
];

/// Stops this server's work and marks the move as waiting for the other server's word. The dump
/// that follows is the last one: nothing is recorded here after it.
pub async fn hand_over(mut server_move: ServerMove) -> laravel::Result<ServerMove> {
    if server_move.status == MoveStatus::Waiting {
        laravel::abort!(409);
    }

    installation::retire(None).await?;

    if server_move.status != MoveStatus::HandedOver {
        update!(server_move {
            status: MoveStatus::HandedOver,
            handed_over_at: Some(laravel::now().timestamp()),
        })
        .await?;

        logs::record(Event::MoveHandedOver).by_system().await?;
    }

    Ok(server_move)
}

/// The other server works now. This one stays retired and remembers where the installation went.
pub async fn complete(mut server_move: ServerMove, new_address: Option<String>) -> laravel::Result<ServerMove> {
    if server_move.status != MoveStatus::HandedOver {
        laravel::abort!(409);
    }

    // The code stays: this server signs what it passes on with it until the move is closed.
    update!(server_move {
        status: MoveStatus::Completed,
        new_address: new_address.clone(),
        ended_at: Some(laravel::now().timestamp()),
    })
    .await?;
    installation::remember_destination(new_address.clone()).await?;

    logs::record(Event::MoveCompleted)
        .by_system()
        .with("moved_to", new_address)
        .await?;

    Ok(server_move)
}

/// A fresh dump of the database, sealed piece by piece as `pg_dump` writes it. When `pg_dump`
/// fails the stream ends without its last piece, which the reader refuses.
pub async fn sealed_dump(keys: Keys) -> laravel::Result<Streamed> {
    postgres::ensure_tool_fits_server("pg_dump").await?;

    let mut pg_dump = Postgres::configured()?
        .tool("pg_dump", &DUMP_OPTIONS)
        .timeout(1.hour())
        .quietly()
        .start()?;

    Ok(Streamed::channel(async move |sender| {
        let mut sealer = keys.sealer();
        let mut waiting: Vec<u8> = Vec::with_capacity(2 * CHUNK);
        let complaints = Arc::new(Mutex::new(String::new()));

        sender.send(sealer.header().to_vec()).await?;

        {
            let mut output = pg_dump.chunks();

            while let Some(chunk) = output.next().await {
                match chunk.kind() {
                    OutputKind::Stdout => waiting.extend_from_slice(chunk.bytes()),
                    OutputKind::Stderr => {
                        if let Ok(mut heard) = complaints.lock() {
                            heard.push_str(&chunk.text());
                        }
                    }
                }

                while waiting.len() >= CHUNK {
                    let piece: Vec<u8> = waiting.drain(..CHUNK).collect();
                    sender.send(sealer.seal(&piece, false)).await?;
                }
            }
        }

        if pg_dump.wait().await?.failed() {
            let complaints = complaints
                .lock()
                .map(|heard| heard.trim().to_owned())
                .unwrap_or_default();

            return Err(laravel::Error::msg(format!(
                "pg_dump failed during a move: {complaints}"
            )));
        }

        sender.send(sealer.seal(&waiting, true)).await
    })
    .content_type("application/octet-stream"))
}

/// A short answer, sealed.
pub fn sealed(keys: &Keys, answer: &Value) -> Streamed {
    let sealed = keys.seal(answer.to_string().as_bytes());

    Streamed::channel(async move |sender| sender.send(sealed).await).content_type("application/octet-stream")
}

async fn end(server_move: &mut ServerMove, status: MoveStatus) -> laravel::Result<()> {
    update!(server_move {
        status: status,
        code: None::<String>,
        ended_at: Some(laravel::now().timestamp()),
    })
    .await?;

    Ok(())
}

// Before another server connected, a run of wrong signatures takes the code away. After that it
// no longer does: a stranger who cannot sign must not be able to call off a move that is underway.
async fn reject(server_move: &mut ServerMove, request: &Request) -> laravel::Result<()> {
    if server_move.status != MoveStatus::Waiting {
        return Ok(());
    }

    let attempts = server_move.failed_attempts + 1;
    update!(server_move {
        failed_attempts: attempts
    })
    .await?;

    if attempts >= ATTEMPTS {
        end(server_move, MoveStatus::Cancelled).await?;
        logs::record(Event::MoveCodeRevoked)
            .by_system()
            .with("address", request.ip().to_string())
            .await?;
    }

    Ok(())
}

async fn database_bytes() -> laravel::Result<i64> {
    let rows = db::query!("SELECT pg_database_size(current_database()) AS bytes")
        .select()
        .await?;

    match rows.first() {
        Some(row) => Ok(row.try_get("bytes")?),
        None => Ok(0),
    }
}
