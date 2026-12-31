use std::collections::HashSet;

use laravel::db;
use laravel::errors::Status;
use laravel::model::{SyncChanges, create, update};
use laravel::str::Uuid;
use laravel::time::{Span, Timestamp, ToSpan};
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::changes::{self, Change};
use crate::actions::coverage::{self, Coverage, Selection};
use crate::actions::identity::{self, Identity, KeyTaken, Saved};
use crate::actions::logs::Event;
use crate::actions::status_pages;
use crate::models::{
    ApiAccess, ApiKey, Label, MaintenanceWindow, ManagedBy, Monitor, Occurrence, Recurrence, Selector,
};

/// Everything a person or API client chooses about a maintenance window.
pub struct MaintenanceSettings {
    pub title: String,
    pub description: Option<String>,
    pub schedule: Schedule,
    pub covers: Selection,
    pub identity: Identity,
    pub author: Author,
}

/// Work that starts now and lasts so many minutes, unless it is renewed or finished.
pub struct Start {
    pub title: String,
    pub description: Option<String>,
    pub minutes: i32,
    pub covers: Selection,
    pub identity: Identity,
    pub author: Author,
}

/// The API key that asks, if it is not a person.
#[derive(Clone, Copy, Debug, Default)]
pub struct Author {
    pub api_key_id: Option<Uuid>,
    /// Holds a key that may only do maintenance to the windows it made.
    pub is_limited: bool,
}

impl Author {
    pub fn of(key: &ApiKey) -> Self {
        Self {
            api_key_id: Some(key.id),
            is_limited: key.access == ApiAccess::Maintenance,
        }
    }

    /// Whether the window is any business of theirs. One that an admin made to cover everything no longer is.
    pub fn may_touch(&self, window: &MaintenanceWindow) -> bool {
        !self.is_limited || self.api_key_id.is_some() && window.api_key_id == self.api_key_id && !window.all_monitors
    }
}

/// Why work cannot be given more time.
#[derive(Debug, thiserror::Error, Status)]
pub enum NotRunning {
    #[error("A repeating maintenance window cannot be extended.")]
    #[status(409)]
    Repeats,
    #[error("The maintenance window is not in progress.")]
    #[status(409)]
    NotInProgress,
}

#[derive(Clone)]
pub enum Schedule {
    Once { starts_at: Timestamp, ends_at: Timestamp },
    Repeating(Recurrence),
}

impl Schedule {
    pub fn once(starts_at: Timestamp, ends_at: Timestamp) -> Self {
        Schedule::Once {
            starts_at: as_stored(starts_at),
            ends_at: as_stored(ends_at),
        }
    }

    // A repeating window is stored with its first occurrence from now on, which is also where the series begins...
    pub fn first_occurrence(&self) -> laravel::Result<(Occurrence, Option<Recurrence>)> {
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
    /// Whether this is work that happens once and goes on right now.
    pub fn is_in_progress(&self) -> bool {
        match *self {
            Schedule::Once { starts_at, ends_at } => Occurrence { starts_at, ends_at }.is_in_progress(),
            Schedule::Repeating(_) => false,
        }
    }

    /// The start, the end and the recurrence, of which it has either the first two or the last.
    pub fn parts(&self) -> (Option<Timestamp>, Option<Timestamp>, Option<&Recurrence>) {
        match self {
            Schedule::Once { starts_at, ends_at } => (Some(*starts_at), Some(*ends_at), None),
            Schedule::Repeating(recurrence) => (None, None, Some(recurrence)),
        }
    }

    /// Whether the window is already planned like this. Work that was finished early has a new end, but its plan is
    /// still the old one: sent again, that plan does not start the work anew.
    pub fn is_plan_of(&self, window: &MaintenanceWindow) -> bool {
        match self {
            Schedule::Once { starts_at, ends_at } => {
                window.recurrence.is_none()
                    && window.starts_at == *starts_at
                    && (window.ends_at == *ends_at || window.is_past() && window.planned_ends_at == Some(*ends_at))
            }
            Schedule::Repeating(recurrence) => window.recurrence.as_ref().is_some_and(|it| it.repeats_like(recurrence)),
        }
    }
}

/// The time as the database keeps it, in microseconds. A finer one would differ from itself once it is read back, and a
/// plan that is sent again would look like a new one.
fn as_stored(time: Timestamp) -> Timestamp {
    Timestamp::from_microsecond(time.as_microsecond()).unwrap_or(time)
}

/// The windows in effect right now, read once and asked about many monitors.
pub struct Maintenance {
    windows: Vec<Active>,
}

struct Active {
    window: MaintenanceWindow,
    coverage: Coverage,
}

impl Maintenance {
    pub fn covers(&self, monitor_id: Uuid) -> bool {
        self.windows.iter().any(|active| active.coverage.covers(monitor_id))
    }

