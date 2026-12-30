use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::{monitor_selections, monitors};
use crate::http::handlers::monitor_selections::SelectionForm;
use crate::http::toast;

pub async fn store(Valid(form): Valid<SelectionForm>) -> laravel::Result<Redirect> {
    let paused = db::transaction(async |_| {
        let monitors = form.selection.hold().await?;
        let paused = monitor_selections::pause(&monitors).await?;
        logs::record(Event::MonitorsPaused)
            .with("count", paused)
            .with("names", monitor_selections::names(&monitors))
            .await?;

        Ok(paused)
    })
    .await?;
    toast::warning("monitors_paused", &paused.to_string())?;

    Ok(Redirect::back())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn destroy(Valid(form): Valid<SelectionForm>) -> laravel::Result<Redirect> {
    let resumed = db::transaction(async |_| {
        let mut monitors = form.selection.hold().await?;
        monitors.retain(|monitor| monitor.paused);
        let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
        let resumed = monitors::resume(&ids).await?;
        logs::record(Event::MonitorsResumed)
            .with("count", resumed)
            .with("names", monitor_selections::names(&monitors))
            .await?;

        Ok(resumed)
    })
    .await?;
    toast::success("monitors_resumed", &resumed.to_string())?;

    Ok(Redirect::back())
}
