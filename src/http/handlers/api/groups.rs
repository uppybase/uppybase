use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::actions::names;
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
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();

        if let Some(conflict) = conflict(name, None).await? {
            return Ok(conflict);
        }

        let group = create!(MonitorGroup { name }).await?;
        logs::record(Event::GroupCreated).on(&group).await?;

        Ok((StatusCode::CREATED, Json(group)).into_response())
    })
    .await
}

pub async fn show(monitor_group: MonitorGroup) -> Json<MonitorGroup> {
    Json(monitor_group)
}

pub async fn update(mut monitor_group: MonitorGroup, Valid(form): Valid<GroupInput>) -> laravel::Result<Response> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();

        if monitor_group.name == name {
            return Ok(Json(monitor_group).into_response());
        }

        if let Some(conflict) = conflict(name, Some(monitor_group.id)).await? {
            return Ok(conflict);
        }

        update!(monitor_group { name }).await?;
        logs::record(Event::GroupUpdated).on(&monitor_group).await?;

        Ok(Json(monitor_group).into_response())
    })
    .await
}

/// Its monitors keep running untouched; they only leave the group.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Response> {
    if !groups::delete(monitor_group).await? {
        return Ok((StatusCode::CONFLICT, Json(json!({ "message": groups::OFFBOARDING }))).into_response());
    }

    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn conflict(name: &str, except: Option<Uuid>) -> laravel::Result<Option<Response>> {
    let taken = groups::named(name).await?.filter(|group| Some(group.id) != except);

    Ok(taken.map(|group| name_taken("Another group already has this name.", group.id)))
}
