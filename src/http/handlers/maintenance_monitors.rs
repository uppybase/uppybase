use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::{MaintenanceWindow, Monitor};

/// The monitors of a window that were chosen one by one, for a list that only says how many there are.
pub async fn index(maintenance_window: MaintenanceWindow) -> laravel::Result<Json<Vec<Value>>> {
    let monitors = maintenance_window
        .monitors()
        .query()
        .with(Monitor::group)
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;

    Ok(Json(
        monitors
            .iter()
            .map(|monitor| {
                json!({
                    "id": monitor.id,
                    "name": monitor.name,
                    "group": monitor.group.as_ref().map(|group| &group.name),
                })
            })
            .collect(),
    ))
}
