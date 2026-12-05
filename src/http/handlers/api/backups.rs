use laravel::prelude::*;
use serde_json::json;

use crate::actions::backups::{self as backup_actions, Refused};
use crate::http::handlers::backups::latest;
use crate::models::Backup;

const LISTED: u64 = 100;

pub async fn index() -> laravel::Result<Json<Vec<Backup>>> {
    Ok(Json(latest(LISTED).await?))
}

/// Queues a backup and answers with one pending entry per destination.
pub async fn store() -> laravel::Result<Response> {
    let response = match backup_actions::start().await {
        Ok(backups) => (StatusCode::ACCEPTED, Json(backups)).into_response(),
        Err(error) if error.is::<Refused>() => {
            (StatusCode::CONFLICT, Json(json!({ "message": error.to_string() }))).into_response()
        }
        Err(error) => return Err(error),
    };

    Ok(response)
}
