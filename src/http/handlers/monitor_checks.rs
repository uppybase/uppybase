use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::jobs::CheckMonitor;
use crate::models::Monitor;

/// Checks the monitor right away, on top of its schedule.
pub async fn store(monitor: Monitor) -> laravel::Result<Redirect> {
    CheckMonitor { monitor_id: monitor.id }.dispatch().await?;

    logs::record(Event::MonitorChecked).on(&monitor).await?;
    toast::info("monitor_check_started", &monitor.name)?;

    Ok(Redirect::back())
}
