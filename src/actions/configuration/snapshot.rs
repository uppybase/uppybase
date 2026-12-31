//! Everything stored that a document can be about, read in a fixed number of queries however long the document is.

use std::collections::{HashMap, HashSet};

use laravel::db::{self, col};
use laravel::str::Uuid;

use super::document::{Document, Kind, Prune};
use super::export::Whose;
use super::item::Head;
use super::windows::WindowItem;
use crate::actions::monitor_changes::{Known, Stored};
use crate::actions::{group_holdings, mail_settings, maintenance, services, status_pages};
use crate::models::{
    MaintenanceWindow, ManagedBy, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, RoleKind, Tag,
};

pub struct Snapshot {
    records: HashMap<Kind, Vec<Record>>,
    pub known: Known,
    pub channels: HashMap<Uuid, NotificationChannel>,
    /// The monitors the document names and those of its scope.
    pub monitors: HashMap<Uuid, Stored>,
    /// All services, when the document has something to say about them or what shows them.
    pub services: HashMap<Uuid, services::Stored>,
    /// The kind and name of every role of those.
    pub roles: HashMap<Uuid, (RoleKind, String)>,
    /// All status pages, when the document has any.
    pub pages: HashMap<Uuid, status_pages::Stored>,
    /// Whether mail can be sent. Only looked up for status pages.
    pub has_mail: bool,
    /// How many people get mail from each page that may be deleted.
    pub subscribers: HashMap<Uuid, i64>,
    /// The windows there is a record of, when the document has any.
    pub windows: HashMap<Uuid, maintenance::Stored>,
    /// Which monitors have which label, by the id of the label. Only read for work that goes on right now.
    pub labelled: Vec<(Uuid, Uuid)>,
    /// Only read when something may be cleared up.
    pub uses: Uses,
}

/// What there is to know about any record, whatever kind it is.
#[derive(Clone, Debug)]
pub struct Record {
    pub kind: Kind,
    pub id: Uuid,
    pub key: Option<String>,
    pub name: String,
    pub managed_by: Option<ManagedBy>,
    /// Paused, disabled or not published.
    pub is_off: bool,
    /// Whether a configuration that no longer names it switched it off.
    pub was_pruned: bool,
    pub phase: Phase,
}

/// Where a maintenance window is. Everything else is always `Ahead`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Ahead,
    InProgress,
    /// History, which nobody has to clear up.
    Over,
}

/// Who would miss what.
#[derive(Default)]
pub struct Uses {
    /// What uses something, and what it uses.
    pub pairs: Vec<(Uuid, Uuid)>,
    /// The monitors that alert every channel.
    pub alerting_all: Vec<Uuid>,
    /// The names of automations, which are no records of a configuration.
    pub automations: HashMap<Uuid, String>,
}

impl Snapshot {
    /// What there is to tell of these records.
    pub async fn of(whose: &Whose, kinds: &[Kind]) -> laravel::Result<Self> {
        let channels = NotificationChannel::all().await?;
        let windows = Box::pin(windows(&[])).await?;
        let records = Box::pin(records(&channels, &windows)).await?;
        let asks = |kind| kinds.contains(&kind);
        let own_monitors = records[&Kind::Monitor].iter();
        let own_monitors = own_monitors.filter(|record| asks(Kind::Monitor) && whose.has(record));
        let ids: Vec<Uuid> = own_monitors.map(|record| record.id).collect();

        Ok(Self {
            known: Box::pin(labels()).await?,
            monitors: Box::pin(related_to(Monitor::find_many(ids).await?)).await?,
            channels: channels.into_iter().map(|channel| (channel.id, channel)).collect(),
            services: match asks(Kind::Service) || asks(Kind::StatusPage) {
                true => Box::pin(services::Stored::all()).await?,
                false => HashMap::new(),
            },
            pages: match asks(Kind::StatusPage) {
                true => Box::pin(status_pages::Stored::all()).await?,
                false => HashMap::new(),
            },
            windows: match asks(Kind::MaintenanceWindow) {
                true => with_monitors(windows).await?,
                false => HashMap::new(),
            },
            records,
            roles: HashMap::new(),
            has_mail: false,
            subscribers: HashMap::new(),
            labelled: Vec::new(),
            uses: Uses::default(),
        })
    }

