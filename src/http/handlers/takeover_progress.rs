use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::takeover::Progress;

/// Where a copy or takeover stands. It reads a file and no session or table, because it is asked
/// while the database is being replaced; it says nothing a stranger could use.
pub async fn show() -> laravel::Result<Response> {
    let progress = Progress::current().await?;
    let running = progress.as_ref().is_some_and(Progress::is_running);

    Ok(Json(json!({ "progress": progress, "running": running }) as Value)
        .with_headers([("Cache-Control", "no-store")])
        .into_response())
}
