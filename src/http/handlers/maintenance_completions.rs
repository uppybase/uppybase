use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::http::toast;
use crate::models::MaintenanceWindow;

/// The work is done before the window is over: its monitors are checked again from now.
pub async fn store(maintenance_window: MaintenanceWindow) -> laravel::Result<Redirect> {
    // Finished by someone else or over by itself in the meantime: there is nothing left to end.
    if !maintenance_window.is_active() {
        return Ok(Redirect::back());
    }

    let window = maintenance::finish(maintenance_window).await?;

    logs::record(Event::MaintenanceFinished).on(&window).await?;
    toast::success("maintenance_finished", &window.title)?;

    Ok(Redirect::back())
}
