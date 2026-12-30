//! Moving an installation to this server, as the server that takes over sees it: it copies from
//! the server that is being left, stands by, and takes the work over when told to.

use std::path::PathBuf;

use laravel::crypt;
use laravel::db;
use laravel::http::client;
use laravel::prelude::*;
use laravel::storage;
use laravel::str::Uuid;
use laravel::stream::{self, StreamExt, TryStreamExt};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncWriteExt;

use crate::actions::logs::{self, Event};
use crate::actions::{backups, installation, probes};
use crate::models::{InstallationRole, Monitor, MonitorStatus, ProbeKind, User};
use crate::support::move_channel::{ChannelError, Keys};

const LINK: &str = "move/link.json";
const PROGRESS: &str = "move/progress.json";
const DUMP: &str = "move/incoming.dump";

/// Why a move could not go on, in words for the person who is moving.
#[derive(Clone, Debug, thiserror::Error, PartialEq)]
pub enum Failure {
    #[error("That is not a pairing code. Copy it again from the server you are moving from.")]
    NotACode,
    #[error("The address must start with http:// or https://.")]
    BadAddress,
    #[error("The other server could not be reached: {0}")]
    Unreachable(String),
    #[error(
        "The other server did not accept the pairing code. It may be mistyped, expired or cancelled; prepare a new move there."
    )]
    Refused,
    #[error("The other server is not ready for this step. Open its \"Move server\" page to see where the move stands.")]
    OutOfTurn,
    #[error("The other server answered too many requests in a short time. Wait a minute and try again.")]
    TooMany,
    #[error("The other server answered with an error ({0}). Its log says why.")]
    Unexpected(u16),
    #[error("The answer was changed on the way or was not made with this pairing code.")]
    Tampered,
    #[error("The connection broke before everything arrived. Nothing was changed; try again.")]
    CutShort,
    #[error("This server runs uppybase {ours} and the other runs {theirs}. Bring both to the same version first.")]
    VersionsDiffer { ours: String, theirs: String },
    #[error(
        "The other server runs PostgreSQL {theirs} and this one runs {ours}. A move goes to the same or a newer PostgreSQL."
    )]
    OlderDatabase { ours: i32, theirs: i32 },
    #[error("This server is already in use. A move goes to a fresh installation.")]
    InUse,
    #[error("No move is underway on this server.")]
    NoMove,
    #[error(
        "The other server cannot reach this one at {0}. Give an address that leads to this server and not to the other one, such as its IP address with the port."
    )]
    NotReached(String),
}

impl From<ChannelError> for Failure {
    fn from(error: ChannelError) -> Self {
        match error {
            ChannelError::Tampered => Self::Tampered,
            ChannelError::Truncated => Self::CutShort,
        }
    }
}

/// What this server needs to remember about the server it takes over from. It is kept in a file
/// and not in the database, because every copy replaces the whole database.
#[derive(Clone, Serialize, Deserialize)]
pub struct Link {
    /// The address of the server that is being left, without a trailing slash.
    pub from: String,
    /// The pairing code, encrypted with this server's `APP_KEY`.
    code: String,
    /// Whether this server keeps its own `APP_KEY`, and so has the stored secrets sent apart.
    pub keeps_own_key: bool,
    /// When this server took the work over. From then on the link only serves what the other
    /// server passes on, until the move is closed.
    #[serde(default)]
    pub took_over_at: Option<i64>,
    /// The address this server gave as its own when it took over.
    #[serde(default)]
    pub announced_as: Option<String>,
    /// Whether the other server heard that the takeover worked.
    #[serde(default)]
    pub confirmed: bool,
}

impl Link {
    /// The server this one copies from and has not taken over from yet.
    pub async fn current() -> laravel::Result<Option<Self>> {
        Ok(Self::stored().await?.filter(|link| link.took_over_at.is_none()))
    }

