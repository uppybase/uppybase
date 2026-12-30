use laravel::db;
use laravel::model::row;
use laravel::str::Uuid;

use crate::actions::names;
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

/// A group reads as its most alarming member. Paused and pending members only set the tone when no member says more.
pub fn status(members: impl IntoIterator<Item = DisplayStatus>) -> DisplayStatus {
    members.into_iter().max().unwrap_or(DisplayStatus::Pending)
}
