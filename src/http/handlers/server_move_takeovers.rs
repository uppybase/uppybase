use laravel::prelude::*;
use laravel::task;
use serde_json::json;

use crate::actions::takeover::{self, Kind, Link, Progress};
use crate::http::handlers::setup_moves::is_running;

/// Lets this server take the work over from the one it copies.
pub async fn store() -> laravel::Result<Response> {
    let Some(link) = Link::current().await? else {
        laravel::abort!(404);
    };
    if is_running().await? {
        laravel::abort!(409);
    }

    let address = laravel::config().app.url.trim_end_matches('/').to_owned();

    let progress = Progress::begin(Kind::Takeover).await?;

    // Not a queued job: the last copy replaces the table the queue lives in.
    task::background(async move { takeover::take_over(&link, Some(address), progress).await })?;

    Ok(Json(json!({ "started": true })).into_response())
}
