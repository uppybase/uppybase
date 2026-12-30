use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::environments;
use crate::actions::logs::{self, Event};
use crate::actions::names;
use crate::http::toast;
use crate::models::{MonitorEnvironment, TagColor};

#[laravel::input]
#[validate(authenticated)]
pub struct EnvironmentForm {
    #[validate(required, max_length(32))]
    name: String,
    color: TagColor,
}

pub async fn index() -> laravel::Result<Page> {
    let environments = MonitorEnvironment::query()
        .with_count(MonitorEnvironment::monitors)
        .order_by(MonitorEnvironment::name.asc())
        .order_by(MonitorEnvironment::id.asc())
        .get()
        .await?;

    let environments: Vec<Value> = environments
        .iter()
        .map(|environment| {
            json!({
                "id": environment.id,
                "name": environment.name,
                "color": environment.color,
                "monitors_count": environment.monitors.count(),
            })
        })
        .collect();

    Ok(inertia::render("settings/Environments", props! { environments }))
}

pub async fn update(
    mut monitor_environment: MonitorEnvironment,
    Valid(form): Valid<EnvironmentForm>,
) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();

        if environments::named(name)
            .await?
            .is_some_and(|environment| environment.id != monitor_environment.id)
        {
            invalid!(name => "Another environment already has this name.");
        }

        update!(monitor_environment {
            name,
            color: form.color
        })
        .await?;

        logs::record(Event::EnvironmentUpdated).on(&monitor_environment).await?;
        toast::success("environment_updated", &monitor_environment.name)?;

        Ok(redirect!(index))
    })
    .await
}

/// Its monitors keep running untouched; they only lose the environment.
pub async fn destroy(monitor_environment: MonitorEnvironment) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::EnvironmentDeleted).on(&monitor_environment);
    toast::success("environment_deleted", &monitor_environment.name)?;
    monitor_environment.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}
