use laravel::db;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::actions::tags::{self, TagChoice};
use crate::http::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct TagAddition {
    selection: Selection,
    tag: TagChoice,
}

#[laravel::input]
#[validate(authenticated)]
pub struct TagRemoval {
    selection: Selection,
    /// The tag by name.
    #[validate(required, max_length(32))]
    tag: String,
}

/// Adds one tag to every selected monitor and leaves their other tags alone.
pub async fn store(Valid(addition): Valid<TagAddition>) -> laravel::Result<Redirect> {
    let name = addition.tag.name.clone();
    let outcome = db::transaction(async |_| {
        let monitors = addition.selection.hold().await?;
        let Some(tag_id) = tags::resolve(vec![addition.tag]).await?.ids.first().copied() else {
            invalid!("tag.name" => "The name field is required.");
        };
        let outcome = monitor_selections::add_tag(monitors, tag_id).await?;
        outcome
            .log(logs::record(Event::MonitorsTagged).with("tag", name.trim()))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_tagged", &outcome)?;

    Ok(Redirect::back())
}

pub async fn destroy(Valid(removal): Valid<TagRemoval>) -> laravel::Result<Redirect> {
    let outcome = db::transaction(async |_| {
        let monitors = removal.selection.hold().await?;
        let Some(tag) = tags::named(&removal.tag).await? else {
            invalid!(tag => "This tag does not exist anymore.");
        };
        let outcome = monitor_selections::remove_tag(monitors, &tag).await?;
        outcome
            .log(logs::record(Event::MonitorsUntagged).with("tag", &tag.name))
            .await?;

        Ok(outcome)
    })
    .await?;
    toast::outcome("monitors_untagged", &outcome)?;

    Ok(Redirect::back())
}
