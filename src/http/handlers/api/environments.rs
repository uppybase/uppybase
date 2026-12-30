use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::environments;
use crate::actions::logs::{self, Event};
use crate::http::handlers::api::name_taken;
use crate::models::{MonitorEnvironment, TagColor};

#[laravel::input]
#[validate(authenticated)]
pub struct EnvironmentInput {
    #[validate(required, max_length(32))]
    name: String,
    /// Left out, a new environment gets the color that goes with its name and an existing one keeps its own.
    color: Option<TagColor>,
}

/// Every environment, by name.
pub async fn index() -> laravel::Result<Json<Vec<MonitorEnvironment>>> {
    let environments = MonitorEnvironment::query()
        .order_by(MonitorEnvironment::name.asc())
        .order_by(MonitorEnvironment::id.asc())
        .get()
        .await?;

    Ok(Json(environments))
}

pub async fn store(Valid(form): Valid<EnvironmentInput>) -> laravel::Result<Response> {
    let name = form.name.trim();

    if let Some(conflict) = conflict(name, None).await? {
        return Ok(conflict);
    }

    let color = form.color.unwrap_or_else(|| environments::default_color(name));
    let monitor_environment = match create!(MonitorEnvironment { name, color }).await {
        // Another request took the name after the look above...
        Err(error) if db::is_unique_violation(&error) => return conflict(name, None).await?.ok_or(error),
        created => created?,
    };
    logs::record(Event::EnvironmentCreated).on(&monitor_environment).await?;

    Ok((StatusCode::CREATED, Json(monitor_environment)).into_response())
}

pub async fn show(monitor_environment: MonitorEnvironment) -> Json<MonitorEnvironment> {
    Json(monitor_environment)
}

pub async fn update(
    mut monitor_environment: MonitorEnvironment,
    Valid(form): Valid<EnvironmentInput>,
) -> laravel::Result<Response> {
    let name = form.name.trim();
    let color = form.color.unwrap_or(monitor_environment.color);

    if monitor_environment.name == name && monitor_environment.color == color {
        return Ok(Json(monitor_environment).into_response());
    }

    if let Some(conflict) = conflict(name, Some(monitor_environment.id)).await? {
        return Ok(conflict);
    }

    match update!(monitor_environment { name, color }).await {
        Err(error) if db::is_unique_violation(&error) => {
            return conflict(name, Some(monitor_environment.id)).await?.ok_or(error);
        }
        updated => updated?,
    };
    logs::record(Event::EnvironmentUpdated).on(&monitor_environment).await?;

    Ok(Json(monitor_environment).into_response())
}

/// Its monitors keep running untouched; they only lose the environment.
pub async fn destroy(monitor_environment: MonitorEnvironment) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::EnvironmentDeleted).on(&monitor_environment);
    monitor_environment.delete().await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn conflict(name: &str, except: Option<Uuid>) -> laravel::Result<Option<Response>> {
    let taken = environments::named(name)
        .await?
        .filter(|environment| Some(environment.id) != except);

    Ok(taken.map(|environment| name_taken("Another environment already has this name.", environment.id)))
}
