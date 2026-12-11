use laravel::prelude::*;

use crate::actions::logs::{self, Event};
use crate::actions::services;
use crate::http::toast;
use crate::jobs::CheckMonitor;
use crate::models::{Monitor, Service};

/// Checks every running monitor of the service right away, on top of their schedules.
pub async fn store(service: Service) -> laravel::Result<Redirect> {
    let ids = services::monitor_ids(&service).await?;
    let monitors = Monitor::query()
        .filter(Monitor::id.is_in(&ids) & Monitor::paused.eq(false))
        .get()
        .await?;

    for monitor in &monitors {
        CheckMonitor { monitor_id: monitor.id }.dispatch().await?;
    }

    logs::record(Event::ServiceChecked)
        .on(&service)
        .with("monitors", monitors.len())
        .await?;
    toast::info("service_check_started", &service.name)?;

    Ok(Redirect::back())
}
