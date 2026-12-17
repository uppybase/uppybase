use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance as maintenance_actions;
use crate::http::handlers::maintenance_windows::MaintenanceWindowForm;
use crate::models::{MaintenanceWindow, Monitor, Occurrence, Recurrence};

#[derive(Serialize)]
pub struct MaintenanceWindowResource {
    id: Uuid,
    title: String,
    description: Option<String>,
    /// The window, or a repeating window's first occurrence.
    starts_at: Timestamp,
    ends_at: Timestamp,
    recurrence: Option<Recurrence>,
    /// Whether an occurrence is in progress.
    active: bool,
    /// The occurrence in progress, or else the next one; `None` once the window is over.
    next_occurrence: Option<Occurrence>,
    all_monitors: bool,
    monitor_ids: Vec<Uuid>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl MaintenanceWindowResource {
    /// Expects the window's monitors to be loaded.
    pub fn new(window: MaintenanceWindow) -> Self {
        let now = laravel::now().timestamp();
        let next_occurrence = window.next_occurrence(now);
        let mut monitors: Vec<&Monitor> = window.monitors.iter().collect();
        monitors.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));

        Self {
            active: next_occurrence.is_some_and(|next| next.starts_at <= now),
            next_occurrence,
            monitor_ids: monitors.iter().map(|monitor| monitor.id).collect(),
            id: window.id,
            title: window.title,
            description: window.description,
            starts_at: window.starts_at,
            ends_at: window.ends_at,
            recurrence: window.recurrence,
            all_monitors: window.all_monitors,
            created_at: window.created_at,
            updated_at: window.updated_at,
        }
    }

    pub async fn load(mut window: MaintenanceWindow) -> laravel::Result<Self> {
        window.load(MaintenanceWindow::monitors).await?;

        Ok(Self::new(window))
    }
}

/// Every window, latest first.
pub async fn index() -> laravel::Result<Json<Vec<MaintenanceWindowResource>>> {
    let windows = MaintenanceWindow::query()
        .with(MaintenanceWindow::monitors)
        .order_by(MaintenanceWindow::starts_at.desc())
        .order_by(MaintenanceWindow::id.desc())
        .get()
        .await?;

    Ok(Json(windows.into_iter().map(MaintenanceWindowResource::new).collect()))
}

pub async fn store(
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<(StatusCode, Json<MaintenanceWindowResource>)> {
    let window = maintenance_actions::create(form.settings()?).await?;
    logs::record(Event::MaintenanceCreated).on(&window).await?;

    Ok((
        StatusCode::CREATED,
        Json(MaintenanceWindowResource::load(window).await?),
    ))
}

pub async fn show(maintenance_window: MaintenanceWindow) -> laravel::Result<Json<MaintenanceWindowResource>> {
    Ok(Json(MaintenanceWindowResource::load(maintenance_window).await?))
}

pub async fn update(
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<Json<MaintenanceWindowResource>> {
    let window = maintenance_actions::update(maintenance_window, form.settings()?).await?;
    logs::record(Event::MaintenanceUpdated).on(&window).await?;

    Ok(Json(MaintenanceWindowResource::load(window).await?))
}

pub async fn destroy(maintenance_window: MaintenanceWindow) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::MaintenanceDeleted).on(&maintenance_window);
    maintenance_actions::delete(maintenance_window).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}