    /// The server this one took over from, for as long as the move is not closed.
    pub async fn arrived() -> laravel::Result<Option<Self>> {
        Ok(Self::stored().await?.filter(|link| link.took_over_at.is_some()))
    }

    /// The other server of a move, taken over from or not.
    pub(crate) async fn paired() -> laravel::Result<Option<Self>> {
        Self::stored().await
    }

    async fn stored() -> laravel::Result<Option<Self>> {
        if storage::missing(LINK).await? {
            return Ok(None);
        }

        Ok(serde_json::from_slice(&storage::get(LINK).await?).ok())
    }

    pub async fn forget() -> laravel::Result<()> {
        for file in [LINK, DUMP] {
            if storage::exists(file).await? {
                storage::delete(file).await?;
            }
        }

        Ok(())
    }

    /// A link that is not remembered yet, to ask the other server about itself before anything is decided.
    pub fn new(from: &str, code: &str, keeps_own_key: bool) -> Result<Self, Failure> {
        let from = from.trim().trim_end_matches('/').to_owned();

        if !(from.starts_with("http://") || from.starts_with("https://")) {
            return Err(Failure::BadAddress);
        }
        if Keys::from_code(code).is_none() {
            return Err(Failure::NotACode);
        }

        Ok(Self {
            from,
            code: code.trim().to_owned(),
            keeps_own_key,
            took_over_at: None,
            announced_as: None,
            confirmed: false,
        })
    }

    async fn save(&self) -> laravel::Result<()> {
        // A link read back from its file holds the code encrypted already.
        let code = crypt::decrypt_string(&self.code).unwrap_or_else(|_| self.code.clone());
        let stored = Self {
            code: crypt::encrypt_string(&code)?,
            ..self.clone()
        };

        storage::put(LINK, serde_json::to_string(&stored)?).await
    }

    pub(crate) fn keys(&self) -> laravel::Result<Keys> {
        let code = crypt::decrypt_string(&self.code).unwrap_or_else(|_| self.code.clone());

        Keys::from_code(&code).ok_or_else(|| Failure::NotACode.into())
    }
}

/// What the other server says about itself before anything is copied.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: String,
    pub postgres: i32,
    pub database_bytes: u64,
    /// Where the other server is reached by the people who use it.
    pub address: String,
    /// The settings from the other server's `.env` that a move carries along.
    pub settings: serde_json::Map<String, Value>,
    pub domains: Vec<String>,
    /// The address the other server saw this one call from.
    pub caller: String,
}

/// Where a copy or a takeover stands, for the screen that shows it while it runs. Kept in a file:
/// the database is being replaced while this is written.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Progress {
    pub kind: Kind,
    pub step: Step,
    pub received_bytes: u64,
    pub expected_bytes: Option<u64>,
    pub started_at: Timestamp,
    pub updated_at: Timestamp,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A copy, after which this server stands by.
    Copy,
    /// The last copy, after which this server does the work.
    Takeover,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Connecting,
    /// Takeover only: the other server stops working.
    Stopping,
    Copying,
    Restoring,
    /// Takeover only: this server starts working and tells the other.
    Activating,
    Done,
}

impl Progress {
    pub async fn current() -> laravel::Result<Option<Self>> {
        if storage::missing(PROGRESS).await? {
            return Ok(None);
        }

        Ok(serde_json::from_slice(&storage::get(PROGRESS).await?).ok())
    }

    /// Whether a copy or takeover is running right now. One that has not moved for a while is
    /// taken for dead, so a crash does not lock the server forever.
    pub fn is_running(&self) -> bool {
        let stale = self.updated_at < laravel::now().minus(10.minutes()).timestamp();

        self.error.is_none() && self.step != Step::Done && !stale
    }

    /// Announces a run before it starts, so whoever watches sees this run and never the one before.
    pub async fn begin(kind: Kind) -> laravel::Result<Self> {
        let now = laravel::now().timestamp();
        let progress = Self {
            kind,
            step: Step::Connecting,
            received_bytes: 0,
            expected_bytes: None,
            started_at: now,
            updated_at: now,
            error: None,
        };
        progress.write().await?;

        Ok(progress)
    }