    /// When the last of the windows over a monitor ends, if any is.
    pub fn ends_for(&self, monitor_id: Uuid) -> Option<Timestamp> {
        let now = laravel::now().timestamp();

        self.windows
            .iter()
            .filter(|active| active.coverage.covers(monitor_id))
            .filter_map(|active| active.window.next_occurrence(now))
            .map(|occurrence| occurrence.ends_at)
            .max()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// The covered monitors, or `None` when a window covers all of them.
    pub fn monitor_ids(&self) -> Option<Vec<Uuid>> {
        let mut ids: HashSet<Uuid> = HashSet::new();

        for active in &self.windows {
            match &active.coverage {
                Coverage::All => return None,
                Coverage::Only(covered) => ids.extend(covered),
            }
        }

        Some(ids.into_iter().collect())
    }
}

/// A window that is in progress or still to come, with its current or next occurrence.
pub struct Ahead {
    pub window: MaintenanceWindow,
    pub next: Occurrence,
    /// What it covers as things are now.
    pub coverage: Coverage,
}

pub async fn create(settings: MaintenanceSettings) -> laravel::Result<MaintenanceWindow> {
    let key = settings.identity.asked();
    let created = db::transaction(async |_| {
        settings.identity.claim::<MaintenanceWindow>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await;
    let window = identity::or_taken::<MaintenanceWindow, _>(created, key.as_deref()).await?;
    status_pages::forget_all().await?;

    Ok(window)
}

pub async fn update(
    window: MaintenanceWindow,
    settings: MaintenanceSettings,
) -> laravel::Result<Saved<MaintenanceWindow>> {
    let key = settings.identity.asked();
    let saved = db::transaction(async |_| Box::pin(change(window.id, settings)).await).await;

    show_changes(identity::or_taken::<MaintenanceWindow, _>(saved, key.as_deref()).await?).await
}

/// Updates the window with this key, or creates it when there is none.
pub async fn put(key: &str, settings: MaintenanceSettings) -> laravel::Result<Saved<MaintenanceWindow>> {
    let saved = db::transaction(async |_| match identity::reserve::<MaintenanceWindow>(key).await? {
        Some(id) => Box::pin(change(id, settings)).await,
        None => Ok(Saved::Created(Box::pin(insert(settings)).await?)),
    })
    .await;

    show_changes(identity::or_taken::<MaintenanceWindow, _>(saved, Some(key)).await?).await
}

async fn show_changes(saved: Saved<MaintenanceWindow>) -> laravel::Result<Saved<MaintenanceWindow>> {
    if !saved.is_unchanged() {
        status_pages::forget_all().await?;
    }

    Ok(saved)
}

async fn insert(settings: MaintenanceSettings) -> laravel::Result<MaintenanceWindow> {
    let author = settings.author;
    let wanted = settings.wanted(None).await?;

    if wanted.schedule.is_in_progress() {
        wanted.covers.ensure_not_empty().await?;
    }

    add(laravel::str::uuid7(), wanted, author.api_key_id).await
}

async fn change(id: Uuid, settings: MaintenanceSettings) -> laravel::Result<Saved<MaintenanceWindow>> {
    let window = held(id).await?;
    settings
        .identity
        .claim::<MaintenanceWindow>(window.key.as_ref())
        .await?;

    let mut stored = Stored::load(window).await?;
    let wanted = settings.wanted(Some(&stored)).await?;
    let changed = changes::logged(&compare(&stored, &wanted, &|id| id.to_string()));

    if !changed.is_empty() {
        if wanted.has_to_find_something(Some(&stored)) {
            wanted.covers.ensure_not_empty().await?;
        }
        write(&mut stored, wanted).await?;
    }

    Ok(Saved::changed(stored.window, changed))
}

/// A window with the monitors chosen one by one.
#[derive(Clone)]
pub struct Stored {
    pub window: MaintenanceWindow,
    /// In the order of their ids.
    pub monitor_ids: Vec<Uuid>,
}

impl Stored {
    async fn load(window: MaintenanceWindow) -> laravel::Result<Self> {
        let mut monitor_ids: Vec<Uuid> = window.monitors().query().pluck(Monitor::id).await?;
        monitor_ids.sort_unstable();

        Ok(Self { window, monitor_ids })
    }
}

/// Everything about a window, with what its settings leave out filled in.
pub struct Wanted {
    pub title: String,
    pub description: Option<String>,
    pub schedule: Schedule,
    /// With the monitors in the order of their ids.
    pub covers: Selection,
    pub key: Option<String>,
    pub managed_by: Option<ManagedBy>,
}

impl MaintenanceSettings {
    async fn wanted(mut self, stored: Option<&Stored>) -> laravel::Result<Wanted> {
        self.covers = self.covers.existing().await?;

        Ok(self.wanted_of(stored))
    }

    /// What the window becomes with these settings, which cover monitors that exist.
    pub fn wanted_of(self, stored: Option<&Stored>) -> Wanted {
        let window = stored.map(|stored| &stored.window);

        Wanted {
            title: self.title,
            description: self.description,
            schedule: self.schedule,
            covers: self.covers.kept(window.and_then(|window| window.selector.as_ref())),
            key: self.identity.key_or(window.and_then(|window| window.key.as_ref())),
            managed_by: self
                .identity
                .managed_by_or(window.and_then(|window| window.managed_by.as_ref())),
        }
    }
}

impl Wanted {
    /// Whether saving this has work in progress that only just began, or that covers something else by its selector.
    /// Whoever does that counts on their monitors being quiet.
    pub fn has_to_find_something(&self, stored: Option<&Stored>) -> bool {
        match stored.map(|stored| &stored.window) {
            Some(window) if self.schedule.is_plan_of(window) => {
                window.recurrence.is_none() && window.is_active() && self.covers.selector != window.selector
            }
            _ => self.schedule.is_in_progress(),
        }
    }
}

/// The fields in which the window differs. `name_of` tells what to call monitors and labels.
pub fn compare(stored: &Stored, wanted: &Wanted, name_of: &dyn Fn(Uuid) -> String) -> Vec<Change> {
    let window = &stored.window;
    let mut changes = Vec::new();
    macro_rules! compare_fields {
        ($($field:literal: $from:expr, $to:expr;)+) => {
            $(if $from != $to {
                changes.push(Change::new($field, &$from, &$to));
            })+
        };
    }
    compare_fields! {
        "title": window.title, wanted.title;
        "description": window.description, wanted.description;
        "key": window.key, wanted.key;
        "managed_by": window.managed_by, wanted.managed_by;
        "all_monitors": window.all_monitors, wanted.covers.all_monitors;
    }

    if !wanted.schedule.is_plan_of(window) {
        let once = |time: Timestamp| window.recurrence.is_none().then_some(time);
        let (starts_at, ends_at, recurrence) = wanted.schedule.parts();
        compare_fields! {
            "starts_at": once(window.starts_at), starts_at;
            "ends_at": once(window.ends_at), ends_at;
            "recurrence": window.recurrence.as_ref(), recurrence;
        }
    }
    if stored.monitor_ids != wanted.covers.monitor_ids {
        let (from, to) = (
            sorted_names(&stored.monitor_ids, name_of),
            sorted_names(&wanted.covers.monitor_ids, name_of),
        );

        changes.push(Change::new("monitors", from, to));
    }
    if window.selector != wanted.covers.selector {
        let show = |selector: &Option<Selector>| selector.as_ref().map(|selector| describe_selector(selector, name_of));

        changes.push(Change::new(
            "selector",
            show(&window.selector),
            show(&wanted.covers.selector),
        ));
    }

    changes
}

pub fn sorted_names(ids: &[Uuid], name_of: &dyn Fn(Uuid) -> String) -> Vec<String> {
    let mut names: Vec<String> = ids.iter().map(|id| name_of(*id)).collect();
    names.sort();

    names
}

/// A selector the way someone writes it.
pub fn describe_selector(selector: &Selector, name_of: &dyn Fn(Uuid) -> String) -> Value {
    let named = |labels: &Option<Vec<Label>>| {
        let ids: Vec<Uuid> = labels.as_ref()?.iter().map(|label| label.id).collect();

        Some(sorted_names(&ids, name_of))
    };
    let fields = ["tags", "groups", "environments", "services"].into_iter();
    let said = fields
        .zip(selector.fields().map(named))
        .filter_map(|(field, names)| Some((field.to_owned(), json!(names?))));

    Value::Object(said.collect())
}

/// Creates a window over monitors that exist.
pub async fn add(id: Uuid, wanted: Wanted, api_key_id: Option<Uuid>) -> laravel::Result<MaintenanceWindow> {
    let (first, recurrence) = wanted.schedule.first_occurrence()?;
    let window = create!(MaintenanceWindow {
        id,
        title: wanted.title,
        description: wanted.description,
        starts_at: first.starts_at,
        ends_at: first.ends_at,
        recurrence,
        all_monitors: wanted.covers.all_monitors,
        selector: wanted.covers.selector,
        key: wanted.key,
        managed_by: wanted.managed_by,
        api_key_id,
    })
    .await?;

    window.monitors().sync(&wanted.covers.monitor_ids).await?;

    Ok(window)
}

/// Saves everything about a window. A plan that is still the same is not begun anew.
pub async fn write(stored: &mut Stored, wanted: Wanted) -> laravel::Result<()> {
    let window = &mut stored.window;

    if !wanted.schedule.is_plan_of(window) {
        let (first, recurrence) = wanted.schedule.first_occurrence()?;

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
        title: wanted.title,
        description: wanted.description,
        all_monitors: wanted.covers.all_monitors,
        selector: wanted.covers.selector,
        key: wanted.key,
        managed_by: wanted.managed_by,
    })
    .await?;

    if stored.monitor_ids != wanted.covers.monitor_ids {
        window.monitors().sync(&wanted.covers.monitor_ids).await?;
    }

    Ok(())
}

/// Has the window cover something else. Work that is in progress has to find something there, when it only just began
/// or when its selector changed.
async fn cover(
    window: &mut MaintenanceWindow,
    covers: &Selection,
    has_begun: bool,
) -> laravel::Result<SyncChanges<Uuid>> {
    let covered = covers.clone().existing().await?.kept(window.selector.as_ref());

    if window.recurrence.is_none() && window.is_active() && (has_begun || covered.selector != window.selector) {
        covers.ensure_not_empty().await?;
    }

    update!(window {
        all_monitors: covered.all_monitors,
        selector: covered.selector,
    })
    .await?;

    window.monitors().sync(&covered.monitor_ids).await
}

/// The window as it is once nobody else is changing it, until this transaction ends.
async fn held(id: Uuid) -> laravel::Result<MaintenanceWindow> {
    identity::hold::<MaintenanceWindow>(id).await?;

    MaintenanceWindow::find_or_fail(id).await
}

/// Starts work now, and says what to put in the log about it. With the key of work that is over that work starts again.
/// With the key of work in progress it goes on, for at least as long as asked: whoever starts counts on that time, also
/// when an earlier run was broken off and left its window behind.
pub async fn start(start: Start) -> laravel::Result<(Saved<MaintenanceWindow>, Option<Event>)> {
    let key = start.identity.asked();
    let started = db::transaction(async |_| {
        let stored = match &start.identity.key {
            Some(Some(key)) => identity::reserve::<MaintenanceWindow>(key).await?,
            _ => None,
        };

        match stored {
            Some(id) => Box::pin(start_again(id, start)).await,
            None => {
                let now = as_stored(laravel::now().timestamp());
                let window = Box::pin(insert(MaintenanceSettings {
                    title: start.title,
                    description: start.description,
                    schedule: Schedule::once(now, now + start.minutes.minutes()),
                    covers: start.covers,
                    identity: start.identity,
                    author: start.author,
                }))
                .await?;

                Ok((Saved::Created(window), Some(Event::MaintenanceStarted)))
            }
        }
    })
    .await;
    let (saved, event) = identity::or_taken::<MaintenanceWindow, _>(started, key.as_deref()).await?;

    Ok((show_changes(saved).await?, event))
}

async fn start_again(id: Uuid, start: Start) -> laravel::Result<(Saved<MaintenanceWindow>, Option<Event>)> {
    let mut window = held(id).await?;
    let now = as_stored(laravel::now().timestamp());
    let is_planned = window.recurrence.is_some() || window.starts_at > now;

    // A start never replaces what someone planned: the plan would be gone without a trace.
    if is_planned || !start.author.may_touch(&window) {
        let key = window.key.clone().unwrap_or_default();

        return Err(KeyTaken { key, id }.into());
    }

    let is_over = window.ends_at <= now;
    let saved_at = window.updated_at;

    if is_over {
        update!(window {
            starts_at: now,
            ends_at: now + start.minutes.minutes(),
            planned_ends_at: None,
        })
        .await?;
    }

    let changes = cover(&mut window, &start.covers, is_over).await?;

    update!(window {
        title: start.title,
        description: start.description,
        managed_by: start.identity.managed_by_or(window.managed_by.as_ref()),
    })
    .await?;

    let is_changed = window.updated_at != saved_at || changes != SyncChanges::default();
    let added = lengthen(&mut window, start.minutes).await?;
    let event = match () {
        () if is_over => Some(Event::MaintenanceStarted),
        () if is_changed => Some(Event::MaintenanceUpdated),
        // The same request sent again moves the end by the seconds in between, which is not worth a line.
        () => added
            .filter(|seconds| *seconds >= 60)
            .map(|_| Event::MaintenanceExtended),
    };

    Ok((Saved::updated(window, is_changed || added.is_some()), event))
}

/// Has the work go on for at least so many minutes from now, and returns by how many seconds that moved its end.
async fn lengthen(window: &mut MaintenanceWindow, minutes: i32) -> laravel::Result<Option<i64>> {
    let ends_at = as_stored(laravel::now().timestamp()) + minutes.minutes();

    if window.ends_at >= ends_at {
        return Ok(None);
    }

    let added = ends_at.as_second() - window.ends_at.as_second();
    update!(window { ends_at }).await?;

    Ok(Some(added))
}

/// Ends the occurrence in progress now, and has its monitors checked. One-off work is over for good; a repeating window
/// comes back next time. Work that is not in progress stays as it is.
pub async fn finish(window: MaintenanceWindow) -> laravel::Result<Saved<MaintenanceWindow>> {
    let saved = db::transaction(async |_| {
        let now = as_stored(laravel::now().timestamp());
        // Monitors come before windows wherever both are held, or two could wait for each other...
        if window.is_active() {
            waiting(&coverage::of_one(&window).await?, now).await?;
        }
        let mut window = held(window.id).await?;

        if !window.is_active() {
            return Ok(Saved::Unchanged(window));
        }

        // The scheduler does this for every window in progress, but one can come and go between two of its rounds.
        check_soon(&coverage::of_one(&window).await?, now).await?;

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

        Ok(Saved::updated(window, true))
    })
    .await?;

    show_changes(saved).await
}

/// Moves the end of one-off work in progress further away.
pub async fn extend(window: MaintenanceWindow, minutes: i32) -> laravel::Result<MaintenanceWindow> {
    let window = db::transaction(async |_| {
        let mut window = running(window.id).await?;
        let ends_at = window.ends_at + minutes.minutes();
        update!(window { ends_at }).await?;

        Ok(window)
    })
    .await?;
    status_pages::forget_all().await?;

    Ok(window)
}

/// Has one-off work in progress go on for at least so many minutes from now. Unlike an extension it can be repeated
/// without adding up. Work that is over stays over, or a script that renews in the background would revive it.
pub async fn renew(window: MaintenanceWindow, minutes: i32) -> laravel::Result<Saved<MaintenanceWindow>> {
    let saved = db::transaction(async |_| {
        let mut window = running(window.id).await?;
        let added = lengthen(&mut window, minutes).await?;

        Ok(Saved::updated(window, added.is_some()))
    })
    .await?;

    show_changes(saved).await
}

async fn running(id: Uuid) -> laravel::Result<MaintenanceWindow> {
    let window = held(id).await?;

    if window.recurrence.is_some() {
        return Err(NotRunning::Repeats.into());
    }

    if !window.is_active() {
        return Err(NotRunning::NotInProgress.into());
    }

    Ok(window)
}

pub async fn delete(window: MaintenanceWindow) -> laravel::Result<()> {
    window.delete().await?;

    status_pages::forget_all().await
}

impl Selection {
    /// Without the monitors that were deleted while the form was open, instead of failing the save.
    async fn existing(mut self) -> laravel::Result<Self> {
        let monitors = Monitor::find_many(std::mem::take(&mut self.monitor_ids)).await?;
        self.monitor_ids = monitors.iter().map(|monitor| monitor.id).collect();

        if let Some(problem) = self.problem() {
            invalid!(monitor_ids => problem);
        }

        Ok(self)
    }

    /// Why no window can cover this, if so.
    pub fn problem(&self) -> Option<&'static str> {
        let is_empty = !self.all_monitors && self.monitor_ids.is_empty() && self.selector.is_none();

        is_empty.then_some("Choose at least one monitor, or cover all of them.")
    }

    /// What a window keeps of this. One over all monitors keeps no list, so monitors added later are covered too.
    fn kept(mut self, current: Option<&Selector>) -> Self {
        if self.all_monitors {
            return Self {
                all_monitors: true,
                ..Self::default()
            };
        }

        self.monitor_ids.sort_unstable();
        self.monitor_ids.dedup();
        // The same labels under a new name are no change.
        if let Some(current) = current.filter(|current| self.selector.as_ref().is_some_and(|it| it.picks_like(current)))
        {
            self.selector = Some(current.clone());
        }

        self
    }
}

pub async fn current() -> laravel::Result<Maintenance> {
    in_effect(None).await
}

/// The same for whoever asks about only these monitors: of others it knows nothing. Whatever happens once per check
/// or outage uses this, as `current` reads everything the windows in progress cover.
pub async fn current_for(monitor_ids: &[Uuid]) -> laravel::Result<Maintenance> {
    in_effect(Some(monitor_ids)).await
}

/// Whether the monitor is under maintenance now.
pub async fn is_over(monitor_id: Uuid) -> laravel::Result<bool> {
    Ok(current_for(&[monitor_id]).await?.covers(monitor_id))
}

async fn in_effect(among: Option<&[Uuid]>) -> laravel::Result<Maintenance> {
    let now = laravel::now().timestamp();

    let mut windows = MaintenanceWindow::query()
        .filter(
            MaintenanceWindow::starts_at.le(now)
                & (MaintenanceWindow::ends_at.gt(now) | MaintenanceWindow::recurrence.is_not_null()),
        )
        .get()
        .await?;
    windows.retain(|window| window.is_active_at(now));

    let mut covered = coverage::of(&windows, among).await?;
    let windows = windows
        .into_iter()
        .filter_map(|window| {
            Some(Active {
                coverage: covered.remove(&window.id)?,
                window,
            })
        })
        .collect();

    Ok(Maintenance { windows })
}

/// Windows that are in progress or still to come, soonest first. Asked about one monitor, only those that cover it.
pub async fn ahead(monitor_id: Option<Uuid>) -> laravel::Result<Vec<Ahead>> {
    let now = laravel::now().timestamp();

    let windows = MaintenanceWindow::query()
        .filter(MaintenanceWindow::ends_at.gt(now) | MaintenanceWindow::recurrence.is_not_null())
        .order_by(MaintenanceWindow::id.asc())
        .get()
        .await?;
    let mut covered = coverage::of(&windows, monitor_id.as_ref().map(std::slice::from_ref)).await?;

    let mut ahead: Vec<Ahead> = windows
        .into_iter()
        .filter_map(|window| {
            Some(Ahead {
                next: window.next_occurrence(now)?,
                coverage: covered.remove(&window.id)?,
                window,
            })
        })
        .filter(|ahead| monitor_id.is_none_or(|id| ahead.coverage.covers(id)))
        .collect();
    ahead.sort_by_key(|ahead| ahead.next.starts_at);

    Ok(ahead)
}

/// Keeps every monitor under maintenance due, so the first scheduler run after its window checks it straight away.
pub async fn hold_due(maintenance: &Maintenance) -> laravel::Result<()> {
    if maintenance.is_empty() {
        return Ok(());
    }

    let covered = match maintenance.monitor_ids() {
        Some(ids) => Coverage::Only(ids.into_iter().collect()),
        None => Coverage::All,
    };

    check_soon(&covered, laravel::now().timestamp()).await
}

async fn check_soon(coverage: &Coverage, now: Timestamp) -> laravel::Result<()> {
    db::transaction(async |_| {
        let ids = waiting(coverage, now).await?;
        update!(Monitor::query().filter(Monitor::id.is_in(&ids) & Monitor::next_check_at.gt(now)) {
            next_check_at: now,
        })
        .await?;

        Ok(())
    })
    .await
}

/// The covered monitors that are not due yet, held in the order a change to many monitors takes them.
async fn waiting(coverage: &Coverage, now: Timestamp) -> laravel::Result<Vec<Uuid>> {
    let waiting = Monitor::query().filter(Monitor::next_check_at.gt(now));
    let waiting = match coverage {
        Coverage::Only(ids) => waiting.filter(Monitor::id.is_in(ids.iter().copied().collect::<Vec<Uuid>>())),
        Coverage::All => waiting,
    };
    let ids: Vec<Uuid> = waiting.pluck(Monitor::id).await?;
    identity::hold_all::<Monitor>(&ids).await?;

    Ok(ids)
}

/// When the latest window covering the monitor ended, if that was less than `within` ago. What a window covered is not
/// kept, so this goes by what it would cover now.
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

    let covered = coverage::of(&windows, Some(&[monitor_id])).await?;

    Ok(windows
        .iter()
        .filter(|window| covered[&window.id].covers(monitor_id))
        .filter_map(|window| window.last_ended(now))
        .max())
}
