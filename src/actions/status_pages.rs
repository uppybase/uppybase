use std::collections::HashMap;

use laravel::cache;
use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::{Deserialize, Serialize};

use crate::actions::identity::{self, Identity, Saved, differing};
use crate::actions::logs::{self, Event};
use crate::actions::mail_settings;
use crate::actions::maintenance::{self, Ahead, Maintenance};
use crate::actions::names;
use crate::actions::offboarding;
use crate::actions::page_services::{self, PageServices, Placement, PublicReport, PublicService};
use crate::actions::services::Link;
use crate::actions::uptime::{self, Slice};
use crate::http::middleware::host_of;
use laravel::model::joined;

use crate::models::{
    Announcement, AnnouncementLevel, Incident, Monitor, MonitorStatus, PagePlacement, PageTheme, Recurrence, Service,
    ServiceStatus, StatusPage,
};

const HISTORY_DAYS: i64 = 90;
const INCIDENT_DAYS: i64 = 14;
const INCIDENTS: u64 = 20;

/// What a visitor sees. It deliberately leaves out targets, check messages, incident causes, and which monitors and
/// other services are behind a service.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicStatus {
    pub overall: Overall,
    pub announcements: Vec<PublicAnnouncement>,
    pub reports: Vec<PublicReport>,
    pub services: Vec<PublicService>,
    pub monitors: Vec<PublicMonitor>,
    /// Unix seconds at which the first day of the monitors' history starts.
    pub history_starts_at: i64,
    pub incidents: Vec<PublicIncident>,
    pub maintenance: Vec<PublicMaintenance>,
    pub generated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overall {
    Operational,
    PartialOutage,
    MajorOutage,
    Maintenance,
    Unknown,
}

/// What the team is telling visitors right now, newest first. Resolved announcements leave the page.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicAnnouncement {
    pub title: String,
    pub body: Option<String>,
    pub level: AnnouncementLevel,
    pub posted_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicMonitor {
    pub name: String,
    /// The group heading the monitor is listed under, if it has one.
    pub group: Option<String>,
    pub status: MonitorStatus,
    pub paused: bool,
    pub maintenance: bool,
    pub uptime: Option<f64>,
    /// One for each day since `history_starts_at`, oldest first.
    pub days: Vec<Slice>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicIncident {
    /// The monitor or the service that was down.
    pub name: String,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
}

/// Planned work on something the page shows, named only by what the page itself lists.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicMaintenance {
    /// Left out, like the description, when the work is only on parts inside a service: it is written for the team
    /// and may name what the page hides.
    pub title: Option<String>,
    pub description: Option<String>,
    /// The occurrence in progress, or else the next one.
    pub starts_at: Timestamp,
    pub ends_at: Timestamp,
    pub recurrence: Option<Recurrence>,
    pub active: bool,
    /// The monitors and services it touches.
    pub affects: Vec<String>,
}

/// A public page can be hit by anyone, so its 90-day aggregation is computed at most twice a minute.
pub async fn public_status(page: &StatusPage) -> laravel::Result<PublicStatus> {
    cache::remember(&page.cache_key(), 30.seconds(), async || summarize(page).await).await
}

/// The headline state of each of these pages, whose `monitors` and `services` are loaded, without the history behind
/// it. Takes every service there is, as one on a page can be down because of one that is on none.
pub fn overalls(pages: &[StatusPage], services: &[Service], links: &[Link], maintenance: &Maintenance) -> Vec<Overall> {
    let statuses = page_services::statuses(services, links, maintenance);

    pages
        .iter()
        .map(|page| {
            let services = page
                .services
                .iter()
                .filter_map(|placed| statuses.get(&placed.service_id).copied());
            let states: Vec<ServiceStatus> = page
                .monitors
                .iter()
                .map(|monitor| state(monitor, maintenance))
                .chain(services)
                .collect();

            overall(&states)
        })
        .collect()
}

/// Planned maintenance and incidents people report can change what every page shows, so all cached payloads are
/// dropped.
pub async fn forget_all() -> laravel::Result<()> {
    for page in StatusPage::query().get().await? {
        cache::forget(&page.cache_key()).await?;
    }

    Ok(())
}