    async fn reach(&mut self, step: Step) -> laravel::Result<()> {
        self.step = step;
        self.write().await
    }

    async fn fail(&mut self, error: &laravel::Error) -> laravel::Result<()> {
        self.error = Some(error.to_string());
        self.write().await
    }

    async fn write(&self) -> laravel::Result<()> {
        let progress = Self {
            updated_at: laravel::now().timestamp(),
            ..self.clone()
        };

        storage::put(PROGRESS, serde_json::to_string(&progress)?).await
    }
}

/// Pairs this server with the one at `from` and remembers it. Nothing is copied yet.
pub async fn connect(from: &str, code: &str, keeps_own_key: bool) -> laravel::Result<(Link, Manifest)> {
    if User::query().exists().await? && installation::role().await? == InstallationRole::Active {
        return Err(Failure::InUse.into());
    }

    let link = Link::new(from, code, keeps_own_key)?;
    let manifest = manifest(&link).await?;
    ensure_database_fits(&manifest).await?;
    link.save().await?;

    Ok((link, manifest))
}

/// Asks the other server about itself and checks that this server runs the same version.
pub async fn manifest(link: &Link) -> laravel::Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&ask(link, "manifest", "{}").await?)?;
    let ours = env!("CARGO_PKG_VERSION");

    // A dump holds one version's tables, so the two must agree before any of it is copied.
    if manifest.version != ours {
        return Err(Failure::VersionsDiffer {
            ours: ours.to_owned(),
            theirs: manifest.version,
        }
        .into());
    }

    Ok(manifest)
}

// `pg_restore` reads dumps of its own version and older ones, never newer.
async fn ensure_database_fits(manifest: &Manifest) -> laravel::Result<()> {
    let ours = crate::support::postgres::server_major().await?;

    if manifest.postgres > ours {
        return Err(Failure::OlderDatabase {
            ours,
            theirs: manifest.postgres,
        }
        .into());
    }

    Ok(())
}

/// The other server's `APP_KEY`, for a server that will run with that key.
pub async fn key(link: &Link) -> laravel::Result<String> {
    let answer: Value = serde_json::from_slice(&ask(link, "key", "{}").await?)?;

    answer["key"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Failure::Tampered.into())
}

/// Copies the other server's data to this one and leaves this one on standby.
pub async fn copy(link: &Link, mut progress: Progress) -> laravel::Result<()> {
    match pull(link, &mut progress, "dump").await {
        Ok(()) => progress.reach(Step::Done).await,
        Err(error) => {
            progress.fail(&error).await?;

            Err(error)
        }
    }
}

/// Has the other server call this one at `address`, where it will send what still reaches it
/// after the takeover. Asked before anything stops: an address that leads back to the other server
/// would have it keep heartbeats to itself.
pub async fn ensure_reached_at(link: &Link, address: &str) -> laravel::Result<String> {
    let address = address.trim().trim_end_matches('/').to_owned();
    if !(address.starts_with("http://") || address.starts_with("https://")) {
        return Err(Failure::BadAddress.into());
    }

    let body = serde_json::json!({ "address": address }).to_string();
    let answer: Value = serde_json::from_slice(&ask(link, "reach", &body).await?)?;

    if answer["reached"] != true {
        return Err(Failure::NotReached(address).into());
    }

    Ok(address)
}

/// The host this server said it is reached on when it took over, which the other server still
/// uses after `APP_URL` here has changed to the installation's own name.
pub async fn announced_host() -> laravel::Result<Option<String>> {
    Ok(Link::arrived()
        .await?
        .and_then(|link| link.announced_as)
        .map(|address| crate::http::middleware::host_of(&address)))
}

