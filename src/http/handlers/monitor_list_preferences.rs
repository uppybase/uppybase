use std::collections::HashSet;

use laravel::db;
use laravel::http::NoContent;
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::models::{MonitorGroup, MonitorSort, User};

/// What a person chose in the list of monitors just now. What is left out stays as it was.
#[laravel::input]
#[validate(authenticated)]
pub struct MonitorListPreferences {
    sort: Option<MonitorSort>,
    #[validate(max_items(2000))]
    groups: Option<Vec<GroupChoice>>,
}

#[laravel::input]
pub struct GroupChoice {
    /// The id of a group; `None` for the monitors in none.
    id: Option<Uuid>,
    /// `None` leaves it to the list again.
    is_open: Option<bool>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Valid(chosen): Valid<MonitorListPreferences>,
) -> laravel::Result<NoContent> {
    db::transaction(async |_| {
        // Two quick clicks are two requests, and the second must not put back what the first replaced...
        let Some(mut user) = User::query()
            .filter(User::id.eq(user.id))
            .lock_for_update()
            .first()
            .await?
        else {
            return Ok(());
        };
        let mut list = user.monitor_list.clone().unwrap_or_default();
        list.sort = chosen.sort.or(list.sort);

        for choice in chosen.groups.into_iter().flatten() {
            let id = choice.id.unwrap_or_default();

            match choice.is_open {
                Some(is_open) => list.groups.insert(id, is_open),
                None => list.groups.remove(&id),
            };
        }

        let known: HashSet<Uuid> = MonitorGroup::query()
            .pluck(MonitorGroup::id)
            .await?
            .into_iter()
            .collect();
        list.groups.retain(|id, _| id.is_nil() || known.contains(id));

        update!(user { monitor_list: list }).await?;

        Ok(())
    })
    .await?;

    Ok(NoContent)
}