    pub async fn load(document: &Document) -> laravel::Result<Self> {
        let monitors = Box::pin(monitors(document)).await?;
        let channels = NotificationChannel::all().await?;
        let windows = Box::pin(windows(&document.heads(Kind::MaintenanceWindow))).await?;
        let records = Box::pin(records(&channels, &windows)).await?;
        let services = match document.kinds.iter().any(|kind| *kind >= Kind::Service) {
            true => Box::pin(services::Stored::all()).await?,
            false => HashMap::new(),
        };
        let roles = services.values().flat_map(|stored| &stored.roles);
        let roles = roles.map(|role| (role.id, (role.kind, role.name.clone()))).collect();
        let (pages, has_mail) = match document.manages(Kind::StatusPage) {
            true => (
                Box::pin(status_pages::Stored::all()).await?,
                mail_settings::is_configured().await?,
            ),
            false => Default::default(),
        };
        let labelled = match document.windows.iter().any(WindowItem::asks_who_matches) {
            true => labelled().await?,
            false => Vec::new(),
        };
        let subscribers = match document.manages(Kind::StatusPage) && document.options.prune == Prune::Delete {
            true => subscribers().await?,
            false => HashMap::new(),
        };
        let uses = match document.options.prune {
            Prune::None => Uses::default(),
            _ => Box::pin(Uses::load(&windows)).await?,
        };
        let windows = match document.manages(Kind::MaintenanceWindow) {
            true => with_monitors(windows).await?,
            false => HashMap::new(),
        };

        Ok(Self {
            records,
            known: Box::pin(labels()).await?,
            channels: channels.into_iter().map(|channel| (channel.id, channel)).collect(),
            monitors,
            services,
            roles,
            pages,
            has_mail,
            subscribers,
            windows,
            labelled,
            uses,
        })
    }

    pub fn records(&self, kind: Kind) -> &[Record] {
        self.records.get(&kind).map_or(&[], Vec::as_slice)
    }
}

async fn subscribers() -> laravel::Result<HashMap<Uuid, i64>> {
    let counts: Vec<(Uuid, i64)> = db::query!(
        "SELECT status_page_id, count(*) FROM page_subscribers WHERE confirmed_at IS NOT NULL GROUP BY status_page_id"
    )
    .select_as()
    .await?;

    Ok(counts.into_iter().collect())
}

async fn records(
    channels: &[NotificationChannel],
    windows: &[MaintenanceWindow],
) -> laravel::Result<HashMap<Kind, Vec<Record>>> {
    Ok(HashMap::from([
        (Kind::NotificationChannel, channels.iter().map(channel_record).collect()),
        (Kind::Monitor, Box::pin(monitor_records()).await?),
        (Kind::Service, Box::pin(service_records()).await?),
        (Kind::StatusPage, Box::pin(page_records()).await?),
        (Kind::MaintenanceWindow, windows.iter().map(window_record).collect()),
    ]))
}

async fn labels() -> laravel::Result<Known> {
    Ok(Known::new(
        Tag::query().order_by(Tag::id.asc()).get().await?,
        MonitorGroup::query().order_by(MonitorGroup::id.asc()).get().await?,
        MonitorEnvironment::query()
            .order_by(MonitorEnvironment::id.asc())
            .get()
            .await?,
        HashMap::new(),
    ))
}

