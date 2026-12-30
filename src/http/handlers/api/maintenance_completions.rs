use laravel::prelude::*;
use serde_json::json;

use crate::actions::identity::Saved;
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self, Author};
use crate::http::handlers::api::maintenance_windows::{MaintenanceWindowResource, ensure_theirs};
use crate::models::{ApiKey, MaintenanceWindow};

/// Ends the occurrence in progress now. Work that is over already is fine as it is, so a script can always end what it
/// started; only work that has yet to begin is refused, as it would begin all the same.
pub async fn store(
    Authenticated(key): Authenticated<ApiKey>,
    maintenance_window: MaintenanceWindow,
) -> laravel::Result<Response> {
    ensure_theirs(Author::of(&key), &maintenance_window)?;

    let saved = maintenance::finish(maintenance_window).await?;

    let window = match saved {
        Saved::Unchanged(window) if window.last_ended(laravel::now().timestamp()).is_none() => {
            let message = "The maintenance window is not in progress.";

            return Ok((StatusCode::CONFLICT, Json(json!({ "message": message }))).into_response());
        }
        Saved::Unchanged(window) => window,
        Saved::Created(window) | Saved::Updated(window, _) => {
            logs::record(Event::MaintenanceFinished).on(&window).await?;

            window
        }
    };

    Ok(Json(MaintenanceWindowResource::load(window).await?).into_response())
}
