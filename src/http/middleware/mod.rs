mod custom_domains;
mod handle_inertia_requests;
mod job_output;

use laravel::auth::Auth;
use laravel::http::middleware::Throttle;
use laravel::http::{Method, Next, StatusCode, middleware};
use laravel::inertia::Inertia;
use laravel::prelude::*;

pub use custom_domains::{host_of, serve_custom_domains};
pub use handle_inertia_requests::HandleInertiaRequests;
pub use job_output::{JobOutput, read_job_output};

use crate::actions::heartbeats::Report;
use crate::actions::installation;
use crate::actions::logs::Actor;
use crate::actions::relay::{self, Passed};
use crate::config::api::Api;
use crate::http::handlers::heartbeats::told;
use crate::http::handlers::subscriptions;
use crate::models::{ApiAccess, ApiKey, User};

/// Encrypts the pages kept in the browser history, so they cannot be read back after signing out.
///
/// Browsers only offer encryption on HTTPS and localhost. Asked to encrypt anywhere else, Inertia
/// never finishes the page and stops showing new data. Browsers send `Sec-Fetch-Site` in those same
/// places only, also when a proxy that is not trusted hides that the visit used HTTPS.
#[middleware]
pub async fn encrypt_history(inertia: Inertia, request: Request, next: Next) -> laravel::Result<Response> {
    let is_offered = request.header("sec-fetch-site").is_some_and(|site| !site.is_empty());
    inertia.encrypt_history(is_offered || request.is_secure());

    Ok(next.run(request).await)
}