/// Lets the other server stop, takes its last data and starts the work here. When that fails
/// after the other server stopped, it is told to start again: a move never ends with nobody checking.
pub async fn take_over(link: &Link, address: Option<String>, mut progress: Progress) -> laravel::Result<()> {
    progress.reach(Step::Stopping).await?;

    let taken = async {
        pull(link, &mut progress, "handover").await?;
        progress.reach(Step::Activating).await?;
        installation::activate().await?;

        Ok::<_, laravel::Error>(())
    }
    .await;

    if let Err(error) = taken {
        progress.fail(&error).await?;
        // Best effort: when the other server is unreachable there is nothing more this one can do.
        let _ = ask(link, "cancellation", "{}").await;

        return Err(error);
    }

    if storage::exists(DUMP).await? {
        storage::delete(DUMP).await?;
    }

    // The link stays until the move is closed: the other server passes on what still reaches it.
    let arrived = Link {
        took_over_at: Some(laravel::now().timestamp().as_second()),
        announced_as: address,
        ..link.clone()
    };
    arrived.save().await?;
    // This server works already. A confirmation that got lost leaves the other one retired, which is safe.
    confirm(&arrived).await?;

    logs::record(Event::MoveTakenOver)
        .by_system()
        .with("from", &link.from)
        .await?;
    progress.reach(Step::Done).await
}

/// Tells the other server that the takeover worked, if it has not heard yet. Until it has, it
/// passes nothing on.
pub async fn confirm(link: &Link) -> laravel::Result<bool> {
    if link.confirmed {
        return Ok(true);
    }

    let body = serde_json::json!({ "address": link.announced_as }).to_string();
    let confirmed = ask(link, "completion", &body).await.is_ok();

    if confirmed {
        Link {
            confirmed,
            ..link.clone()
        }
        .save()
        .await?;
    }

    Ok(confirmed)
}

/// How one monitor fares when it is checked from this server.
#[derive(Debug, Serialize)]
pub struct Rehearsed {
    pub id: Uuid,
    pub name: String,
    pub works_here: bool,
    /// What the check said, when it failed here.
    pub message: Option<String>,
    /// Whether the monitor was up on the other server when the copy was made.
    pub was_up: bool,
}

/// Runs every monitor's check once from this server and records nothing. A target that only lets
/// the old server's address in fails here now, while there is still time to do something about it.
pub async fn rehearse() -> laravel::Result<Vec<Rehearsed>> {
    let monitors = Monitor::query()
        .filter(Monitor::paused.eq(false))
        .order_by(Monitor::name.asc())
        .get()
        .await?;

    let rehearsed = stream::iter(
        monitors
            .into_iter()
            .filter(|monitor| monitor.probe.kind() != ProbeKind::Push),
    )
    .map(|monitor| async move {
        let outcome = probes::run(&monitor.probe, monitor.timeout_seconds.seconds()).await;
        let outcome = if monitor.inverted { outcome.inverted() } else { outcome };

        Rehearsed {
            id: monitor.id,
            name: monitor.name,
            works_here: outcome.up,
            message: outcome.message.filter(|_| !outcome.up),
            was_up: monitor.status == MonitorStatus::Up,
        }
    })
    .buffered(8)
    .collect()
    .await;

    Ok(rehearsed)
}

/// Calls the move off from this side. This server stays as it is, on standby.
pub async fn cancel(link: &Link) -> laravel::Result<()> {
    let told = ask(link, "cancellation", "{}").await;
    Link::forget().await?;

    told.map(|_| ())
}

