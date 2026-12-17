use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance;
use crate::http::toast;
use crate::models::MaintenanceWindow;

#[laravel::input]
#[validate(authenticated)]
pub struct ExtensionForm {
    #[validate(required, between(1, 1440))]
    pub minutes: i32,
}

/// The work takes longer than planned: the window in progress ends later, so its monitors stay unchecked until then.
pub async fn store(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<ExtensionForm>,
) -> laravel::Result<Redirect> {
    // A repeating window keeps its schedule, and one that is over has nothing left to stretch.
    if maintenance_window.recurrence.is_some() || !maintenance_window.is_active() {
        return Ok(Redirect::back());
    }

    let window = maintenance::extend(maintenance_window, form.minutes).await?;

    logs::record(Event::MaintenanceExtended)
        .on(&window)
        .with("minutes", form.minutes)
        .await?;
    toast::success("maintenance_extended", &window.title)?;

    Ok(Redirect::back())
}
