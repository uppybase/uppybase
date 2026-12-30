use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::tags::{self, TagChoice};
use crate::http::handlers::monitor_selections;
use crate::http::toast;
use crate::models::Monitor;

#[laravel::input]
#[validate(authenticated)]
pub struct TagAddition {
    #[validate(required, max_items(500))]
    monitor_ids: Vec<Uuid>,
    tag: TagChoice,
}

/// Adds one tag to every selected monitor and leaves their other tags alone.
pub async fn store(Valid(addition): Valid<TagAddition>) -> laravel::Result<Redirect> {
    let tag_ids = tags::resolve(vec![addition.tag]).await?.ids;
    let monitors = Monitor::query()
        .with(Monitor::tags)
        .filter(Monitor::id.is_in(&addition.monitor_ids))
        .get()
        .await?;

    for monitor in &monitors {
        let mut ids: Vec<Uuid> = monitor.tags.iter().map(|tag| tag.id).collect();
        for id in &tag_ids {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }

        monitor.tags().sync(&ids).await?;
    }

    logs::record(Event::MonitorsTagged)
        .with("count", monitors.len())
        .with("names", monitor_selections::names(&monitors))
        .await?;
    toast::success("monitors_tagged", &monitors.len().to_string())?;

    Ok(Redirect::back())
}
