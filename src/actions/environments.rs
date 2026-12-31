use laravel::db;
use laravel::model::row;
use laravel::str::Uuid;

use crate::actions::names;
use crate::models::{MonitorEnvironment, TagColor};

/// The id of the environment a person or API client names. A name nobody used before creates it; a blank one means none.
pub async fn resolve(name: Option<&str>) -> laravel::Result<Option<Uuid>> {
    let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) else {
        return Ok(None);
    };

    if let Some(environment) = named(name).await? {
        return Ok(Some(environment.id));
    }

    db::transaction(async |_| {
        names::lock().await?;

        if let Some(environment) = named(name).await? {
            return Ok(Some(environment.id));
        }

        let color = default_color(name);
        let environments = row!([MonitorEnvironment { name, color }]);
        MonitorEnvironment::upsert(environments, [MonitorEnvironment::name], [MonitorEnvironment::name]).await?;
        let environment = MonitorEnvironment::first_where(MonitorEnvironment::name.eq(name)).await?;

        Ok(environment.map(|environment| environment.id))
    })
    .await
}

/// The environment that already goes by this name, if any. Names are unique regardless of case.
pub async fn named(name: &str) -> laravel::Result<Option<MonitorEnvironment>> {
    let environments = MonitorEnvironment::query()
        .order_by(MonitorEnvironment::id.asc())
        .get()
        .await?;

    Ok(names::find(environments, name, |environment| &environment.name))
}

/// The usual names each get their own color, so production and staging tell apart at a glance; anything else stays neutral.
pub fn default_color(name: &str) -> TagColor {
    match name.to_lowercase().as_str() {
        "production" => TagColor::Indigo,
        "staging" => TagColor::Orange,
        "development" => TagColor::Cyan,
        "testing" => TagColor::Pink,
        _ => TagColor::Slate,
    }
}
