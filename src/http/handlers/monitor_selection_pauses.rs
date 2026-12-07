use laravel::model::update;
use laravel::prelude::*;

use crate::http::handlers::monitor_selections::MonitorSelection;
use crate::http::toast;
use crate::models::Monitor;

pub async fn store(Valid(selection): Valid<MonitorSelection>) -> laravel::Result<Redirect> {
    let paused = update!(Monitor::query().filter(Monitor::id.is_in(&selection.monitor_ids)) { paused: true }).await?;

    toast::warning("monitors_paused", &paused.to_string())?;

    Ok(Redirect::back())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn destroy(Valid(selection): Valid<MonitorSelection>) -> laravel::Result<Redirect> {
    let resumed =
        update!(Monitor::query().filter(Monitor::id.is_in(&selection.monitor_ids) & Monitor::paused.eq(true)) {
            paused: false,
            next_check_at: laravel::now(),
        })
        .await?;

    toast::success("monitors_resumed", &resumed.to_string())?;

    Ok(Redirect::back())
}
