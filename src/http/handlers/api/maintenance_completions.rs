use laravel::prelude::*;
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::http::handlers::api::maintenance_windows::MaintenanceWindowResource;
use crate::models::MaintenanceWindow;

/// Ends the occurrence in progress now.
pub async fn store(maintenance_window: MaintenanceWindow) -> laravel::Result<Response> {
    if !maintenance_window.is_active() {
        let message = "The maintenance window is not in progress.";

        return Ok((StatusCode::CONFLICT, Json(json!({ "message": message }))).into_response());
    }

    let window = maintenance::finish(maintenance_window).await?;
    logs::record(Event::MaintenanceFinished).on(&window).await?;

    Ok(Json(MaintenanceWindowResource::load(window).await?).into_response())
}
