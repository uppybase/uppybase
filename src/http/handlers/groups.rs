use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::actions::names;
use crate::http::toast;
use crate::models::{Monitor, MonitorGroup};

#[laravel::input]
#[validate(authenticated)]
pub struct GroupForm {
    #[validate(required, max_length(64))]
    name: String,
}

pub async fn index() -> laravel::Result<Page> {
    let groups = MonitorGroup::query()
        .with_count(MonitorGroup::monitors)
        .order_by(MonitorGroup::name.asc())
        .order_by(MonitorGroup::id.asc())
        .get()
        .await?;

    let paused = Monitor::query().filter(Monitor::paused.eq(true)).get().await?;

    let groups: Vec<Value> = groups
        .iter()
        .map(|group| {
            json!({
                "id": group.id,
                "name": group.name,
                "monitors_count": group.monitors.count(),
                "paused_count": paused.iter().filter(|monitor| monitor.group_id == Some(group.id)).count(),
            })
        })
        .collect();

    Ok(inertia::render("settings/Groups", props! { groups }))
}

pub async fn store(Valid(form): Valid<GroupForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, None).await?;

        let group = create!(MonitorGroup { name }).await?;
        logs::record(Event::GroupCreated).on(&group).await?;

        toast::success("group_created", name)?;

        Ok(redirect!(index))
    })
    .await
}

pub async fn update(mut monitor_group: MonitorGroup, Valid(form): Valid<GroupForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, Some(monitor_group.id)).await?;

        update!(monitor_group { name }).await?;

        logs::record(Event::GroupUpdated).on(&monitor_group).await?;
        toast::success("group_updated", &monitor_group.name)?;

        Ok(redirect!(index))
    })
    .await
}

/// Its monitors keep running untouched; they only leave the group.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::GroupDeleted).on(&monitor_group);
    toast::success("group_deleted", &monitor_group.name)?;
    monitor_group.delete().await?;
    entry.await?;

    Ok(redirect!(index))
}

async fn ensure_name_is_free(name: &str, except: Option<Uuid>) -> laravel::Result<()> {
    if groups::named(name).await?.is_some_and(|group| Some(group.id) != except) {
        invalid!(name => "Another group already has this name.");
    }

    Ok(())
}
