use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::monitors;
use crate::http::toast;
use crate::models::{Monitor, MonitorGroup};

pub async fn store(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    monitors::pause(&members(&monitor_group).await?).await?;

    logs::record(Event::GroupPaused).on(&monitor_group).await?;
    toast::warning("group_paused", &monitor_group.name)?;

    Ok(Redirect::back())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    monitors::resume(&members(&monitor_group).await?).await?;

    logs::record(Event::GroupResumed).on(&monitor_group).await?;
    toast::success("group_resumed", &monitor_group.name)?;

    Ok(Redirect::back())
}

async fn members(group: &MonitorGroup) -> laravel::Result<Vec<Uuid>> {
    Monitor::query()
        .filter(Monitor::group_id.eq(group.id))
        .pluck(Monitor::id)
        .await
}
