mod custom_domains;
mod handle_inertia_requests;

use laravel::auth::Auth;
use laravel::http::{Next, StatusCode, middleware};
use laravel::prelude::*;

pub use custom_domains::{host_of, serve_custom_domains};
pub use handle_inertia_requests::HandleInertiaRequests;

use crate::actions::installation;
use crate::actions::logs::Actor;
use crate::models::{ApiKey, User};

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

    Ok(
        "This server is copying an installation from another server. Try again in a moment.\n"
            .with_status(StatusCode::SERVICE_UNAVAILABLE)
            .with_headers([("Retry-After", "5")])
            .into_response(),
    )
}
