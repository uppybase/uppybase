use laravel::prelude::*;
use serde_json::json;

use crate::actions::installation;
use crate::actions::takeover::{self, Link};

/// Checks every monitor once from this server, to find what will not work from here before it matters.
pub async fn store() -> laravel::Result<Response> {
    // Only a copy rehearses: on the server that does the work, the monitors' own results say the same.
    if Link::current().await?.is_none() || installation::is_active().await? {
        laravel::abort!(404);
    }

    Ok(Json(json!({ "monitors": takeover::rehearse().await? })).into_response())
}
