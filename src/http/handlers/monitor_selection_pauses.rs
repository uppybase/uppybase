use laravel::db;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections;
use crate::http::handlers::monitor_selections::SelectionForm;
use crate::http::toast;

pub async fn store(Valid(form): Valid<SelectionForm>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let outcome = monitor_selections::pause(form.selection.hold().await?).await?;
        outcome.log(logs::record(Event::MonitorsPaused)).await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_paused", &outcome)?;

    Ok(Redirect::back())
}

pub async fn destroy(Valid(form): Valid<SelectionForm>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let outcome = monitor_selections::resume(form.selection.hold().await?).await?;
        outcome.log(logs::record(Event::MonitorsResumed)).await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_resumed", &outcome)?;

    Ok(Redirect::back())
}
