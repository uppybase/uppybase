use laravel::db;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::http::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct EnvironmentChoice {
    selection: Selection,
    /// The environment by name, created when it is new. Empty takes the monitors out of theirs.
    #[validate(max_length(32))]
    environment: Option<String>,
}

pub async fn update(Valid(choice): Valid<EnvironmentChoice>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let monitors = choice.selection.hold().await?;
        let outcome = monitor_selections::set_environment(monitors, choice.environment.as_deref()).await?;
        outcome
            .log(logs::record(Event::MonitorsEnvironmentChanged).with("environment", &choice.environment))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_environment_changed", &outcome)?;

    Ok(Redirect::back())
}
