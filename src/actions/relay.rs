//! What the two servers of a move still do for each other once the new one works. DNS does not
//! change everywhere at once, so the old server passes on the heartbeats and status pages that
//! still reach it, until the move is closed.

use std::time::Instant;

use hickory_resolver::Resolver;
use laravel::axum::http::Uri;
use laravel::cache;
use laravel::http::{StatusCode, client};
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::task;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::actions::heartbeats::{self, Report};
use crate::actions::logs::{self, Event};
use crate::actions::takeover::{self, Link};
use crate::actions::{installation, moves};
use crate::http::middleware::host_of;
use crate::models::{InstallationRole, Monitor, MoveStatus, ServerMove, StatusPage};
use crate::support::mail_webhooks::SIGNATURE_HEADERS;
use crate::support::move_channel::Keys;

/// How long the servers keep passing things on when nobody closes the move.
pub const RELAY_DAYS: i64 = 30;
/// How long a status page fetched from the new server is shown before it is asked again.
const PAGE_SECONDS: i64 = 30;
/// The headers that make an Inertia visit what it is, which a passed-on page needs to keep.
const INERTIA_HEADERS: [&str; 5] = [
    "x-inertia",
    "x-inertia-version",
    "x-inertia-partial-component",
    "x-inertia-partial-data",
    "x-requested-with",
];

/// Where a retired server sends what still reaches it.
pub struct Destination {
    pub server_move: ServerMove,
    pub address: String,
    keys: Keys,
}

/// Where this server passes things on to: set on a server that was left by a move that is not closed yet.
pub async fn destination() -> laravel::Result<Option<Destination>> {
    if installation::role().await? != InstallationRole::Retired {
        return Ok(None);
    }

    let Some(server_move) = ServerMove::query()
        .filter(ServerMove::status.eq(MoveStatus::Completed))
        .filter(ServerMove::code.is_not_null())
        .order_by(ServerMove::created_at.desc())
        .first()
        .await?
    else {
        return Ok(None);
    };

    let ran_out = server_move
        .ended_at
        .is_some_and(|ended| ended < laravel::now().minus(RELAY_DAYS.days()).timestamp());
    if ran_out {
        forget_code(server_move).await?;
        logs::record(Event::MoveClosed).by_system().await?;

        return Ok(None);
    }

    let keys = server_move.code.as_deref().and_then(|code| Keys::from_code(code));

    Ok(match (server_move.new_address.clone(), keys) {
        (Some(address), Some(keys)) => Some(Destination {
            server_move,
            address,
            keys,
        }),
        _ => None,
    })
}

/// Until when this server passes things on, for the page that shows where the move stands.
pub fn passes_on_until(server_move: &ServerMove) -> Option<laravel::time::Timestamp> {
    let is_passing_on = server_move.status == MoveStatus::Completed && server_move.code.is_some();
    let ended = server_move.ended_at.filter(|_| is_passing_on)?;

    laravel::time::Timestamp::from_second(ended.as_second() + RELAY_DAYS * 86_400).ok()
}

/// Marks a page request that a server passes on, so it is never passed on a second time.
pub const PASSED_ON: &str = "x-move-passed-on";

/// What became of a heartbeat that was passed on.
#[derive(Debug, PartialEq)]
pub enum Passed {
    Recorded,
    /// The new server knows no monitor with that token.
    Unknown,
    /// The new server did not answer, so the sender must hear that its heartbeat got nowhere.
    Lost,
}

/// A heartbeat as one server hands it to the other.
#[derive(Serialize, Deserialize)]
struct Heartbeat {
    token: String,
    #[serde(flatten)]
    report: Report,
}

