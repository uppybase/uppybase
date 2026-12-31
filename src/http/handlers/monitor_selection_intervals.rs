use laravel::db;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::http::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct IntervalChoice {
    selection: Selection,
    /// Up to a day, and up to 31 days for a push monitor. A monitor this does not suit is skipped.
    #[validate(required, between(20, 2678400), label = "interval")]
    interval_seconds: i32,
}

pub async fn update(Valid(choice): Valid<IntervalChoice>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let monitors = choice.selection.hold().await?;
        let outcome = monitor_selections::set_interval(monitors, choice.interval_seconds).await?;
        outcome
            .log(logs::record(Event::MonitorsIntervalChanged).with("interval_seconds", choice.interval_seconds))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_interval_changed", &outcome)?;

    Ok(Redirect::back())
}