// Fetches a dump from `route`, puts it in place of this server's database and leaves it on standby.
async fn pull(link: &Link, progress: &mut Progress, route: &str) -> laravel::Result<()> {
    let manifest = manifest(link).await?;
    ensure_database_fits(&manifest).await?;
    // A dump is smaller than the database it holds, so this is the most that can arrive.
    progress.expected_bytes = Some(manifest.database_bytes);
    progress.reach(Step::Copying).await?;

    let file = dump_file()?;
    download(link, route, &file, progress).await?;
    // Read once the dump is made, so every row in the dump that still exists has its secrets here.
    let secrets = match link.keeps_own_key {
        true => Some(serde_json::from_slice::<Value>(&ask(link, "secrets", "{}").await?)?),
        false => None,
    };

    progress.reach(Step::Restoring).await?;
    // From here until this server stands by, its database says whatever the other server's said.
    installation::hold().await?;
    backups::restore_dump(&file).await?;
    installation::stand_by().await?;
    installation::release().await?;
    tokio::fs::remove_file(&file).await?;

    if let Some(secrets) = &secrets {
        seal_again(secrets).await?;
    }

    // These describe the move as the other server saw it, pairing code included.
    db::query!("DELETE FROM server_moves").delete().await?;
    backups::settle_restored().await?;

    logs::record(Event::MoveCopied)
        .by_system()
        .with("from", &link.from)
        .with("bytes", manifest.database_bytes)
        .await
}

async fn download(link: &Link, route: &str, file: &PathBuf, progress: &mut Progress) -> laravel::Result<()> {
    let keys = link.keys()?;
    let response = signed(link, &keys, route, "{}")
        .timeout(2.hours())
        .stream()
        .await
        .map_err(|error| Failure::Unreachable(error.to_string()))?;
    refuse_unless_ok(response.status().as_u16())?;

    if let Some(parent) = file.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut out = tokio::fs::File::create(file).await?;
    let mut opener = keys.opener();
    let mut chunks = response.chunks();
    let mut last_report = 0;

    loop {
        let chunk = match chunks.try_next().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => return Err(Failure::CutShort.into()),
        };

        for piece in opener.push(&chunk).map_err(Failure::from)? {
            out.write_all(&piece).await?;
            progress.received_bytes += piece.len() as u64;
        }

        // Often enough to see it move, seldom enough not to slow the copy down.
        if progress.received_bytes - last_report >= 4 * 1024 * 1024 {
            last_report = progress.received_bytes;
            progress.write().await?;
        }
    }

    opener.finish().map_err(Failure::from)?;
    out.flush().await?;
    progress.write().await
}