/// Sends a heartbeat that reached this server to the one that does the work. The token travels
/// sealed, so it is not readable in an address when the servers talk over plain HTTP.
pub async fn pass_on_heartbeat(destination: &Destination, token: &str, report: Report) -> Passed {
    let heartbeat = Heartbeat {
        token: token.to_owned(),
        report,
    };

    let answer = async {
        let body = destination.keys.seal(&serde_json::to_vec(&heartbeat)?);
        let response = signed(&destination.address, &destination.keys, "heartbeat", body)
            .timeout(10.seconds())
            .await?;
        if response.status().as_u16() != 200 {
            return Err(laravel::Error::msg("the new server refused a heartbeat"));
        }
        let opened = destination
            .keys
            .open(response.bytes())
            .map_err(|_| laravel::Error::msg("the answer to a heartbeat was not sealed with the pairing code"))?;

        Ok::<Value, laravel::Error>(serde_json::from_slice(&opened)?)
    }
    .await;

    match answer {
        Ok(answer) if answer["found"] == true => Passed::Recorded,
        Ok(_) => Passed::Unknown,
        Err(_) => Passed::Lost,
    }
}

/// Sends a mail provider's webhook on as it came, for the new server to check the signature itself. Anything but the
/// new server's own answer has the provider try again.
pub async fn pass_on_mail_webhook(destination: &Destination, request: &Request, body: &[u8]) -> StatusCode {
    let address = destination.address.trim_end_matches('/');
    let mut passing = client::post(format!("{address}{}", request.path()))
        .header(PASSED_ON, "1")
        .timeout(10.seconds())
        .body(body.to_vec(), "application/json");
    for name in SIGNATURE_HEADERS {
        if let Some(value) = request.header(name) {
            passing = passing.header(name, value);
        }
    }

    match passing.await {
        Ok(response) => StatusCode::from_u16(response.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

/// Records a heartbeat the other server passed on and says whether its monitor exists here.
pub async fn receive_heartbeat(keys: &Keys, request: &Request) -> laravel::Result<Value> {
    let body = request.content().map(|body| body.as_ref()).unwrap_or_default();
    let Some(heartbeat) = keys
        .open(body)
        .ok()
        .and_then(|opened| serde_json::from_slice::<Heartbeat>(&opened).ok())
    else {
        laravel::abort!(404);
    };

    let monitor = Monitor::query()
        .filter(Monitor::push_token.eq(&heartbeat.token))
        .first()
        .await?;
    let found = monitor.is_some();

    if let Some(monitor) = monitor {
        heartbeats::receive(monitor, heartbeat.report).await?;
    }

    Ok(json!({ "found": found }))
}

/// A public page as the new server shows it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub status: u16,
    pub content_type: String,
    pub is_inertia: bool,
    pub body: String,
}

impl Page {
    /// Gives the page the address its visitor asked for. The browser takes over the URL in the page
    /// and refreshes it from there, and `/status/{slug}` does not exist on a custom domain.
    fn shown_at(mut self, address: &str) -> Self {
        const DATA: &str = r#"type="application/json">"#;

        let data = if self.is_inertia {
            Some(0..self.body.len())
        } else {
            self.body.find(DATA).and_then(|at| {
                let start = at + DATA.len();
                let length = self.body[start..].find("</script>")?;

                Some(start..start + length)
            })
        };

        if let Some(data) = data
            && let Ok(mut page) = serde_json::from_str::<Value>(&self.body[data.clone()])
            && page["url"].is_string()
        {
            page["url"] = address.into();
            // Escaped as Inertia does, so nothing in the page can end the script it is in.
            self.body.replace_range(data, &page.to_string().replace('<', "\\u003c"));
        }

        self
    }
}

/// Whether a path has dots that lead out of it once the address it is asked for at is resolved.
pub fn climbs(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|part| matches!(part.to_ascii_lowercase().replace("%2e", ".").as_str(), "." | ".."))
}

/// Whether a path is about one subscriber, whose address and choices are nobody else's business.
pub fn is_private(path: &str) -> bool {
    path.contains("/subscription/")
}

/// Fetches a status page or badge from the new server, so visitors who still reach this one see
/// what is true now. These pages are public, so they are fetched as any visitor would. The route
/// is where the page lives on the new server, also when the visitor asked for it on its own domain.
pub async fn page(destination: &Destination, request: &Request, route: &Uri) -> laravel::Result<Page> {
    let page = fetch(destination, request, route).await?;

    Ok(match request.uri().path_and_query() {
        Some(asked) if request.uri() != route => page.shown_at(asked.as_str()),
        _ => page,
    })
}

async fn fetch(destination: &Destination, request: &Request, route: &Uri) -> laravel::Result<Page> {
    let path = route
        .path_and_query()
        .map_or_else(|| route.path().to_owned(), |path| path.as_str().to_owned());
    let headers: Vec<(&str, String)> = INERTIA_HEADERS
        .iter()
        .filter_map(|name| Some((*name, request.header(*name)?.to_owned())))
        .collect();
    let key = format!(
        "move:page:{}",
        hex::encode(Sha256::digest(format!("{path}\n{headers:?}").as_bytes()))
    );

    // What someone did to their own subscription has to show at once too.
    let is_shared = !is_private(route.path());

    if is_shared && let Some(page) = cache::get::<Page>(&key).await? {
        return Ok(page);
    }

    let mut asking = client::get(format!("{}{path}", destination.address))
        .header(PASSED_ON, "1")
        .timeout(10.seconds());
    for (name, value) in headers {
        asking = asking.header(name, value);
    }
    let response = asking.await?;

    let page = Page {
        status: response.status().as_u16(),
        content_type: response
            .header("content-type")
            .unwrap_or("text/html; charset=utf-8")
            .to_owned(),
        is_inertia: response.header("x-inertia").is_some(),
        body: String::from_utf8_lossy(response.bytes()).into_owned(),
    };

    if is_shared && page.status == 200 {
        cache::put(&key, &page, PAGE_SECONDS.seconds()).await?;
    }

    Ok(page)
}

/// Which server of a move a request may come from.
#[derive(Clone, Copy, PartialEq)]
pub enum Peer {
    /// The other server of a move that is done and not closed, whichever of the two this one is.
    Either,
    /// The server this one took over from. A server that was left takes nothing that is passed
    /// on, or a wrong address would have it answer its own heartbeats.
    Left,
    /// The other server of a move, done or not.
    Paired,
}

async fn peer_keys(peer: Peer) -> laravel::Result<Option<Keys>> {
    let link = match peer {
        Peer::Paired => Link::paired().await?,
        Peer::Either | Peer::Left => Link::arrived().await?,
    };
    if let Some(link) = link {
        return Ok(link.keys().ok());
    }
    if peer == Peer::Left {
        return Ok(None);
    }

    Ok(destination().await?.map(|destination| destination.keys))
}

/// Proves that a request comes from the other server of this move. Anything else gets the same
/// answer as when there is no move.
pub async fn authenticate(request: &Request, peer: Peer) -> laravel::Result<Keys> {
    let Some(keys) = peer_keys(peer).await? else {
        laravel::abort!(404);
    };
    let Some(moment) = moves::signed_at(&keys, request) else {
        laravel::abort!(404);
    };
    if !moves::is_fresh(moment, request).await? {
        laravel::abort!(404);
    }

    Ok(keys)
}

/// Who answers at a name the installation is reached on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Answers {
    /// This server, which does the work.
    Here,
    /// The server that was left, which passes things on.
    There,
    /// Nobody who knows this move.
    Nobody,
}

