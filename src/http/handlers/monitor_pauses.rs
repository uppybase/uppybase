use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::toast;
use crate::models::Monitor;

pub async fn store(mut monitor: Monitor) -> laravel::Result<Redirect> {
    update!(monitor { paused: true }).await?;

    logs::record(Event::MonitorPaused).on(&monitor).await?;
    toast::warning("monitor_paused", &monitor.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(mut monitor: Monitor) -> laravel::Result<Redirect> {
    update!(monitor {
        paused: false,
        next_check_at: laravel::now()
    })
    .await?;

    logs::record(Event::MonitorResumed).on(&monitor).await?;
    toast::success("monitor_resumed", &monitor.name)?;

    Ok(Redirect::back())
}
