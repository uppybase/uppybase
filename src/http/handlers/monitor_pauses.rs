use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitors;
use crate::http::toast;
use crate::models::Monitor;

pub async fn store(monitor: Monitor) -> laravel::Result<Redirect> {
    monitors::pause(&[monitor.id]).await?;

    logs::record(Event::MonitorPaused).on(&monitor).await?;
    toast::warning("monitor_paused", &monitor.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(monitor: Monitor) -> laravel::Result<Redirect> {
    monitors::resume(&[monitor.id]).await?;

    logs::record(Event::MonitorResumed).on(&monitor).await?;
    toast::success("monitor_resumed", &monitor.name)?;

    Ok(Redirect::back())
}
