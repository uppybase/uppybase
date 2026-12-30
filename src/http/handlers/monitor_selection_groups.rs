use laravel::db;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::http::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct GroupChoice {
    selection: Selection,
    /// The group by name, created when it is new. Empty takes the monitors out of their group.
    #[validate(max_length(64))]
    group: Option<String>,
}

pub async fn update(Valid(choice): Valid<GroupChoice>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let monitors = choice.selection.hold().await?;
        let outcome = monitor_selections::set_group(monitors, choice.group.as_deref()).await?;
        outcome
            .log(logs::record(Event::MonitorsGrouped).with("group", &choice.group))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_grouped", &outcome)?;

    Ok(Redirect::back())
}
