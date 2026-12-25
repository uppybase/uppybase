use laravel::model::update;
use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::monitors;
use crate::http::handlers::api::monitors::MonitorResource;
use crate::models::Monitor;

pub async fn store(mut monitor: Monitor) -> laravel::Result<Json<MonitorResource>> {
    update!(monitor { paused: true }).await?;
    logs::record(Event::MonitorPaused).on(&monitor).await?;

    Ok(Json(MonitorResource::new(monitor).await?))
}

pub async fn destroy(monitor: Monitor) -> laravel::Result<Json<MonitorResource>> {
    monitors::resume(&[monitor.id]).await?;
    let monitor = Monitor::find_or_fail(monitor.id).await?;
    logs::record(Event::MonitorResumed).on(&monitor).await?;

    Ok(Json(MonitorResource::new(monitor).await?))
}
