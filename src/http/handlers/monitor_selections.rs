use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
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
    let entry = logs::record(Event::MonitorsDeleted)
        .with("count", count)
        .with("names", names(&monitors));

    for monitor in monitors {
        monitor_actions::delete(monitor).await?;
    }

    entry.await?;

    toast::success("monitors_deleted", &count.to_string())?;

    Ok(Redirect::back())
}

/// Enough names to recognize a selection by in the log, without storing hundreds of them.
pub fn names(monitors: &[Monitor]) -> Vec<&str> {
    monitors.iter().take(20).map(|monitor| monitor.name.as_str()).collect()
}
