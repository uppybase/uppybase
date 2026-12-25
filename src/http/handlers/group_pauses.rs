use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::monitors;
use crate::http::toast;
use crate::models::{Monitor, MonitorGroup};

pub async fn store(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    update!(Monitor::query().filter(Monitor::group_id.eq(monitor_group.id)) { paused: true }).await?;

    logs::record(Event::GroupPaused).on(&monitor_group).await?;
    toast::warning("group_paused", &monitor_group.name)?;

    Ok(Redirect::back())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    let ids: Vec<Uuid> = Monitor::query()
        .filter(Monitor::group_id.eq(monitor_group.id))
        .get()
        .await?
        .iter()
        .map(|monitor| monitor.id)
        .collect();
    monitors::resume(&ids).await?;

    logs::record(Event::GroupResumed).on(&monitor_group).await?;
    toast::success("group_resumed", &monitor_group.name)?;

    Ok(Redirect::back())
}
