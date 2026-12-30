use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::http::handlers::api::name_taken;
use crate::models::MonitorGroup;

#[laravel::input]
#[validate(authenticated)]
pub struct GroupInput {
    #[validate(required, max_length(64))]
    name: String,
}

/// Every group, by name.
pub async fn index() -> laravel::Result<Json<Vec<MonitorGroup>>> {
    let groups = MonitorGroup::query()
        .order_by(MonitorGroup::name.asc())
        .order_by(MonitorGroup::id.asc())
        .get()
        .await?;

    Ok(Json(groups))
}

pub async fn store(Valid(form): Valid<GroupInput>) -> laravel::Result<Response> {
    let name = form.name.trim();

    if let Some(conflict) = conflict(name, None).await? {
        return Ok(conflict);
    }

    let group = match create!(MonitorGroup { name }).await {
        // Another request took the name after the look above...
        Err(error) if db::is_unique_violation(&error) => return conflict(name, None).await?.ok_or(error),
        created => created?,
    };
    logs::record(Event::GroupCreated).on(&group).await?;

    Ok((StatusCode::CREATED, Json(group)).into_response())
}

pub async fn show(monitor_group: MonitorGroup) -> Json<MonitorGroup> {
    Json(monitor_group)
}

pub async fn update(mut monitor_group: MonitorGroup, Valid(form): Valid<GroupInput>) -> laravel::Result<Response> {
    let name = form.name.trim();

    if monitor_group.name == name {
        return Ok(Json(monitor_group).into_response());
    }

    if let Some(conflict) = conflict(name, Some(monitor_group.id)).await? {
        return Ok(conflict);
    }

    match update!(monitor_group { name }).await {
        Err(error) if db::is_unique_violation(&error) => {
            return conflict(name, Some(monitor_group.id)).await?.ok_or(error);
        }
        updated => updated?,
    };
    logs::record(Event::GroupUpdated).on(&monitor_group).await?;

    Ok(Json(monitor_group).into_response())
}

/// Its monitors keep running untouched; they only leave the group.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::GroupDeleted).on(&monitor_group);
    monitor_group.delete().await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn conflict(name: &str, except: Option<Uuid>) -> laravel::Result<Option<Response>> {
    let taken = groups::named(name).await?.filter(|group| Some(group.id) != except);

    Ok(taken.map(|group| name_taken("Another group already has this name.", group.id)))
}
