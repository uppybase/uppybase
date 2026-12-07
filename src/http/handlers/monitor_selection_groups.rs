use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::http::handlers::monitor_selections;
use crate::http::toast;
use crate::models::Monitor;

#[laravel::input]
#[validate(authenticated)]
pub struct GroupChoice {
    #[validate(required, max_items(500))]
    monitor_ids: Vec<Uuid>,
    /// The group by name, created when it is new. Empty takes the monitors out of their group.
    #[validate(max_length(64))]
    group: Option<String>,
}

pub async fn update(Valid(choice): Valid<GroupChoice>) -> laravel::Result<Redirect> {
    let group_id = groups::resolve(choice.group.as_deref()).await?;
    let monitors = Monitor::query()
        .filter(Monitor::id.is_in(&choice.monitor_ids))
        .get()
        .await?;
    let moved = update!(Monitor::query().filter(Monitor::id.is_in(&choice.monitor_ids)) { group_id }).await?;

    logs::record(Event::MonitorsGrouped)
        .with("count", moved)
        .with("group", &choice.group)
        .with("names", monitor_selections::names(&monitors))
        .await?;
    toast::success("monitors_grouped", &moved.to_string())?;

    Ok(Redirect::back())
}