async fn monitors(document: &Document) -> laravel::Result<HashMap<Uuid, Stored>> {
    let heads = document.heads(Kind::Monitor);
    let keys: Vec<&str> = heads.iter().map(|head| head.key.as_str()).collect();
    let adopted: Vec<Uuid> = heads.iter().filter_map(|head| head.adopt_id).collect();
    // One that waits to be deleted is as good as gone...
    let monitors = Monitor::query()
        .filter(Monitor::key.is_in(keys) | Monitor::id.is_in(adopted))
        .filter(Monitor::deleting.eq(false))
        .get()
        .await?;

    related_to(monitors).await
}

/// These monitors with their tags and channels.
async fn related_to(monitors: Vec<Monitor>) -> laravel::Result<HashMap<Uuid, Stored>> {
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let mut tags = related("monitor_tag", "tag_id", &ids).await?;
    let mut channels = related("monitor_notification_channel", "notification_channel_id", &ids).await?;

    Ok(monitors
        .into_iter()
        .map(|monitor| {
            let stored = Stored {
                tag_ids: tags.remove(&monitor.id).unwrap_or_default(),
                channel_ids: channels.remove(&monitor.id).unwrap_or_default(),
                monitor,
            };

            (stored.monitor.id, stored)
        })
        .collect())
}

async fn related(
    table: &'static str,
    other: &'static str,
    ids: &[Uuid],
) -> laravel::Result<HashMap<Uuid, HashSet<Uuid>>> {
    let rows: Vec<(Uuid, Uuid)> = db::table(table)
        .select(["monitor_id", other])
        .filter(col("monitor_id").is_in(ids))
        .get()
        .await?;
    let mut related: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();

    for (monitor_id, id) in rows {
        related.entry(monitor_id).or_default().insert(id);
    }

    Ok(related)
}

/// The windows ahead, and those of the past that a document still names.
async fn windows(heads: &[&Head]) -> laravel::Result<Vec<MaintenanceWindow>> {
    let keys: Vec<&str> = heads.iter().map(|head| head.key.as_str()).collect();
    let adopted: Vec<Uuid> = heads.iter().filter_map(|head| head.adopt_id).collect();

    MaintenanceWindow::query()
        .filter(
            MaintenanceWindow::ends_at.gt(laravel::now())
                | MaintenanceWindow::recurrence.is_not_null()
                | MaintenanceWindow::key.is_in(keys)
                | MaintenanceWindow::id.is_in(adopted),
        )
        .get()
        .await
}

async fn with_monitors(windows: Vec<MaintenanceWindow>) -> laravel::Result<HashMap<Uuid, maintenance::Stored>> {
    let rows = covered_by(windows.iter()).await?;
    let mut stored: HashMap<Uuid, maintenance::Stored> = windows
        .into_iter()
        .map(|window| {
            let monitor_ids = Vec::new();

            (window.id, maintenance::Stored { window, monitor_ids })
        })
        .collect();

    for (window_id, monitor_id) in rows {
        if let Some(stored) = stored.get_mut(&window_id) {
            stored.monitor_ids.push(monitor_id);
        }
    }
    for stored in stored.values_mut() {
        stored.monitor_ids.sort_unstable();
    }

    Ok(stored)
}

/// The monitors that were chosen one by one, by window.
async fn covered_by(windows: impl Iterator<Item = &MaintenanceWindow>) -> laravel::Result<Vec<(Uuid, Uuid)>> {
    db::table("maintenance_window_monitor")
        .select(["maintenance_window_id", "monitor_id"])
        .filter(col("maintenance_window_id").is_in(windows.map(|window| window.id)))
        .get()
        .await
}

async fn labelled() -> laravel::Result<Vec<(Uuid, Uuid)>> {
    db::query!(
        "SELECT tag_id, monitor_id FROM monitor_tag JOIN monitors ON monitors.id = monitor_id WHERE NOT deleting
        UNION ALL SELECT group_id, id FROM monitors WHERE group_id IS NOT NULL AND NOT deleting
        UNION ALL SELECT environment_id, id FROM monitors WHERE environment_id IS NOT NULL AND NOT deleting"
    )
    .select_as()
    .await
}

