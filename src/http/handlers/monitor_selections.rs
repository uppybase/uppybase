use laravel::db;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections::{self, Selection};
use crate::http::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct SelectionForm {
    pub selection: Selection,
}

pub async fn destroy(Valid(form): Valid<SelectionForm>) -> laravel::Result<Redirect> {
    let (count, is_done) = db::transaction(async |_| {
        let monitors = form.selection.hold().await?;
        let is_done = monitor_selections::delete(&monitors).await?;
        logs::record(Event::MonitorsDeleted)
            .with("count", monitors.len())
            .with("names", monitor_selections::names(&monitors))
            .await?;

        Ok((monitors.len(), is_done))
    })
    .await?;

    match is_done {
        true => toast::success("monitors_deleted", &count.to_string())?,
        false => toast::info("monitors_deleting", &count.to_string())?,
    }

    Ok(Redirect::back())
}
