use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::monitors as monitor_actions;
use crate::http::toast;
use crate::models::Monitor;

#[laravel::input]
#[validate(authenticated)]
pub struct MonitorSelection {
    #[validate(required, max_items(500))]
    pub monitor_ids: Vec<Uuid>,
}

impl MonitorSelection {
    /// The selected monitors that still exist; one deleted while the page was open is skipped.
    pub async fn monitors(&self) -> laravel::Result<Vec<Monitor>> {
        Monitor::find_many(self.monitor_ids.clone()).await
    }
}

pub async fn destroy(Valid(selection): Valid<MonitorSelection>) -> laravel::Result<Redirect> {
    let monitors = selection.monitors().await?;
    let count = monitors.len();

    for monitor in monitors {
        monitor_actions::delete(monitor).await?;
    }

    toast::success("monitors_deleted", &count.to_string())?;

    Ok(Redirect::back())
}