fn channel_record(channel: &NotificationChannel) -> Record {
    Record {
        kind: Kind::NotificationChannel,
        id: channel.id,
        key: channel.key.clone(),
        name: channel.name.clone(),
        managed_by: channel.managed_by.clone(),
        is_off: !channel.enabled,
        was_pruned: channel.pruned_at.is_some(),
        phase: Phase::Ahead,
    }
}

type Row = (Uuid, Option<String>, String, Option<ManagedBy>, bool, bool);

fn record(kind: Kind, (id, key, name, managed_by, is_off, was_pruned): Row) -> Record {
    Record {
        kind,
        id,
        key,
        name,
        managed_by,
        is_off,
        was_pruned,
        phase: Phase::Ahead,
    }
}

async fn monitor_records() -> laravel::Result<Vec<Record>> {
    let rows: Vec<Row> =
        db::query!("SELECT id, key, name, managed_by, paused, pruned_at IS NOT NULL FROM monitors WHERE NOT deleting")
            .select_as()
            .await?;

    Ok(rows.into_iter().map(|row| record(Kind::Monitor, row)).collect())
}

async fn service_records() -> laravel::Result<Vec<Record>> {
    let rows: Vec<Row> = db::query!("SELECT id, key, name, managed_by, false, false FROM services")
        .select_as()
        .await?;

    Ok(rows.into_iter().map(|row| record(Kind::Service, row)).collect())
}

async fn page_records() -> laravel::Result<Vec<Record>> {
    let rows: Vec<Row> =
        db::query!("SELECT id, key, name, managed_by, NOT published, pruned_at IS NOT NULL FROM status_pages")
            .select_as()
            .await?;

    Ok(rows.into_iter().map(|row| record(Kind::StatusPage, row)).collect())
}

fn window_record(window: &MaintenanceWindow) -> Record {
    Record {
        kind: Kind::MaintenanceWindow,
        id: window.id,
        key: window.key.clone(),
        name: window.title.clone(),
        managed_by: window.managed_by.clone(),
        is_off: false,
        was_pruned: false,
        phase: match () {
            () if window.is_past() => Phase::Over,
            () if window.is_active() => Phase::InProgress,
            () => Phase::Ahead,
        },
    }
}

impl Uses {
    async fn load(windows: &[MaintenanceWindow]) -> laravel::Result<Self> {
        let mut pairs: Vec<(Uuid, Uuid)> = db::query!(
            "SELECT monitor_id, notification_channel_id
                FROM monitor_notification_channel JOIN monitors ON monitors.id = monitor_id WHERE NOT deleting
            UNION ALL SELECT id, backup_channel_id FROM notification_channels WHERE backup_channel_id IS NOT NULL
            UNION ALL SELECT role.service_id, member.monitor_id
                FROM service_role_members member JOIN service_roles role ON role.id = member.service_role_id
            UNION ALL SELECT service_id, depends_on_service_id FROM service_dependencies
            UNION ALL SELECT status_page_id, monitor_id FROM monitor_status_page
            UNION ALL SELECT status_page_id, service_id FROM page_services"
        )
        .select_as()
        .await?;
        let ahead: Vec<&MaintenanceWindow> = windows.iter().filter(|window| !window.is_past()).collect();
        pairs.extend(covered_by(ahead.iter().copied()).await?);

        for window in ahead {
            let selector = window.selector.iter();
            let services = selector.flat_map(|selector| selector.services.iter().flatten());

            pairs.extend(services.map(|service| (window.id, service.id)));
        }

        let mut automations = HashMap::new();
        for (automation, channel_id) in group_holdings::channels_by_automation().await? {
            pairs.push((automation.id, channel_id));
            automations.insert(automation.id, automation.name);
        }

        Ok(Self {
            pairs,
            alerting_all: Monitor::query()
                .filter(Monitor::alert_all_channels.eq(true) & Monitor::deleting.eq(false))
                .pluck(Monitor::id)
                .await?,
            automations,
        })
    }
}
