use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::http::toast;
use crate::models::Monitor;

#[laravel::input]
#[validate(authenticated)]
pub struct GroupChoice {
    selection: Selection,
    /// The group by name, created when it is new. Empty takes the monitors out of their group.
    #[validate(max_length(64))]
    group: Option<String>,
}

pub async fn update(Valid(choice): Valid<GroupChoice>) -> laravel::Result<Redirect> {
    let moved = db::transaction(async |_| {
        let monitors = choice.selection.hold().await?;
        let group_id = groups::resolve(choice.group.as_deref()).await?;
        let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
        let moved = update!(Monitor::query().filter(Monitor::id.is_in(ids)) { group_id }).await?;
        logs::record(Event::MonitorsGrouped)
            .with("count", moved)
            .with("group", &choice.group)
            .with("names", monitor_selections::names(&monitors))
            .await?;

        Ok(moved)
    })
    .await?;
    toast::success("monitors_grouped", &moved.to_string())?;

    Ok(Redirect::back())
}
