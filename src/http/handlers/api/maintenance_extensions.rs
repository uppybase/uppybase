use laravel::prelude::*;
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::http::handlers::api::maintenance_windows::MaintenanceWindowResource;
use crate::http::handlers::maintenance_extensions::ExtensionForm;
use crate::models::MaintenanceWindow;

/// Moves the end of one-off work in progress further away.
pub async fn store(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<ExtensionForm>,
) -> laravel::Result<Response> {
    let refused = if maintenance_window.recurrence.is_some() {
        Some("A repeating maintenance window cannot be extended.")
    } else if !maintenance_window.is_active() {
        Some("The maintenance window is not in progress.")
    } else {
        None
    };

    if let Some(message) = refused {
        return Ok((StatusCode::CONFLICT, Json(json!({ "message": message }))).into_response());
    }

    let window = maintenance::extend(maintenance_window, form.minutes).await?;
    logs::record(Event::MaintenanceExtended)
        .on(&window)
        .with("minutes", form.minutes)
        .await?;

    Ok(Json(MaintenanceWindowResource::load(window).await?).into_response())
}
