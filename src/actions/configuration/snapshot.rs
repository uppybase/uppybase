//! Everything stored that a document can be about, read in a fixed number of queries however long the document is.

use std::collections::{HashMap, HashSet};

use laravel::db::{self, col};
use laravel::str::Uuid;

use super::document::{Document, Kind, Prune};
use crate::actions::monitor_changes::{Known, Stored};
use crate::models::{
    MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, NotificationChannel, Service, StatusPage, Tag,
};

pub struct Snapshot {
    /// The monitors the document names and those of its scope.
    pub monitors: Vec<Stored>,
    pub known: Known,
    /// Channels by their key.
    pub channels: HashMap<String, Uuid>,
    /// What this configuration keeps of the kinds the document leaves out.
    pub unnamed: Vec<Record>,
    /// What uses a monitor of this configuration, by the monitor. Only read when monitors may be deleted.
    pub users: HashMap<Uuid, Vec<Record>>,
}

#[derive(Clone, Debug)]
pub struct Record {
    pub kind: Kind,
    pub id: Uuid,
    pub key: Option<String>,
    pub name: String,
}

impl Snapshot {
    pub async fn load(document: &Document) -> laravel::Result<Self> {
        let monitors = Box::pin(monitors(document)).await?;
        let known = Box::pin(labels()).await?;
        let channels = known
            .channels
            .values()
            .filter_map(|channel| Some((channel.key.clone()?, channel.id)))
            .collect();
        let users = match document.manages(Kind::Monitor) && document.options.prune == Prune::Delete {
            true => Box::pin(users(document, &monitors)).await?,
            false => HashMap::new(),
        };

        Ok(Self {
            monitors,
            known,
            channels,
            unnamed: Box::pin(unnamed(document)).await?,
            users,
        })
    }
}

pub async fn labels() -> laravel::Result<Known> {
    Ok(Known::new(
        Tag::query().order_by(Tag::id.asc()).get().await?,
        MonitorGroup::query().order_by(MonitorGroup::id.asc()).get().await?,
        MonitorEnvironment::query()
            .order_by(MonitorEnvironment::id.asc())
            .get()
            .await?,
        NotificationChannel::all().await?,
    ))
}

async fn monitors(document: &Document) -> laravel::Result<Vec<Stored>> {
    let keys: Vec<&str> = document.monitors.iter().map(|item| item.key.as_str()).collect();
    let adopted: Vec<Uuid> = document.monitors.iter().filter_map(|item| item.adopt_id).collect();
    // One that waits to be deleted is as good as gone...
    let monitors = Monitor::query()
        .filter(Monitor::key.is_in(keys) | Monitor::id.is_in(adopted) | document.managed_by.keeps(Monitor::managed_by))
        .filter(Monitor::deleting.eq(false))
        .order_by(Monitor::id.asc())
        .get()
        .await?;
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let mut tags = related("monitor_tag", "tag_id", &ids).await?;
    let mut channels = related("monitor_notification_channel", "notification_channel_id", &ids).await?;

    Ok(monitors
        .into_iter()
        .map(|monitor| Stored {
            tag_ids: tags.remove(&monitor.id).unwrap_or_default(),
            channel_ids: channels.remove(&monitor.id).unwrap_or_default(),
            monitor,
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

/// Work that is over is history, which nobody has to clear up.
async fn unnamed(document: &Document) -> laravel::Result<Vec<Record>> {
    let by = &document.managed_by;
    let mut records = Vec::new();

    macro_rules! add {
        ($kind:ident, $model:ident, $name:ident, $is_kept:expr) => {
            if !document.manages(Kind::$kind) {
                let kept = $model::query().filter(by.keeps($model::managed_by)).get().await?;

                records.extend(kept.into_iter().filter($is_kept).map(|record| Record {
                    kind: Kind::$kind,
                    id: record.id,
                    key: record.key,
                    name: record.$name,
                }));
            }
        };
    }
    add!(NotificationChannel, NotificationChannel, name, |_| true);
    add!(Monitor, Monitor, name, |_| true);
    add!(Service, Service, name, |_| true);
    add!(StatusPage, StatusPage, name, |_| true);
    add!(MaintenanceWindow, MaintenanceWindow, title, |window| !window.is_past());

    Ok(records)
}

/// The services, status pages and maintenance to come that name a monitor of this configuration.
async fn users(document: &Document, monitors: &[Stored]) -> laravel::Result<HashMap<Uuid, Vec<Record>>> {
    let ids: Vec<Uuid> = monitors
        .iter()
        .filter(|stored| stored.monitor.managed_by.as_ref() == Some(&document.managed_by))
        .map(|stored| stored.monitor.id)
        .collect();
    let services: Vec<(Uuid, Uuid, Option<String>, String)> = db::table("service_role_members as member")
        .join(
            "service_roles as role",
            col("role.id").eq(col("member.service_role_id")),
        )
        .join("services as service", col("service.id").eq(col("role.service_id")))
        .select(["member.monitor_id", "service.id", "service.key", "service.name"])
        .filter(col("member.monitor_id").is_in(&ids))
        .get()
        .await?;
    let pages: Vec<(Uuid, Uuid, Option<String>, String)> = db::table("monitor_status_page as placement")
        .join(
            "status_pages as page",
            col("page.id").eq(col("placement.status_page_id")),
        )
        .select(["placement.monitor_id", "page.id", "page.key", "page.name"])
        .filter(col("placement.monitor_id").is_in(&ids))
        .get()
        .await?;
    let covered: Vec<(Uuid, Uuid)> = db::table("maintenance_window_monitor")
        .select(["monitor_id", "maintenance_window_id"])
        .filter(col("monitor_id").is_in(&ids))
        .get()
        .await?;
    let windows: HashMap<Uuid, MaintenanceWindow> = MaintenanceWindow::query()
        .filter(MaintenanceWindow::ends_at.gt(laravel::now()) | MaintenanceWindow::recurrence.is_not_null())
        .get()
        .await?
        .into_iter()
        .filter(|window| !window.is_past())
        .map(|window| (window.id, window))
        .collect();

    let services = services.into_iter().map(|row| (Kind::Service, row));
    let pages = pages.into_iter().map(|row| (Kind::StatusPage, row));
    let windows = covered.into_iter().filter_map(|(monitor_id, id)| {
        let window = windows.get(&id)?;

        Some((
            Kind::MaintenanceWindow,
            (monitor_id, id, window.key.clone(), window.title.clone()),
        ))
    });
    let mut users: HashMap<Uuid, Vec<Record>> = HashMap::new();

    for (kind, (monitor_id, id, key, name)) in services.chain(pages).chain(windows) {
        users
            .entry(monitor_id)
            .or_default()
            .push(Record { kind, id, key, name });
    }

    Ok(users)
}