async fn summarize(page: &StatusPage) -> laravel::Result<PublicStatus> {
    let monitors = in_page_order(page).await?;
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();

    let mut history = uptime::daily_history(&ids, HISTORY_DAYS).await?;
    let history_starts_at = uptime::starts_at(&history);
    let downtime = uptime::downtime(&ids, history_starts_at).await?;
    let page_services = PageServices::of(page).await?;
    let incidents = recent_incidents(&monitors, &ids, &page_services).await?;
    let current = maintenance::current().await?;
    let overall = overall(&states(&monitors, &page_services, &current));
    let maintenance = planned_maintenance(&monitors, &page_services).await?;
    let services = page_services.public(&current, HISTORY_DAYS).await?;
    let announcements = page
        .announcements()
        .filter(Announcement::resolved_at.is_null())
        .order_by(Announcement::created_at.desc())
        .order_by(Announcement::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|announcement| PublicAnnouncement {
            title: announcement.title,
            body: announcement.body,
            level: announcement.level,
            posted_at: announcement.created_at,
        })
        .collect();

    let monitors = monitors
        .into_iter()
        .map(|monitor| {
            let buckets = history.remove(&monitor.id).unwrap_or_default();
            let down_seconds = downtime.get(&monitor.id).copied().unwrap_or(0);

            PublicMonitor {
                uptime: uptime::share(&monitor, &buckets, down_seconds),
                group: monitor.group.as_ref().map(|group| group.name.clone()),
                name: monitor.name,
                status: monitor.status,
                paused: monitor.paused,
                maintenance: current.covers(monitor.id),
                days: buckets.iter().map(Slice::from).collect(),
            }
        })
        .collect();

    Ok(PublicStatus {
        overall,
        announcements,
        reports: page_services.reports(&current).await?,
        services,
        monitors,
        history_starts_at,
        incidents,
        maintenance,
        generated_at: laravel::now().timestamp(),
    })
}

/// Monitors as the page lists them. A group stays together and takes the place of its first monitor;
/// monitors outside any group come last, and groups nobody ordered follow each other by name.
pub async fn in_page_order(page: &StatusPage) -> laravel::Result<Vec<Monitor>> {
    let placed = page.placed_monitors().await?;
    let group_of = |monitor: &Monitor| monitor.group.as_ref().map(|group| group.name.to_lowercase());

    let mut first_position: HashMap<Option<String>, i32> = HashMap::new();
    for monitor in &placed {
        first_position.entry(group_of(monitor)).or_insert(monitor.join.position);
    }

    let mut monitors: Vec<(i32, Monitor)> = placed
        .into_iter()
        .map(|monitor| (first_position[&group_of(&monitor)], monitor.model))
        .collect();
    monitors.sort_by_key(|(first, monitor)| {
        let group = group_of(monitor);

        (group.is_none(), *first, group)
    });

    Ok(monitors.into_iter().map(|(_, monitor)| monitor).collect())
}

/// The incidents the page lists, newest first.
pub async fn incidents(page: &StatusPage) -> laravel::Result<Vec<PublicIncident>> {
    let monitors = in_page_order(page).await?;
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();

    recent_incidents(&monitors, &ids, &PageServices::of(page).await?).await
}

async fn recent_incidents(
    monitors: &[Monitor],
    ids: &[Uuid],
    services: &PageServices,
) -> laravel::Result<Vec<PublicIncident>> {
    let since = laravel::now().minus(INCIDENT_DAYS.days()).timestamp();

    let incidents = Incident::query()
        .filter(Incident::monitor_id.is_in(ids.to_vec()) & Incident::started_at.ge(since))
        .order_by(Incident::started_at.desc())
        .limit(INCIDENTS)
        .get()
        .await?;

    let of_monitors = incidents.into_iter().filter_map(|incident| {
        let monitor = monitors
            .iter()
            .find(|monitor| Some(monitor.id) == incident.monitor_id)?;

        Some(PublicIncident {
            name: monitor.name.clone(),
            started_at: incident.started_at,
            resolved_at: incident.resolved_at,
        })
    });
    let of_services = services
        .outages(since.as_second())
        .await?
        .into_iter()
        .filter(|(_, outage)| outage.started_at >= since)
        .map(|(name, outage)| PublicIncident {
            name,
            started_at: outage.started_at,
            resolved_at: outage.ended_at,
        });

    let mut incidents: Vec<PublicIncident> = of_monitors.chain(of_services).collect();
    incidents.sort_by_key(|incident| std::cmp::Reverse(incident.started_at));
    incidents.truncate(INCIDENTS as usize);

    Ok(incidents)
}

