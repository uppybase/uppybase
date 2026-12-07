use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::http::handlers::monitor_selections::{self, MonitorSelection};
use crate::http::toast;
use crate::models::Monitor;

pub async fn store(Valid(selection): Valid<MonitorSelection>) -> laravel::Result<Redirect> {
    let monitors = Monitor::query()
        .filter(Monitor::id.is_in(&selection.monitor_ids))
        .get()
        .await?;
    let paused = update!(Monitor::query().filter(Monitor::id.is_in(&selection.monitor_ids)) { paused: true }).await?;

    logs::record(Event::MonitorsPaused)
        .with("count", paused)
        .with("names", monitor_selections::names(&monitors))
        .await?;
    toast::warning("monitors_paused", &paused.to_string())?;

    Ok(Redirect::back())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn destroy(Valid(selection): Valid<MonitorSelection>) -> laravel::Result<Redirect> {
    let monitors = Monitor::query()
        .filter(Monitor::id.is_in(&selection.monitor_ids) & Monitor::paused.eq(true))
        .get()
        .await?;
    let resumed =
        update!(Monitor::query().filter(Monitor::id.is_in(&selection.monitor_ids) & Monitor::paused.eq(true)) {
            paused: false,
            next_check_at: laravel::now(),
        })
        .await?;

    logs::record(Event::MonitorsResumed)
        .with("count", resumed)
        .with("names", monitor_selections::names(&monitors))
        .await?;
    toast::success("monitors_resumed", &resumed.to_string())?;

    Ok(Redirect::back())
}