/// Lets only admins through. It runs after authentication, so a missing user is already handled.
#[middleware]
pub async fn require_admin(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    if !auth.user().await?.is_some_and(|user| user.is_admin()) {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

/// Lets through only API keys that may change things. It runs after the API key guard.
#[middleware]
pub async fn require_write_access(auth: Auth<ApiKey>, request: Request, next: Next) -> laravel::Result<Response> {
    let Some(key) = auth.user().await? else {
        laravel::abort!(403);
    };

    if !key.can_write().await? {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

/// Keeps API keys that may only do maintenance out. It covers every route of the API, so one that is added later is
/// closed to them until it says otherwise.
#[middleware]
pub async fn refuse_maintenance_keys(auth: Auth<ApiKey>, request: Request, next: Next) -> laravel::Result<Response> {
    if auth
        .user()
        .await?
        .is_none_or(|key| key.access == ApiAccess::Maintenance)
    {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

/// Lets through API keys that may do maintenance. What a limited one may do there is up to the handler.
#[middleware]
pub async fn require_maintenance_access(auth: Auth<ApiKey>, request: Request, next: Next) -> laravel::Result<Response> {
    let Some(key) = auth.user().await? else {
        laravel::abort!(403);
    };

    if !key.can_maintain().await? {
        laravel::abort!(403);
    }

    Ok(next.run(request).await)
}

/// Notes who is signed in, so the log entries this request leads to say who did it. It runs after authentication.
#[middleware]
pub async fn identify_user(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    if let Some(user) = auth.user().await? {
        Actor::user(&user, request.ip()).remember();
    }

    Ok(next.run(request).await)
}

/// The same for the API key a request came in with. It runs after the API key guard.
#[middleware]
pub async fn identify_api_key(auth: Auth<ApiKey>, request: Request, next: Next) -> laravel::Result<Response> {
    if let Some(key) = auth.user().await? {
        Actor::api_key(&key, request.ip()).remember();
    }

    Ok(next.run(request).await)
}

/// Holds each API key to a number of requests per minute, counted apart for reads and writes, so a
/// script that creates a thousand monitors can still read back what it did. It runs after the API key guard.
#[middleware]
pub async fn throttle_api_key(request: Request, next: Next) -> laravel::Result<Response> {
    let config = laravel::config();
    let limits = config.section::<Api>();
    // A preview writes nothing, though it is sent with a POST for the size of what it is about...
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD) || request.path() == "/api/v1/apply/preview";
    let throttle = match is_read {
        true => Throttle::per_minute(limits.reads_per_minute.get()).bucket("api-reads"),
        false => Throttle::per_minute(limits.writes_per_minute.get()).bucket("api-writes"),
    };

    throttle.handle(request, next).await
}

/// What still answers while this server's database is being replaced by a copy.
const OPEN_DURING_A_COPY: [&str; 4] = ["/up", "/api/move/progress", "/build/", "/favicon"];

/// Answers in plain words while a copy replaces the database, when a page would otherwise fail
/// half way on a table that is not there for a moment.
#[middleware]
pub async fn wait_out_a_copy(request: Request, next: Next) -> laravel::Result<Response> {
    let is_open = OPEN_DURING_A_COPY.iter().any(|path| request.path().starts_with(path));

    if is_open || !installation::is_held().await? {
        return Ok(next.run(request).await);
    }

    let message = "This server is copying an installation from another server. Try again in a moment.";

    if request.path().starts_with("/api/v1/") {
        return Ok(Json(serde_json::json!({ "message": message }))
            .with_status(StatusCode::SERVICE_UNAVAILABLE)
            .with_headers([("Retry-After", "5")])
            .into_response());
    }

    Ok(format!("{message}\n")
        .with_status(StatusCode::SERVICE_UNAVAILABLE)
        .with_headers([("Retry-After", "5")])
        .into_response())
}

/// On a server that was left by a move, sends on what still reaches it while DNS changes: heartbeats
/// and status pages go to the server that does the work now, and the REST API says where it went.
/// It runs after the custom domains, so a page on its own domain is passed on too.
#[middleware]
pub async fn pass_on_after_a_move(request: Request, next: Next) -> laravel::Result<Response> {
    // `Request::uri` is what the visitor asked for: `/` on a custom domain, which only the route turns into a page.
    let request = request.into_http();
    let route = request.uri().clone();
    let request = Request::from_http(request);

    let path = route.path().to_owned();
    let is_read = matches!(*request.method(), Method::GET | Method::HEAD);
    let is_heartbeat = path.starts_with("/api/push/");
    let is_api = path.starts_with("/api/v1/");
    let is_page = is_read && path.starts_with("/status/") && !relay::climbs(&path);

    // A page the other server asked for on behalf of a visitor is answered here, whatever the addresses say.
    let is_passed_on = request.header(relay::PASSED_ON).is_some();

    if !(is_heartbeat || is_api || is_page) || is_passed_on {
        return Ok(next.run(request).await);
    }
    let Some(destination) = relay::destination().await? else {
        return Ok(next.run(request).await);
    };

    if is_heartbeat {
        let mut parts = path.trim_start_matches("/api/push/").splitn(2, '/');
        let token = parts.next().unwrap_or_default();
        let Some(report) = Report::named(parts.next()) else {
            laravel::abort!(404);
        };
        let report = told(report, &request).await?;

        return Ok(match relay::pass_on_heartbeat(&destination, token, report).await {
            Passed::Recorded => Json(serde_json::json!({ "ok": true })).into_response(),
            Passed::Unknown => Err(laravel::abort(404))?,
            Passed::Lost => moved_and_unreachable(),
        });
    }

    if is_api {
        return Ok(Json(serde_json::json!({
            "message": "This installation moved to another server and its DNS has not followed yet. Try again later.",
        }))
        .with_status(StatusCode::SERVICE_UNAVAILABLE)
        .with_headers([("Retry-After", "300")])
        .into_response());
    }

    let Ok(page) = relay::page(&destination, &request, &route).await else {
        return Ok(moved_and_unreachable());
    };
    let status = StatusCode::from_u16(page.status).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut headers = vec![("Content-Type", page.content_type), ("Vary", "X-Inertia".to_owned())];
    if page.is_inertia {
        headers.push(("X-Inertia", "true".to_owned()));
    }
    if relay::is_private(&path) {
        headers.extend(subscriptions::PRIVATE.map(|(name, value)| (name, value.to_owned())));
    }
    // The new server asks for a full reload when its assets differ; that reload must come back here.
    if status == StatusCode::CONFLICT {
        headers.push(("X-Inertia-Location", request.full_url()));
    }

    Ok(page.body.with_status(status).with_headers(headers).into_response())
}

// A 503 and not a quiet success: a script that sends heartbeats must notice that this one got nowhere.
fn moved_and_unreachable() -> Response {
    "This installation moved to another server, which did not answer. Try again in a moment.\n"
        .with_status(StatusCode::SERVICE_UNAVAILABLE)
        .with_headers([("Retry-After", "30")])
        .into_response()
}