async fn planned_maintenance(monitors: &[Monitor], services: &PageServices) -> laravel::Result<Vec<PublicMaintenance>> {
    let now = laravel::now().timestamp();
    let windows = maintenance::ahead(None).await?;

    Ok(windows
        .iter()
        .filter_map(|Ahead { window, next, coverage }| {
            let covered: Vec<String> = monitors
                .iter()
                .filter(|monitor| coverage.covers(monitor.id))
                .map(|monitor| monitor.name.clone())
                .collect();

            let is_public = !covered.is_empty();
            let affects = [services.touched_by(coverage), covered].concat();

            (!affects.is_empty()).then(|| PublicMaintenance {
                title: is_public.then(|| window.title.clone()),
                description: window.description.clone().filter(|_| is_public),
                starts_at: next.starts_at,
                ends_at: next.ends_at,
                recurrence: window.recurrence.clone(),
                active: next.starts_at <= now,
                affects,
            })
        })
        .take(10)
        .collect())
}

/// How everything on the page stands, to visitors.
fn states(monitors: &[Monitor], services: &PageServices, maintenance: &Maintenance) -> Vec<ServiceStatus> {
    monitors
        .iter()
        .map(|monitor| state(monitor, maintenance))
        .chain(services.shown(maintenance).into_iter().map(|shown| shown.status))
        .collect()
}

fn state(monitor: &Monitor, maintenance: &Maintenance) -> ServiceStatus {
    match monitor.status {
        _ if monitor.paused => ServiceStatus::Paused,
        _ if maintenance.covers(monitor.id) => ServiceStatus::Maintenance,
        MonitorStatus::Down => ServiceStatus::Down,
        MonitorStatus::Up => ServiceStatus::Up,
        MonitorStatus::Pending => ServiceStatus::Pending,
    }
}

/// A monitor or a service on a page, by the name and state visitors read.
#[derive(Clone, Debug)]
pub struct Shown {
    pub monitor_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    pub name: String,
    pub status: ServiceStatus,
}

impl Shown {
    /// The id of the monitor or the service.
    pub fn id(&self) -> Uuid {
        self.monitor_id.or(self.service_id).unwrap_or_default()
    }
}

/// Everything the page shows, services first, as the page itself does.
pub async fn shown(page: &StatusPage, maintenance: &Maintenance) -> laravel::Result<Vec<Shown>> {
    let monitors = in_page_order(page).await?;
    let mut shown = PageServices::of(page).await?.shown(maintenance);
    shown.extend(monitors.into_iter().map(|monitor| in_view(monitor, maintenance)));

    Ok(shown)
}

/// What the page shows of these monitors and services alone. An outage asks this of every page it is on, so it reads
/// nothing about the rest.
pub async fn shown_among(page: &StatusPage, subjects: &[Uuid]) -> laravel::Result<Vec<Shown>> {
    let monitors = page
        .monitors()
        .query()
        .filter(Monitor::id.is_in(subjects.to_vec()))
        .get()
        .await?;
    let services = PageServices::among(page, subjects).await?;
    let concerned: Vec<Uuid> = monitors
        .iter()
        .map(|monitor| monitor.id)
        .chain(services.monitor_ids())
        .collect();
    let maintenance = maintenance::current_for(&concerned).await?;

    let mut shown = services.shown(&maintenance);
    shown.extend(monitors.into_iter().map(|monitor| in_view(monitor, &maintenance)));

    Ok(shown)
}

fn in_view(monitor: Monitor, maintenance: &Maintenance) -> Shown {
    Shown {
        monitor_id: Some(monitor.id),
        service_id: None,
        status: state(&monitor, maintenance),
        name: monitor.name,
    }
}

// What is under maintenance is left out like what is paused, so planned work never reads as an outage...
fn overall(states: &[ServiceStatus]) -> Overall {
    let count = |status| states.iter().filter(|state| **state == status).count();
    let (down, degraded, up) = (
        count(ServiceStatus::Down),
        count(ServiceStatus::Degraded),
        count(ServiceStatus::Up),
    );
    let active = down + degraded + up + count(ServiceStatus::Pending);

    match (down, degraded, up) {
        (0, 0, 0) if count(ServiceStatus::Maintenance) > 0 => Overall::Maintenance,
        (0, 0, 0) => Overall::Unknown,
        (0, 0, _) => Overall::Operational,
        (down, _, _) if down == active => Overall::MajorOutage,
        _ => Overall::PartialOutage,
    }
}