/// Where one name points right now.
#[derive(Debug, Serialize)]
pub struct Arrival {
    pub name: String,
    pub is_status_page: bool,
    pub answers: Answers,
    pub addresses: Vec<String>,
    /// How long resolvers may keep the answer they have, which is how long a change takes to be seen.
    pub ttl_seconds: Option<u64>,
}

/// Asks at every name the installation is reached on which server answers there, so the person
/// moving sees when DNS has changed and the old server can go.
pub async fn arrivals(link: &Link) -> laravel::Result<Vec<Arrival>> {
    // An old server that never heard the takeover worked answers nothing; tell it now.
    takeover::confirm(link).await?;

    let keys = link.keys()?;
    let mut arrivals = vec![arrival(&keys, host_of(&link.from), vec![link.from.clone()], false).await];

    let domains = StatusPage::query()
        .filter(StatusPage::custom_domain.is_not_null())
        .order_by(StatusPage::custom_domain.asc())
        .get()
        .await?;
    for domain in domains.into_iter().filter_map(|page| page.custom_domain) {
        let ways = vec![format!("https://{domain}"), format!("http://{domain}")];
        arrivals.push(arrival(&keys, domain, ways, true).await);
    }

    Ok(arrivals)
}

async fn arrival(keys: &Keys, name: String, ways: Vec<String>, is_status_page: bool) -> Arrival {
    let (addresses, ttl_seconds) = resolve(&name).await;
    let mut answers = Answers::Nobody;

    for way in ways {
        if let Some(found) = who_answers(keys, &way).await {
            answers = found;
            break;
        }
    }

    Arrival {
        name,
        is_status_page,
        answers,
        addresses,
        ttl_seconds,
    }
}

