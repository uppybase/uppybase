use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::http::handlers::api::maintenance_windows::MaintenanceWindowResource;
use crate::http::handlers::maintenance_extensions::ExtensionForm;
use crate::models::MaintenanceWindow;

/// Moves the end of one-off work in progress further away.
pub async fn store(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<ExtensionForm>,
) -> laravel::Result<Json<MaintenanceWindowResource>> {
    let window = maintenance::extend(maintenance_window, form.minutes).await?;
    logs::record(Event::MaintenanceExtended)
        .on(&window)
        .with("minutes", form.minutes)
        .await?;

    Ok(Json(MaintenanceWindowResource::load(window).await?))
}