/// Everything a person or API client chooses about a status page. A `None` keeps what the page already has.
pub struct StatusPageSettings {
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub published: Option<bool>,
    /// In the order the page lists them.
    pub monitor_ids: Option<Vec<Uuid>>,
    /// In the order the page lists them, before the monitors.
    pub services: Option<Vec<Placement>>,
    /// Like `description`, left out means none.
    pub custom_domain: Option<String>,
    pub logo_url: Option<String>,
    pub theme: Option<PageTheme>,
    pub footer_text: Option<String>,
    pub subscriptions_enabled: Option<bool>,
    pub outage_mails_enabled: Option<bool>,
    pub identity: Identity,
}

pub async fn create(settings: StatusPageSettings) -> laravel::Result<StatusPage> {
    let key = settings.identity.asked();
    let created = db::transaction(async |_| {
        settings.identity.claim::<StatusPage>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await;

    identity::or_taken::<StatusPage, _>(created, key.as_deref()).await
}

pub async fn update(page: StatusPage, settings: StatusPageSettings) -> laravel::Result<Saved<StatusPage>> {
    let key = settings.identity.asked();
    let saved = db::transaction(async |_| Box::pin(change(page.id, settings)).await).await;

    show_changes(identity::or_taken::<StatusPage, _>(saved, key.as_deref()).await?).await
}

/// Updates the page with this key, or creates it when there is none.
pub async fn put(key: &str, settings: StatusPageSettings) -> laravel::Result<Saved<StatusPage>> {
    let saved = db::transaction(async |_| match identity::reserve::<StatusPage>(key).await? {
        Some(id) => Box::pin(change(id, settings)).await,
        None => Ok(Saved::Created(Box::pin(insert(settings)).await?)),
    })
    .await;

    show_changes(identity::or_taken::<StatusPage, _>(saved, Some(key)).await?).await
}

/// Forgets what visitors saw, once the changes are there for the next visitor to read.
async fn show_changes(saved: Saved<StatusPage>) -> laravel::Result<Saved<StatusPage>> {
    if let Saved::Updated(page, _) = &saved {
        cache::forget(&page.cache_key()).await?;
    }

    Ok(saved)
}

async fn insert(settings: StatusPageSettings) -> laravel::Result<StatusPage> {
    names::lock().await?;
    ensure_slug_is_free(&settings.slug, None).await?;
    ensure_domain_is_free(settings.custom_domain.as_deref(), None).await?;
    let subscriptions_enabled = settings.subscriptions_enabled.unwrap_or(false);
    if subscriptions_enabled {
        ensure_mail_arrives().await?;
    }

    let page = create!(StatusPage {
        name: settings.name,
        slug: settings.slug,
        description: settings.description,
        published: settings.published.unwrap_or(false),
        custom_domain: settings.custom_domain,
        logo_url: settings.logo_url,
        theme: settings.theme.unwrap_or_default(),
        footer_text: settings.footer_text,
        subscriptions_enabled,
        outage_mails_enabled: settings.outage_mails_enabled.unwrap_or(false),
        key: settings.identity.key_or(None),
        managed_by: settings.identity.managed_by_or(None),
    })
    .await?;

    if subscriptions_enabled {
        logs::record(Event::SubscriptionsEnabled).on(&page).await?;
    }
    place(&page, settings.monitor_ids.unwrap_or_default()).await?;
    page_services::place(&page, settings.services.unwrap_or_default()).await?;

    Ok(page)
}

async fn change(id: Uuid, settings: StatusPageSettings) -> laravel::Result<Saved<StatusPage>> {
    identity::hold::<StatusPage>(id).await?;
    let mut page = StatusPage::find_or_fail(id).await?;
    settings.identity.claim::<StatusPage>(page.key.as_ref()).await?;
    names::lock().await?;
    ensure_slug_is_free(&settings.slug, Some(page.id)).await?;
    ensure_domain_is_free(settings.custom_domain.as_deref(), Some(page.id)).await?;

    let stored = page.clone();
    let published = settings.published.unwrap_or(page.published);
    let theme = settings.theme.unwrap_or(page.theme);
    let were_enabled = page.subscriptions_enabled;
    let subscriptions_enabled = settings.subscriptions_enabled.unwrap_or(were_enabled);
    let outage_mails_enabled = settings.outage_mails_enabled.unwrap_or(page.outage_mails_enabled);
    // Only turning it on asks for mail, so a page stays editable when the mail settings go away.
    if subscriptions_enabled && !were_enabled {
        ensure_mail_arrives().await?;
    }
    update!(page {
        name: settings.name,
        slug: settings.slug,
        description: settings.description,
        published,
        custom_domain: settings.custom_domain,
        logo_url: settings.logo_url,
        theme,
        footer_text: settings.footer_text,
        subscriptions_enabled,
        outage_mails_enabled,
        key: settings.identity.key_or(page.key.as_ref()),
        managed_by: settings.identity.managed_by_or(page.managed_by.as_ref()),
    })
    .await?;

    if page.published && !stored.published {
        Box::pin(offboarding::forget_pages(&[page.id])).await?;
    }

    if subscriptions_enabled != were_enabled {
        let event = match subscriptions_enabled {
            true => Event::SubscriptionsEnabled,
            false => Event::SubscriptionsDisabled,
        };
        logs::record(event).on(&page).await?;
    }

    let mut changed = differing!(
        stored,
        page,
        [
            name,
            slug,
            description,
            published,
            custom_domain,
            logo_url,
            theme,
            footer_text,
            subscriptions_enabled,
            outage_mails_enabled,
            key,
            managed_by,
        ]
    );

    if let Some(monitor_ids) = settings.monitor_ids
        && place(&page, monitor_ids).await?
    {
        changed.push("monitors".to_owned());
    }

    if let Some(services) = settings.services
        && page_services::place(&page, services).await?
    {
        changed.push("services".to_owned());
    }

    Ok(Saved::changed(page, changed))
}

pub async fn delete(page: StatusPage) -> laravel::Result<()> {
    cache::forget(&page.cache_key()).await?;
    page.delete().await?;

    Ok(())
}

async fn ensure_mail_arrives() -> laravel::Result<()> {
    if !mail_settings::is_configured().await? {
        invalid!(subscriptions_enabled => "Set up mail in the settings first, or nobody can confirm their address.");
    }

    Ok(())
}

async fn ensure_slug_is_free(slug: &str, own_id: Option<Uuid>) -> laravel::Result<()> {
    let holder = StatusPage::first_where(StatusPage::slug.eq(slug)).await?;

    if holder.is_some_and(|page| Some(page.id) != own_id) {
        invalid!(slug => "This address is already used by another status page.");
    }

    Ok(())
}

async fn ensure_domain_is_free(domain: Option<&str>, own_id: Option<Uuid>) -> laravel::Result<()> {
    let Some(domain) = domain else {
        return Ok(());
    };

    if domain == host_of(&laravel::config().app.url) {
        invalid!(custom_domain => "This is the address of uppybase itself.");
    }

    let holder = StatusPage::first_where(StatusPage::custom_domain.eq(domain)).await?;

    if holder.is_some_and(|page| Some(page.id) != own_id) {
        invalid!(custom_domain => "This domain is already used by another status page.");
    }

    Ok(())
}

/// Puts exactly these monitors on the page, in this order. Says whether that changed anything.
async fn place(page: &StatusPage, monitor_ids: Vec<Uuid>) -> laravel::Result<bool> {
    // Ids of monitors deleted while the form was open are dropped instead of failing the save...
    let existing: Vec<Uuid> = Monitor::find_many(monitor_ids.clone())
        .await?
        .iter()
        .map(|monitor| monitor.id)
        .collect();

    let mut wanted: Vec<Uuid> = Vec::new();
    for id in monitor_ids {
        if existing.contains(&id) && !wanted.contains(&id) {
            wanted.push(id);
        }
    }

    let placed = page.placed_monitors().await?;

    if placed.iter().map(|monitor| monitor.id).eq(wanted.iter().copied()) {
        return Ok(false);
    }

    let mut placements = Vec::new();
    for (position, id) in wanted.into_iter().enumerate() {
        let position = i32::try_from(position)?;

        placements.push((id, joined!(PagePlacement { position })));
    }
    page.monitors().sync(placements).await?;

    Ok(true)
}