// The dump's secrets are sealed with the other server's key. They arrive readable over the sealed
// channel and are written here with this server's key; a row the other server deleted while the
// dump was made has no secret to write, and goes here too.
async fn seal_again(secrets: &Value) -> laravel::Result<()> {
    let rows = |table: &str| secrets[table].as_array().cloned().unwrap_or_default();
    let id = |row: &Value| row["id"].as_str().unwrap_or_default().to_owned();
    let mut kept: Vec<String> = Vec::new();

    for row in rows("monitors") {
        let (id, probe) = (id(&row), crypt::encrypt(&row["probe"])?);
        db::query!("UPDATE monitors SET probe = {probe} WHERE id = {id}::uuid")
            .update()
            .await?;
        kept.push(id);
    }
    // Rows the other server no longer had when it sent its secrets: nothing here can read them.
    let kept = serde_json::to_string(&kept)?;
    db::query!("DELETE FROM monitors WHERE id::text NOT IN (SELECT jsonb_array_elements_text({kept}::jsonb))")
        .delete()
        .await?;

    let mut kept: Vec<String> = Vec::new();
    for row in rows("notification_channels") {
        let (id, config) = (id(&row), crypt::encrypt(&row["config"])?);
        db::query!("UPDATE notification_channels SET config = {config} WHERE id = {id}::uuid")
            .update()
            .await?;
        kept.push(id);
    }
    // Rows the other server no longer had when it sent its secrets: nothing here can read them.
    let kept = serde_json::to_string(&kept)?;
    db::query!(
        "DELETE FROM notification_channels WHERE id::text NOT IN (SELECT jsonb_array_elements_text({kept}::jsonb))"
    )
    .delete()
    .await?;

    let mut kept: Vec<String> = Vec::new();
    for row in rows("mail_settings") {
        let (id, config) = (id(&row), crypt::encrypt(&row["config"])?);
        db::query!("UPDATE mail_settings SET config = {config} WHERE id = {id}::uuid")
            .update()
            .await?;
        kept.push(id);
    }
    // Rows the other server no longer had when it sent its secrets: nothing here can read them.
    let kept = serde_json::to_string(&kept)?;
    db::query!("DELETE FROM mail_settings WHERE id::text NOT IN (SELECT jsonb_array_elements_text({kept}::jsonb))")
        .delete()
        .await?;

    let mut kept: Vec<String> = Vec::new();
    for row in rows("mail_webhooks") {
        let (id, secret) = (
            id(&row),
            crypt::encrypt_string(row["secret"].as_str().unwrap_or_default())?,
        );
        db::query!("UPDATE mail_webhooks SET secret = {secret} WHERE id = {id}::uuid")
            .update()
            .await?;
        kept.push(id);
    }
    // Rows the other server no longer had when it sent its secrets: nothing here can read them.
    let kept = serde_json::to_string(&kept)?;
    db::query!("DELETE FROM mail_webhooks WHERE id::text NOT IN (SELECT jsonb_array_elements_text({kept}::jsonb))")
        .delete()
        .await?;

    db::query!("UPDATE backup_settings SET s3 = NULL").update().await?;
    for row in rows("backup_settings").iter().filter(|row| !row["s3"].is_null()) {
        let (id, s3) = (id(row), crypt::encrypt(&row["s3"])?);
        db::query!("UPDATE backup_settings SET s3 = {s3} WHERE id::text = {id}")
            .update()
            .await?;
    }

    db::query!("UPDATE users SET two_factor_secret = NULL, two_factor_recovery_codes = NULL")
        .update()
        .await?;
    for row in rows("users") {
        let id = id(&row);
        let secret = match row["two_factor_secret"].as_str() {
            Some(secret) => Some(crypt::encrypt_string(secret)?),
            None => None,
        };
        let codes = match row["two_factor_recovery_codes"].is_null() {
            true => None,
            false => Some(crypt::encrypt(&row["two_factor_recovery_codes"])?),
        };

        db::query!(
            "UPDATE users SET two_factor_secret = {secret}, two_factor_recovery_codes = {codes} WHERE id = {id}::uuid"
        )
        .update()
        .await?;
    }

    Ok(())
}

// A short question to the other server, and its answer, opened.
pub(crate) async fn ask(link: &Link, route: &str, body: &str) -> laravel::Result<Vec<u8>> {
    let keys = link.keys()?;
    let response = signed(link, &keys, route, body)
        .timeout(1.minute())
        .await
        .map_err(|error| Failure::Unreachable(error.to_string()))?;
    refuse_unless_ok(response.status().as_u16())?;

    Ok(keys.open(response.bytes()).map_err(Failure::from)?)
}

fn signed(link: &Link, keys: &Keys, route: &str, body: &str) -> client::PendingRequest {
    let path = format!("/api/move/{route}");
    let moment = laravel::now().timestamp().as_second();
    let nonce = Uuid::new_v4().to_string();
    let signature = keys.sign("POST", &path, moment, &nonce, body.as_bytes());

    client::post(format!("{}{path}", link.from))
        .header("x-move-time", moment.to_string())
        .header("x-move-nonce", nonce)
        .header("x-move-signature", signature)
        .body(body.to_owned(), "application/json")
}

fn refuse_unless_ok(status: u16) -> Result<(), Failure> {
    match status {
        200 => Ok(()),
        404 => Err(Failure::Refused),
        409 => Err(Failure::OutOfTurn),
        429 => Err(Failure::TooMany),
        other => Err(Failure::Unexpected(other)),
    }
}

fn dump_file() -> laravel::Result<PathBuf> {
    storage::disk("local")?
        .path(DUMP)?
        .ok_or_else(|| laravel::Error::msg("A move needs a local disk to keep the dump on while it restores."))
}
