use laravel::prelude::*;
use laravel::task;
use serde_json::json;

use crate::actions::takeover::{self, Kind, Link, Progress};
use crate::http::handlers::setup_moves::is_running;

/// Copies the other server's data again, so the copy that stands by here is fresh.
pub async fn store() -> laravel::Result<Response> {
    let Some(link) = Link::current().await? else {
        laravel::abort!(404);
    };
    if is_running().await? {
        laravel::abort!(409);
    }

    let progress = Progress::begin(Kind::Copy).await?;

    task::background(async move { takeover::copy(&link, progress).await })?;

    Ok(Json(json!({ "started": true })).into_response())
}
