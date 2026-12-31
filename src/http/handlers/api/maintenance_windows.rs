use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::coverage::{self, Coverage, Described, Named};
use crate::actions::identity::{Identity, Saved};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self as maintenance_actions, Author};
use crate::http::handlers::api::filters::KeyFilters;
use crate::http::handlers::api::references::ensure_known;
use crate::http::handlers::maintenance_windows::MaintenanceWindowForm;
use crate::models::{ApiKey, MaintenanceWindow, ManagedBy, Monitor, Occurrence, Recurrence};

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
    /// The monitors chosen one by one.
    monitor_ids: Vec<Uuid>,
    selector: Option<SelectorResource>,
    /// How many monitors it covers now; `None` once the window is over.
    monitor_count: Option<usize>,
    /// What scripts and tools find it by.
    key: Option<String>,
    managed_by: Option<ManagedBy>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

/// A selector the way a request writes it, so what is read can be sent back. What was deleted keeps its place under its
/// last name: left out, the same selector would cover more.
#[derive(Serialize)]
pub struct SelectorResource {
    tags: Option<Vec<String>>,
    groups: Option<Vec<String>>,
    environments: Option<Vec<String>>,
    services: Option<Vec<String>>,
}

impl From<&Described> for SelectorResource {
    fn from(selector: &Described) -> Self {
        let names = |labels: &Option<Vec<Named>>| -> Option<Vec<String>> {
            Some(labels.as_ref()?.iter().map(|label| label.name.clone()).collect())
        };

        Self {
            tags: names(&selector.tags),
            groups: names(&selector.groups),
            environments: names(&selector.environments),
            services: selector
                .services
                .as_ref()
                .map(|services| services.iter().map(|service| service.id.to_string()).collect()),
        }
    }
}

impl MaintenanceWindowResource {
    /// Expects the window's monitors to be loaded.
    fn new(window: MaintenanceWindow, selector: Option<&Described>, monitor_count: Option<usize>) -> Self {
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
            selector: selector.map(SelectorResource::from),
            monitor_count,
            key: window.key,
            managed_by: window.managed_by,
            created_at: window.created_at,
            updated_at: window.updated_at,
        }
    }

    pub async fn load(mut window: MaintenanceWindow) -> laravel::Result<Self> {
        window.load(MaintenanceWindow::monitors).await?;

        Self::list(vec![window]).await?.pop().or_abort(500)
    }

    /// Expects the monitors of the windows to be loaded.
    async fn list(windows: Vec<MaintenanceWindow>) -> laravel::Result<Vec<Self>> {
        let live: Vec<MaintenanceWindow> = windows.iter().filter(|window| !window.is_past()).cloned().collect();
        let covered = coverage::of(&live, None).await?;
        let selectors = coverage::describe(&windows).await?;
        let total = match live.iter().any(|window| window.all_monitors) {
            true => Coverage::All.count().await?,
            false => 0,
        };

        Ok(windows
            .into_iter()
            .map(|window| {
                let count = covered.get(&window.id).map(|coverage| match coverage {
                    Coverage::All => total,
                    Coverage::Only(ids) => ids.len(),
                });
                let selector = selectors.get(&window.id);

                Self::new(window, selector, count)
            })
            .collect())
    }
}

/// Windows, latest first, every one of them unless filtered.
pub async fn index(Query(filters): Query<KeyFilters>) -> laravel::Result<Json<Vec<MaintenanceWindowResource>>> {
    let managed_by = filters.managed_by()?;
    let windows = MaintenanceWindow::query()
        .filter(filters.key()?.map(|key| MaintenanceWindow::key.eq(key)))
        .filter(managed_by.map(|by| by.matches(MaintenanceWindow::managed_by)))
        .with(MaintenanceWindow::monitors)
        .order_by(MaintenanceWindow::starts_at.desc())
        .order_by(MaintenanceWindow::id.desc())
        .get()
        .await?;

    Ok(Json(MaintenanceWindowResource::list(windows).await?))
}

pub async fn store(
    Authenticated(key): Authenticated<ApiKey>,
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<(StatusCode, Json<MaintenanceWindowResource>)> {
    save(form, Author::of(&key), None).await
}

/// Starts or plans the window a form describes, at this key when the address names one.
pub async fn save(
    form: MaintenanceWindowForm,
    author: Author,
    key: Option<&str>,
) -> laravel::Result<(StatusCode, Json<MaintenanceWindowResource>)> {
    ensure_allowed(author, form.starts_now() && !form.all_monitors)?;
    ensure_monitors_exist(&form).await?;

    let identified = |identity: Identity| match key {
        Some(key) => identity.at(key),
        None => Ok(identity),
    };
    let saved = if form.starts_now() {
        let mut start = form.start(author).await?;
        start.identity = identified(start.identity)?;
        let (saved, event) = maintenance_actions::start(start).await?;

        if let Some(event) = event {
            // What a selector matched is not kept with the window, so the log is where it can be read back.
            let covered = coverage::of_one(saved.record()).await?.count().await?;
            logs::record(event).on(saved.record()).with("monitors", covered).await?;
        }

        saved
    } else {
        let mut settings = form.plan(author).await?;
        settings.identity = identified(settings.identity)?;
        let saved = match key {
            Some(key) => maintenance_actions::put(key, settings).await?,
            None => Saved::Created(maintenance_actions::create(settings).await?),
        };
        saved.log(Event::MaintenanceCreated, Event::MaintenanceUpdated).await?;

        saved
    };

    Ok((
        saved.status(),
        Json(MaintenanceWindowResource::load(saved.into_inner()).await?),
    ))
}

pub async fn show(
    Authenticated(key): Authenticated<ApiKey>,
    maintenance_window: MaintenanceWindow,
) -> laravel::Result<Json<MaintenanceWindowResource>> {
    ensure_theirs(Author::of(&key), &maintenance_window)?;

    Ok(Json(MaintenanceWindowResource::load(maintenance_window).await?))
}

pub async fn update(
    Authenticated(key): Authenticated<ApiKey>,
    maintenance_window: MaintenanceWindow,
    Valid(form): Valid<MaintenanceWindowForm>,
) -> laravel::Result<Json<MaintenanceWindowResource>> {
    ensure_monitors_exist(&form).await?;

    let settings = form.plan(Author::of(&key)).await?;
    let saved = maintenance_actions::update(maintenance_window, settings).await?;
    saved.log(Event::MaintenanceCreated, Event::MaintenanceUpdated).await?;

    Ok(Json(MaintenanceWindowResource::load(saved.into_inner()).await?))
}

pub async fn destroy(maintenance_window: MaintenanceWindow) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::MaintenanceDeleted).on(&maintenance_window);
    maintenance_actions::delete(maintenance_window).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

/// Refuses what a key that may only do maintenance has no business with. Everything else `is_modest`.
pub fn ensure_allowed(author: Author, is_modest: bool) -> laravel::Result<()> {
    if author.is_limited && !is_modest {
        let message = "This key may only start maintenance now, with duration_minutes, and not over all monitors.";

        return Err(laravel::abort_with(403, message));
    }

    Ok(())
}

/// To a key that may only do maintenance, the windows of others do not exist.
pub fn ensure_theirs(author: Author, window: &MaintenanceWindow) -> laravel::Result<()> {
    laravel::abort_if(!author.may_touch(window), 404)
}

async fn ensure_monitors_exist(form: &MaintenanceWindowForm) -> laravel::Result<()> {
    if form.all_monitors {
        return Ok(());
    }

    ensure_known::<Monitor>("monitor_ids", "monitors", form.monitor_ids.iter().copied()).await
}
