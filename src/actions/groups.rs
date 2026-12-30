use laravel::db;
use laravel::model::row;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::{names, offboarding};
use crate::models::{DisplayStatus, MonitorGroup};

/// The id of the group a person or API client names. A name nobody used before creates the group; a blank one means none.
pub async fn resolve(name: Option<&str>) -> laravel::Result<Option<Uuid>> {
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Ok(None);
    };

    if let Some(group) = named(name).await? {
        return Ok(Some(group.id));
    }

    db::transaction(async |_| {
        names::lock().await?;

        if let Some(group) = named(name).await? {
            return Ok(Some(group.id));
        }

        MonitorGroup::upsert(
            row!([MonitorGroup { name }]),
            [MonitorGroup::name],
            [MonitorGroup::name],
        )
        .await?;
        let group = MonitorGroup::first_where(MonitorGroup::name.eq(name)).await?;

        Ok(group.map(|group| group.id))
    })
    .await
}

/// The group that already goes by this name, if any. Names are unique regardless of case.
pub async fn named(name: &str) -> laravel::Result<Option<MonitorGroup>> {
    let groups = MonitorGroup::query().order_by(MonitorGroup::id.asc()).get().await?;

    Ok(names::find(groups, name, |group| &group.name))
}

/// Why a group that is being offboarded stays.
pub const OFFBOARDING: &str = "This group is being offboarded, so its monitors are paused. Take that back or finish it before deleting the group.";

/// Deletes the group and leaves its monitors as they are. Says no while it is being offboarded: what that switched off
/// could not be switched on again.
pub async fn delete(group: MonitorGroup) -> laravel::Result<bool> {
    db::transaction(async |_| {
        offboarding::lock(group.id).await?;

        if offboarding::of(&group).await?.is_some() {
            return Ok(false);
        }

        let entry = logs::record(Event::GroupDeleted).on(&group);
        group.delete().await?;
        entry.await?;

        Ok(true)
    })
    .await
}

/// A group reads as its most alarming member. Paused and pending members only set the tone when no member says more.
pub fn status(members: impl IntoIterator<Item = DisplayStatus>) -> DisplayStatus {
    members.into_iter().max().unwrap_or(DisplayStatus::Pending)
}
