use laravel::db;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections;
use crate::actions::offboarding;
use crate::http::handlers::monitors;
use crate::http::toast;
use crate::models::MonitorGroup;

#[laravel::input]
#[validate(authenticated)]
pub struct CompletionForm {
    /// The fingerprint of what the group had when whoever asks for this looked.
    #[validate(required, max_length(64))]
    seen: String,
    /// The name of the group, typed to confirm.
    #[validate(required, max_length(64))]
    name: String,
}

/// Deletes the group with all that is about it alone.
pub async fn store(monitor_group: MonitorGroup, Valid(form): Valid<CompletionForm>) -> laravel::Result<Redirect> {
    if form.name.trim() != monitor_group.name.trim() {
        invalid!(name => "Type the name of the group exactly as it is.");
    }

    let name = monitor_group.name.clone();
    let is_done = db::transaction(async |_| {
        let entry = logs::record(Event::GroupOffboarded).on(&monitor_group);
        let (holdings, is_done) = Box::pin(offboarding::finish(monitor_group, &form.seen)).await?;

        entry
            .with("count", holdings.monitors.len())
            .with("names", monitor_selections::names(&holdings.monitors))
            .with("services", holdings.services.own.len())
            .with("status_pages", holdings.pages.own.len())
            .with("maintenance", holdings.windows.own.len())
            .with("channels", holdings.channels.own.len())
            .await?;

        Ok(is_done)
    })
    .await?;

    match is_done {
        true => toast::success("group_offboarded", &name)?,
        false => toast::info("group_offboarding_deleting", &name)?,
    }

    Ok(redirect!(monitors::index))
}
