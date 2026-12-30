use std::collections::{HashMap, HashSet};

use laravel::db;
use laravel::model::{SyncChanges, create, update};
use laravel::str::Uuid;
use laravel::time::{Span, Timestamp, ToSpan};
use laravel::validation::invalid;

use crate::actions::identity::{self, Identity, Saved};
use crate::actions::status_pages;
use crate::models::{MaintenanceWindow, Monitor, Occurrence, Recurrence};

/// Everything a person or API client chooses about a maintenance window.
pub struct MaintenanceSettings {
    pub title: String,
    pub description: Option<String>,
    pub schedule: Schedule,
    pub all_monitors: bool,
    /// Ignored when the window covers all monitors.
    pub monitor_ids: Vec<Uuid>,
    pub identity: Identity,
}

pub enum Schedule {
    Once { starts_at: Timestamp, ends_at: Timestamp },
    Repeating(Recurrence),
}

impl Schedule {
    // A repeating window is stored with its first occurrence from now on, which is also where the series begins...
    fn first_occurrence(&self) -> laravel::Result<(Occurrence, Option<Recurrence>)> {
        match self {
            Schedule::Once { starts_at, ends_at } => Ok((
                Occurrence {
                    starts_at: *starts_at,
                    ends_at: *ends_at,
                },
                None,
            )),
            Schedule::Repeating(recurrence) => match recurrence.next_after(laravel::now().timestamp()) {
                Some(first) => Ok((first, Some(recurrence.clone()))),
                None => invalid!("recurrence.until" => "The series ends before its first occurrence."),
            },
        }
    }
}

impl Schedule {
    /// Whether the window is already planned like this. Work that was finished early has a new end, but its plan is
    /// still the old one: sent again, that plan does not start the work anew.
    fn is_plan_of(&self, window: &MaintenanceWindow) -> bool {
        match self {
            Schedule::Once { starts_at, ends_at } => {
                window.recurrence.is_none()
                    && window.starts_at == *starts_at
                    && (window.ends_at == *ends_at || window.is_past() && window.planned_ends_at == Some(*ends_at))
            }
            Schedule::Repeating(recurrence) => window.recurrence.as_ref() == Some(recurrence),
        }
    }
}

/// The windows in effect right now, read once and asked about many monitors.
pub struct Maintenance {
    windows: Vec<Active>,
}

struct Active {
    window: MaintenanceWindow,
    /// Empty for a window that covers every monitor.
    monitor_ids: HashSet<Uuid>,
}

impl Active {
    fn covers(&self, monitor_id: Uuid) -> bool {
        self.window.all_monitors || self.monitor_ids.contains(&monitor_id)
    }
}

impl Maintenance {
    pub fn covers(&self, monitor_id: Uuid) -> bool {
        self.windows.iter().any(|active| active.covers(monitor_id))
    }

