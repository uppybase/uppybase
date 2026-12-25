use laravel::axum::extract::OriginalUri;
use laravel::axum::http::Uri;
use laravel::http::{Method, Next, StatusCode, header, middleware};
use laravel::prelude::*;

use crate::actions::takeover;
use crate::models::StatusPage;

/// Public files a status page loads from its own host.
const PAGE_ASSETS: [&str; 2] = ["/favicon.svg", "/favicon.ico"];

/// Decides which hosts the app answers, in place of the framework's `TrustHosts`, whose fixed list
/// can't know the custom domains stored in the database.
///
/// The app's own host and its subdomains get the whole app. A status page's custom domain gets
/// that page at `/`, its feed, its subscriptions, its badges and its assets, and nothing else. Any other host is rejected, so a forged
/// `Host` can't poison the absolute URLs the app builds from it. Heartbeats are the exception: the
/// scripts that send them often reach the app on an internal address, and the answer holds no URL. Unlike `TrustHosts`, the check
/// also runs in `testing`, so the test suite covers it; only `local` answers every host.
#[middleware]
pub async fn serve_custom_domains(request: Request, next: Next) -> laravel::Result<Response> {
    let host = request.host().to_ascii_lowercase();
    let config = laravel::config();
    let app_host = host_of(&config.app.url);

    // The servers of a move find each other on whatever name reaches them, and prove who they are by signing.
    let asks_no_host = request.path().starts_with("/api/push/") || request.path().starts_with("/api/move/");

    if host == app_host || asks_no_host {
        return Ok(next.run(request).await);
    }

    match StatusPage::custom_domains().await?.remove(&host) {
        Some(Some(slug)) => return serve_status_page(request, next, &slug).await,
        Some(None) => return Err(laravel::abort(404)),
        None => {}
    }

    // After a move the old server still sends visitors' pages to the address this one took over on.
    let is_known = is_subdomain(&host, &app_host)
        || config.app.env.is_local()
        || takeover::announced_host().await?.as_deref() == Some(host.as_str());

    Ok(if is_known {
        next.run(request).await
    } else {
        unknown_host(&host, &config.app.url)
    })
}

/// Opening the app on an address other than `APP_URL` is the usual first-run mistake, so the answer says
/// how to fix it. Plain text, because `host` is whatever the client sent.
fn unknown_host(host: &str, app_url: &str) -> Response {
    format!(
        "uppybase is set up for {app_url}, not for {host}.\n\n\
         Open {app_url}, or set APP_URL to the address you use and restart uppybase.\n"
    )
    .with_status(StatusCode::BAD_REQUEST)
    .into_response()
}

/// Paths the admin app owns 404 rather than redirect to `/`, so a custom domain doesn't even
/// reveal which of them exist. Cookies are dropped both ways: nothing on this host needs them, and
/// none can be planted for a host that shares a parent domain with the app.
async fn serve_status_page(request: Request, next: Next, slug: &str) -> laravel::Result<Response> {
    let is_page = is_part_of_page(request.method(), request.path());
    let is_asset = request.path().starts_with("/build/") || PAGE_ASSETS.contains(&request.path());

    if !is_page && !is_asset {
        return Err(laravel::abort(404));
    }

    let mut request = request.into_http();
    request.headers_mut().remove(header::COOKIE);

    // Only the route changes: the request's path, and so the page URL Inertia reloads, stay as they were.
    if is_page {
        let original = request.uri().clone();
        request.extensions_mut().get_or_insert_with(|| OriginalUri(original));

        let mut uri = request.uri().clone().into_parts();
        let query = uri
            .path_and_query
            .as_ref()
            .and_then(|path| path.query())
            .map(|query| format!("?{query}"));
        let path = request.uri().path().trim_end_matches('/');
        uri.path_and_query = Some(format!("/status/{slug}{path}{}", query.unwrap_or_default()).parse()?);
        *request.uri_mut() = Uri::from_parts(uri)?;
    }

    let mut response = next.run(Request::from_http(request)).await;
    response.headers_mut().remove(header::SET_COOKIE);

    Ok(response)
}

/// Exactly what a page answers on its own domain, by the paths it has under `/status/{slug}`.
fn is_part_of_page(method: &Method, path: &str) -> bool {
    let is_read = matches!(*method, Method::GET | Method::HEAD);
    let is_write = *method == Method::POST;
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();

    match parts[..] {
        [""] | ["feed.xml"] => is_read,
        [.., "badge.svg"] => is_read,
        ["subscribers"] => is_write,
        ["subscription", token] => is_read && !token.is_empty(),
        ["subscription", token, "cancellation"] => (is_read || is_write) && !token.is_empty(),
        ["subscription", token, "confirmation"] => is_write && !token.is_empty(),
        _ => false,
    }
}

/// The lowercased host of a URL such as `APP_URL`, without its scheme or port.
pub fn host_of(url: &str) -> String {
    let authority = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = authority.split(['/', '?', '#']).next().unwrap_or_default();

    authority.parse::<laravel::axum::http::uri::Authority>().map_or_else(
        |_| authority.to_ascii_lowercase(),
        |authority| authority.host().to_ascii_lowercase(),
    )
}

fn is_subdomain(host: &str, parent: &str) -> bool {
    host.strip_suffix(parent)
        .and_then(|subdomain| subdomain.strip_suffix('.'))
        .is_some_and(|subdomain| !subdomain.is_empty())
}