async fn who_answers(keys: &Keys, address: &str) -> Option<Answers> {
    match role_at(keys, address).await?.as_str() {
        "active" => Some(Answers::Here),
        "retired" => Some(Answers::There),
        _ => None,
    }
}

/// The role of the server that answers at an address, if it holds the pairing code.
async fn role_at(keys: &Keys, address: &str) -> Option<String> {
    let response = signed(address, keys, "arrival", b"{}".to_vec())
        .timeout(8.seconds())
        .await
        .ok()?;
    let opened = keys.open(response.bytes()).ok()?;
    let answer: Value = serde_json::from_slice(&opened).ok()?;

    answer["role"].as_str().map(str::to_owned)
}

/// Whether the server that waits to take over answers at an address. This server asks before it
/// hands its work over, because that address is where it passes things on afterwards.
pub async fn reaches(keys: &Keys, address: &str) -> bool {
    let is_web_address = address.starts_with("http://") || address.starts_with("https://");

    is_web_address && role_at(keys, address).await.as_deref() == Some("standby")
}

async fn resolve(name: &str) -> (Vec<String>, Option<u64>) {
    if let Ok(address) = name.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return (vec![address.to_string()], None);
    }

    // A fresh resolver, so the answer is what DNS says now and not what was remembered.
    let Ok(resolver) = Resolver::builder_tokio().and_then(|builder| builder.build()) else {
        return (Vec::new(), None);
    };
    let Ok(Ok(lookup)) = task::timeout(4.seconds(), resolver.lookup_ip(name)).await else {
        return (Vec::new(), None);
    };

    let ttl = lookup.valid_until().saturating_duration_since(Instant::now()).as_secs();

    (lookup.iter().map(|address| address.to_string()).collect(), Some(ttl))
}

/// What this server says to the other one when it asks who is here.
pub async fn introduce() -> laravel::Result<Value> {
    Ok(json!({ "role": installation::role().await? }))
}

/// Closes the move: the servers stop passing things on and forget the pairing code. The other
/// server is told when it can be reached, and closes by itself after [`RELAY_DAYS`] when it cannot.
pub async fn close() -> laravel::Result<bool> {
    if let Some(link) = Link::arrived().await? {
        let _ = takeover::ask(&link, "closure", "{}").await;
    } else if let Some(destination) = destination().await? {
        let _ = signed(&destination.address, &destination.keys, "closure", b"{}".to_vec())
            .timeout(8.seconds())
            .await;
    }

    close_here().await
}

/// Closes this server's side of the move, without telling the other.
pub async fn close_here() -> laravel::Result<bool> {
    if Link::arrived().await?.is_some() {
        Link::forget().await?;
    } else if let Some(destination) = destination().await? {
        forget_code(destination.server_move).await?;
    } else {
        return Ok(false);
    }

    logs::record(Event::MoveClosed).await?;

    Ok(true)
}

async fn forget_code(mut server_move: ServerMove) -> laravel::Result<()> {
    update!(server_move { code: None::<String> }).await?;

    Ok(())
}

fn signed(address: &str, keys: &Keys, route: &str, body: Vec<u8>) -> client::PendingRequest {
    let path = format!("/api/move/{route}");
    let moment = laravel::now().timestamp().as_second();
    let nonce = Uuid::new_v4().to_string();
    let signature = keys.sign("POST", &path, moment, &nonce, &body);

    client::post(format!("{}{path}", address.trim_end_matches('/')))
        .header("x-move-time", moment.to_string())
        .header("x-move-nonce", nonce)
        .header("x-move-signature", signature)
        .body(body, "application/octet-stream")
}
