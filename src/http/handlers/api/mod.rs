pub mod announcements;
pub mod applies;
pub mod apply_previews;
pub mod backups;
pub mod by_key;
pub mod check_results;
pub mod configurations;
pub mod environments;
pub mod filters;
pub mod groups;
pub mod incident_resolutions;
pub mod incident_updates;
pub mod incidents;
pub mod maintenance_completions;
pub mod maintenance_extensions;
pub mod maintenance_previews;
pub mod maintenance_renewals;
pub mod maintenance_windows;
pub mod monitor_incidents;
pub mod monitor_pauses;
pub mod monitor_uptime;
pub mod monitors;
pub mod notification_channel_tests;
pub mod notification_channels;
pub mod openapi;
pub mod references;
pub mod service_incidents;
pub mod service_mutes;
pub mod service_pauses;
pub mod services;
pub mod status_pages;
pub mod tags;

use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

/// Refuses a name that must be unique and says which object has it, so a script can go on with that one.
fn name_taken(message: &str, id: Uuid) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "message": message, "id": id }))).into_response()
}