    /// When the last of the windows over a monitor ends, if any is.
    pub fn ends_for(&self, monitor_id: Uuid) -> Option<Timestamp> {
        let now = laravel::now().timestamp();

        self.windows
            .iter()
            .filter(|active| active.covers(monitor_id))
            .filter_map(|active| active.window.next_occurrence(now))
            .map(|occurrence| occurrence.ends_at)
            .max()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The covered monitors, or `None` when a window covers all of them.
    pub fn monitor_ids(&self) -> Option<Vec<Uuid>> {
        if self.windows.iter().any(|active| active.window.all_monitors) {
            return None;
        }

        let ids: HashSet<Uuid> = self
            .windows
            .iter()
            .flat_map(|active| active.monitor_ids.iter().copied())
            .collect();

        Some(ids.into_iter().collect())
    }
}

pub async fn create(settings: MaintenanceSettings) -> laravel::Result<MaintenanceWindow> {
    let window = db::transaction(async |_| {
        settings.identity.claim::<MaintenanceWindow>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await?;
    status_pages::forget_all().await?;

    Ok(window)
}

pub async fn update(
    window: MaintenanceWindow,
    settings: MaintenanceSettings,
) -> laravel::Result<Saved<MaintenanceWindow>> {
    let saved = db::transaction(async |_| Box::pin(change(window.id, settings)).await).await?;

    show_changes(saved).await
}

/// Updates the window with this key, or creates it when there is none.
pub async fn put(key: &str, settings: MaintenanceSettings) -> laravel::Result<Saved<MaintenanceWindow>> {
    let saved = db::transaction(async |_| match identity::reserve::<MaintenanceWindow>(key).await? {
        Some(id) => Box::pin(change(id, settings)).await,
        None => Ok(Saved::Created(Box::pin(insert(settings)).await?)),
    })
    .await?;

    show_changes(saved).await
}

async fn show_changes(saved: Saved<MaintenanceWindow>) -> laravel::Result<Saved<MaintenanceWindow>> {
    if !saved.is_unchanged() {
        status_pages::forget_all().await?;
    }

    Ok(saved)
}

async fn insert(settings: MaintenanceSettings) -> laravel::Result<MaintenanceWindow> {
    let monitor_ids = settings.covered_monitor_ids().await?;
    let (first, recurrence) = settings.schedule.first_occurrence()?;

    let window = create!(MaintenanceWindow {
        title: settings.title,
        description: settings.description,
        starts_at: first.starts_at,
        ends_at: first.ends_at,
        recurrence,
        all_monitors: settings.all_monitors,
        key: settings.identity.key_or(None),
        managed_by: settings.identity.managed_by_or(None),
    })
    .await?;

    window.monitors().sync(&monitor_ids).await?;

    Ok(window)
}

async fn change(id: Uuid, settings: MaintenanceSettings) -> laravel::Result<Saved<MaintenanceWindow>> {
    identity::hold::<MaintenanceWindow>(id).await?;
    let mut window = MaintenanceWindow::find_or_fail(id).await?;
    settings
        .identity
        .claim::<MaintenanceWindow>(window.key.as_ref())
        .await?;
    let monitor_ids = settings.covered_monitor_ids().await?;
    let saved_at = window.updated_at;

    if !settings.schedule.is_plan_of(&window) {
        let (first, recurrence) = settings.schedule.first_occurrence()?;

        update!(window {
            starts_at: first.starts_at,
            ends_at: first.ends_at,
            recurrence,
            // A changed schedule is a new plan, so what was finished under the old one no longer counts.
            finished_at: None,
            planned_ends_at: None,
        })
        .await?;
    }

    update!(window {
        title: settings.title,
        description: settings.description,
        all_monitors: settings.all_monitors,
        key: settings.identity.key_or(window.key.as_ref()),
        managed_by: settings.identity.managed_by_or(window.managed_by.as_ref()),
    })
    .await?;

    let changes = window.monitors().sync(&monitor_ids).await?;
    let is_changed = window.updated_at != saved_at || changes != SyncChanges::default();

    Ok(Saved::updated(window, is_changed))
}

/// Ends the occurrence in progress now. One-off work is over for good; a repeating window comes back next time.
pub async fn finish(mut window: MaintenanceWindow) -> laravel::Result<MaintenanceWindow> {
    let now = laravel::now().timestamp();

    match window.recurrence {
        None => {
            let planned_ends_at = Some(window.ends_at);

            update!(window {
                ends_at: now,
                planned_ends_at,
            })
            .await?
        }
        Some(_) => update!(window { finished_at: Some(now) }).await?,
    }

    status_pages::forget_all().await?;

    Ok(window)
}

/// Moves the end of one-off work in progress further away.
pub async fn extend(mut window: MaintenanceWindow, minutes: i32) -> laravel::Result<MaintenanceWindow> {
    let ends_at = window.ends_at + minutes.minutes();

    update!(window { ends_at }).await?;
    status_pages::forget_all().await?;

    Ok(window)
}

pub async fn delete(window: MaintenanceWindow) -> laravel::Result<()> {
    window.delete().await?;

    status_pages::forget_all().await
}

impl MaintenanceSettings {
    // A window over all monitors keeps no list, so monitors added later are covered too...
    async fn covered_monitor_ids(&self) -> laravel::Result<Vec<Uuid>> {
        if self.all_monitors {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = Monitor::find_many(self.monitor_ids.clone())
            .await?
            .iter()
            .map(|monitor| monitor.id)
            .collect();

        if ids.is_empty() {
            invalid!(monitor_ids => "Choose at least one monitor, or cover all of them.");
        }

        Ok(ids)
    }
}

pub async fn current() -> laravel::Result<Maintenance> {
    let now = laravel::now().timestamp();

    let mut windows = MaintenanceWindow::query()
        .filter(
            MaintenanceWindow::starts_at.le(now)
                & (MaintenanceWindow::ends_at.gt(now) | MaintenanceWindow::recurrence.is_not_null()),
        )
        .get()
        .await?;
    windows.retain(|window| window.is_active_at(now));

    let mut covered = covered_by(&windows).await?;
    let windows = windows
        .into_iter()
        .map(|window| Active {
            monitor_ids: covered.remove(&window.id).unwrap_or_default(),
            window,
        })
        .collect();

    Ok(Maintenance { windows })
}

/// The monitors on the list of each of these windows. This runs with every check, so it reads no more than the ids.
async fn covered_by(windows: &[MaintenanceWindow]) -> laravel::Result<HashMap<Uuid, HashSet<Uuid>>> {
    let mut covered: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();
    let ids: Vec<Uuid> = windows
        .iter()
        .filter(|window| !window.all_monitors)
        .map(|window| window.id)
        .collect();

    if ids.is_empty() {
        return Ok(covered);
    }

    let rows = db::query!(
        "SELECT maintenance_window_id, monitor_id FROM maintenance_window_monitor
         WHERE maintenance_window_id IN ({...ids})"
    )
    .select()
    .await?;

    for row in rows {
        covered
            .entry(row.try_get("maintenance_window_id")?)
            .or_default()
            .insert(row.try_get("monitor_id")?);
    }

    Ok(covered)
}

/// Windows that are in progress or still to come, each with its current or next occurrence, soonest first.
pub async fn ahead() -> laravel::Result<Vec<(MaintenanceWindow, Occurrence)>> {
    let now = laravel::now().timestamp();

    let windows = MaintenanceWindow::query()
        .filter(MaintenanceWindow::ends_at.gt(now) | MaintenanceWindow::recurrence.is_not_null())
        .with(MaintenanceWindow::monitors)
        .order_by(MaintenanceWindow::id.asc())
        .get()
        .await?;

    let mut ahead: Vec<(MaintenanceWindow, Occurrence)> = windows
        .into_iter()
        .filter_map(|window| {
            let next = window.next_occurrence(now)?;

            Some((window, next))
        })
        .collect();
    ahead.sort_by_key(|(_, next)| next.starts_at);

    Ok(ahead)
}

/// Keeps every monitor under maintenance due, so the first scheduler run after its window checks it straight away.
pub async fn hold_due(maintenance: &Maintenance) -> laravel::Result<()> {
    if maintenance.is_empty() {
        return Ok(());
    }

    let now = laravel::now().timestamp();
    let held = Monitor::query().filter(Monitor::next_check_at.gt(now));
    let held = match maintenance.monitor_ids() {
        Some(ids) => held.filter(Monitor::id.is_in(ids)),
        None => held,
    };

    update!(held { next_check_at: now }).await?;

    Ok(())
}

/// When the latest window covering the monitor ended, if that was less than `within` ago.
pub async fn ended_within(monitor_id: Uuid, within: Span) -> laravel::Result<Option<Timestamp>> {
    let now = laravel::now().timestamp();
    let since = laravel::now().checked_sub(within)?.timestamp();

    let mut windows = MaintenanceWindow::query()
        .filter(
            MaintenanceWindow::starts_at.lt(now)
                & (MaintenanceWindow::ends_at.gt(since) | MaintenanceWindow::recurrence.is_not_null()),
        )
        .get()
        .await?;
    windows.retain(|window| window.last_ended(now).is_some_and(|ended_at| ended_at > since));

    let covered = covered_by(&windows).await?;

    Ok(windows
        .iter()
        .filter(|window| window.all_monitors || covered.get(&window.id).is_some_and(|ids| ids.contains(&monitor_id)))
        .filter_map(|window| window.last_ended(now))
        .max())
}
