//! What a group has besides its monitors, and which of it other groups have a part in too.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::db::{self, col};
use laravel::str::Uuid;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::actions::coverage::Coverage;
use crate::actions::{maintenance, services};
use crate::automations::graph::{Config, Graph, Targets};
use crate::models::{
    Flow, FlowTrigger, FlowVersion, MaintenanceWindow, ManagedBy, Monitor, MonitorGroup, NotificationChannel, Service,
    StatusPage,
};

/// Things of one kind that have to do with a group: those that are about nothing else, and those that are.
pub struct Split<T> {
    pub own: Vec<T>,
    pub shared: Vec<T>,
}

pub struct Holdings {
    /// By name.
    pub monitors: Vec<Monitor>,
    pub services: Split<Service>,
    pub pages: Split<StatusPage>,
    /// Maintenance in progress or still to come.
    pub windows: Split<MaintenanceWindow>,
    /// The channels someone chose for a monitor of the group.
    pub channels: Split<NotificationChannel>,
    /// Automations that listen to this group, or to a monitor or service of it, by name.
    pub automations: Vec<Flow>,
}

/// How many things a tool keeps.
#[derive(Serialize)]
pub struct Kept {
    pub managed_by: ManagedBy,
    pub count: usize,
}

impl Holdings {
    pub async fn of(group: &MonitorGroup) -> laravel::Result<Self> {
        let monitors = Monitor::query()
            .filter(Monitor::group_id.eq(group.id))
            .order_by(Monitor::name.asc())
            .order_by(Monitor::id.asc())
            .get()
            .await?;
        let services = services_of(group).await?;
        let pages = pages_with(group, &services).await?;
        let windows = windows_over(group, &monitors).await?;
        let channels = channels_of(group).await?;
        let automations = automations_about(group, &monitors, &services.own).await?;

        Ok(Self {
            monitors,
            services,
            pages,
            windows,
            channels,
            automations,
        })
    }

    /// Changes as soon as the group has other things, or shares other ones. How they are doing leaves it the same.
    pub fn fingerprint(&self) -> String {
        let mut parts: Vec<String> = ids(&self.monitors, |it| it.id).map(|id| format!("own {id}")).collect();
        parts.extend(self.services.parts(|it| it.id));
        parts.extend(self.pages.parts(|it| it.id));
        parts.extend(self.windows.parts(|it| it.id));
        parts.extend(self.channels.parts(|it| it.id));
        parts.sort_unstable();

        hex::encode(Sha256::digest(parts.join("\n")))
    }

    /// The tools that keep something of the group alone, and how much. They put it back unless it is removed there too.
    pub fn kept(&self) -> Vec<Kept> {
        let managed = self
            .monitors
            .iter()
            .map(|it| &it.managed_by)
            .chain(self.services.own.iter().map(|it| &it.managed_by))
            .chain(self.pages.own.iter().map(|it| &it.managed_by))
            .chain(self.windows.own.iter().map(|it| &it.managed_by))
            .chain(self.channels.own.iter().map(|it| &it.managed_by));
        let mut counts: BTreeMap<(&str, Option<&str>), Kept> = BTreeMap::new();

        for by in managed.flatten() {
            counts
                .entry((&by.tool, by.scope.as_deref()))
                .or_insert_with(|| Kept {
                    managed_by: by.clone(),
                    count: 0,
                })
                .count += 1;
        }

        counts.into_values().collect()
    }

    /// Whether a monitor is checked or a status page of its own can be visited.
    pub fn is_running(&self) -> bool {
        self.monitors.iter().any(|monitor| !monitor.paused) || self.pages.own.iter().any(|page| page.published)
    }

    pub fn monitor_ids(&self) -> Vec<Uuid> {
        ids(&self.monitors, |monitor| monitor.id).collect()
    }
}

fn ids<'a, T>(items: &'a [T], id: impl Fn(&T) -> Uuid + 'a) -> impl Iterator<Item = Uuid> + 'a {
    items.iter().map(id)
}

impl<T> Split<T> {
    fn by(items: Vec<T>, is_own: impl Fn(&T) -> bool) -> Self {
        let (own, shared) = items.into_iter().partition(is_own);

        Self { own, shared }
    }

    fn parts(&self, id: impl Fn(&T) -> Uuid) -> Vec<String> {
        let own = self.own.iter().map(|item| format!("own {}", id(item)));
        let shared = self.shared.iter().map(|item| format!("shared {}", id(item)));

        own.chain(shared).collect()
    }
}

/// The services in the group or with a monitor of it. One is the group's own while all its monitors are, no other group
/// claims it, and nothing of someone else depends on it.
pub async fn services_of(group: &MonitorGroup) -> laravel::Result<Split<Service>> {
    let members = db::table("service_role_members as member")
        .join(
            "service_roles as role",
            col("role.id").eq(col("member.service_role_id")),
        )
        .join("monitors as monitor", col("monitor.id").eq(col("member.monitor_id")))
        .select(["role.service_id", "monitor.group_id"])
        .get::<(Uuid, Option<Uuid>)>()
        .await?;
    let is_here = |member: &&(Uuid, Option<Uuid>)| member.1 == Some(group.id);
    let with_members: HashSet<Uuid> = members.iter().filter(is_here).map(|(id, _)| *id).collect();
    let elsewhere: HashSet<Uuid> = members
        .iter()
        .filter(|member| !is_here(member))
        .map(|(id, _)| *id)
        .collect();

    let services = Service::query()
        .filter(Service::group_id.eq(group.id) | Service::id.is_in(with_members))
        .order_by(Service::name.asc())
        .order_by(Service::id.asc())
        .get()
        .await?;
    let mut own: HashSet<Uuid> = services
        .iter()
        .filter(|service| service.group_id.is_none_or(|id| id == group.id) && !elsewhere.contains(&service.id))
        .map(|service| service.id)
        .collect();

    // Losing one can make another one shared, when that is what it depends on...
    let links = services::links().await?;
    while let Some(link) = links
        .iter()
        .find(|link| own.contains(&link.depends_on) && !own.contains(&link.service))
    {
        own.remove(&link.depends_on);
    }

    Ok(Split::by(services, |service| own.contains(&service.id)))
}

/// The status pages that show a monitor or service of the group.
pub async fn pages_with(group: &MonitorGroup, services: &Split<Service>) -> laravel::Result<Split<StatusPage>> {
    let own: HashSet<Uuid> = ids(&services.own, |service| service.id).collect();
    let shared: HashSet<Uuid> = ids(&services.shared, |service| service.id).collect();
    let mut touched: HashSet<Uuid> = HashSet::new();
    let mut mixed: HashSet<Uuid> = HashSet::new();

    let monitors = db::table("monitor_status_page as placement")
        .join("monitors as monitor", col("monitor.id").eq(col("placement.monitor_id")))
        .select(["placement.status_page_id", "monitor.group_id"])
        .get::<(Uuid, Option<Uuid>)>()
        .await?;
    for (page, group_id) in monitors {
        match group_id == Some(group.id) {
            true => touched.insert(page),
            false => mixed.insert(page),
        };
    }

    let placed = db::table("page_services")
        .select(["status_page_id", "service_id"])
        .get::<(Uuid, Uuid)>()
        .await?;
    for (page, service) in placed {
        if own.contains(&service) || shared.contains(&service) {
            touched.insert(page);
        }
        if !own.contains(&service) {
            mixed.insert(page);
        }
    }

    let pages = StatusPage::query()
        .filter(StatusPage::id.is_in(touched))
        .order_by(StatusPage::name.asc())
        .order_by(StatusPage::id.asc())
        .get()
        .await?;

    Ok(Split::by(pages, |page| !mixed.contains(&page.id)))
}

/// One is the group's own while it covers nothing else, also not once a label it follows is given to more monitors.
async fn windows_over(group: &MonitorGroup, monitors: &[Monitor]) -> laravel::Result<Split<MaintenanceWindow>> {
    let here: HashSet<Uuid> = ids(monitors, |monitor| monitor.id).collect();
    let mut windows = Split {
        own: Vec::new(),
        shared: Vec::new(),
    };

    for ahead in maintenance::ahead(None).await? {
        let groups = ahead
            .window
            .selector
            .as_ref()
            .and_then(|selector| selector.groups.as_ref());
        let follows = groups.is_some_and(|groups| groups.iter().any(|label| label.id == group.id));
        let is_bound = ahead.window.selector.is_none()
            || groups.is_some_and(|groups| follows && groups.iter().all(|label| label.id == group.id));
        let (touches, stays) = match &ahead.coverage {
            Coverage::All => (!here.is_empty(), false),
            Coverage::Only(ids) => (follows || !ids.is_disjoint(&here), ids.is_subset(&here)),
        };

        if touches && stays && is_bound {
            windows.own.push(ahead.window);
        } else if touches {
            windows.shared.push(ahead.window);
        }
    }

    Ok(windows)
}

/// The channels chosen for monitors of the group. One is the group's own while nothing else can alert it.
pub async fn channels_of(group: &MonitorGroup) -> laravel::Result<Split<NotificationChannel>> {
    let chosen = db::table("monitor_notification_channel as choice")
        .join("monitors as monitor", col("monitor.id").eq(col("choice.monitor_id")))
        .select(["choice.notification_channel_id", "monitor.group_id"])
        .get::<(Uuid, Option<Uuid>)>()
        .await?;
    let (here, elsewhere): (HashSet<_>, HashSet<_>) = chosen
        .into_iter()
        .partition(|(_, group_id)| *group_id == Some(group.id));
    let here: HashSet<Uuid> = here.into_iter().map(|(id, _)| id).collect();
    let mut elsewhere: HashSet<Uuid> = elsewhere.into_iter().map(|(id, _)| id).collect();
    elsewhere.extend(channels_of_automations().await?);

    let all = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;
    elsewhere.extend(
        all.iter()
            .filter(|channel| !here.contains(&channel.id))
            .filter_map(|channel| channel.backup_channel_id),
    );
    let reaches_everyone = Monitor::query()
        .filter(Monitor::alert_all_channels.eq(true) & (Monitor::group_id.ne(group.id) | Monitor::group_id.is_null()))
        .exists()
        .await?;
    // A backup of one that stays has to stay as well...
    while let Some(backup) = all
        .iter()
        .filter(|channel| elsewhere.contains(&channel.id))
        .filter_map(|channel| channel.backup_channel_id)
        .find(|backup| !elsewhere.contains(backup))
    {
        elsewhere.insert(backup);
    }
    let channels = all.into_iter().filter(|channel| here.contains(&channel.id)).collect();

    Ok(Split::by(channels, |channel| {
        !reaches_everyone && !elsewhere.contains(&channel.id)
    }))
}

/// The channels an automation alerts by its own choice.
async fn channels_of_automations() -> laravel::Result<Vec<Uuid>> {
    let chosen = channels_by_automation().await?;

    Ok(chosen.into_iter().map(|(_, channel_id)| channel_id).collect())
}

/// The same, with the automation that does.
pub async fn channels_by_automation() -> laravel::Result<Vec<(Flow, Uuid)>> {
    let flows = Flow::query().filter(Flow::archived_at.is_null()).get().await?;
    let flow_ids: Vec<Uuid> = flows.iter().map(|flow| flow.id).collect();
    let published: Vec<Uuid> = flows.iter().filter_map(|flow| flow.published_version_id).collect();
    // What it does now, and what someone is about to publish.
    let versions = FlowVersion::query()
        .filter(FlowVersion::flow_id.is_in(flow_ids))
        .filter(FlowVersion::id.is_in(published) | FlowVersion::published_at.is_null())
        .get()
        .await?;

    let flows: HashMap<Uuid, Flow> = flows.into_iter().map(|flow| (flow.id, flow)).collect();

    Ok(versions
        .iter()
        .filter_map(|version| Some((flows.get(&version.flow_id)?, named_channels(&version.graph))))
        .flat_map(|(flow, channels)| channels.into_iter().map(|id| (flow.clone(), id)))
        .collect())
}

fn named_channels(graph: &Graph) -> Vec<Uuid> {
    graph
        .nodes
        .iter()
        .filter_map(|node| match node.kind()?.parse(node).ok()? {
            Config::Notify(notify) => Some(notify.targets),
            Config::Remind(remind) => Some(remind.targets),
            _ => None,
        })
        .filter_map(|targets| match targets {
            Targets::Channels { channel_ids } => Some(channel_ids),
            _ => None,
        })
        .flatten()
        .collect()
}

async fn automations_about(
    group: &MonitorGroup,
    monitors: &[Monitor],
    services: &[Service],
) -> laravel::Result<Vec<Flow>> {
    let mut about = vec![group.id];
    about.extend(ids(monitors, |monitor| monitor.id));
    about.extend(ids(services, |service| service.id));
    let flow_ids = FlowTrigger::query()
        .filter(FlowTrigger::scope_id.is_in(about))
        .pluck(FlowTrigger::flow_id)
        .await?;

    Flow::query()
        .filter(Flow::id.is_in(flow_ids) & Flow::archived_at.is_null())
        .order_by(Flow::name.asc())
        .order_by(Flow::id.asc())
        .get()
        .await
}

/// How many monitors of the group each service or status page has.
pub async fn shares(group: &MonitorGroup) -> laravel::Result<HashMap<Uuid, i64>> {
    let mut shares: HashMap<Uuid, i64> = db::table("monitor_status_page as placement")
        .join("monitors as monitor", col("monitor.id").eq(col("placement.monitor_id")))
        .filter(col("monitor.group_id").eq(group.id))
        .group_by(["placement.status_page_id"])
        .select(("placement.status_page_id", col("monitor.id").count()))
        .get::<(Uuid, i64)>()
        .await?
        .into_iter()
        .collect();
    shares.extend(
        db::table("service_role_members as member")
            .join(
                "service_roles as role",
                col("role.id").eq(col("member.service_role_id")),
            )
            .join("monitors as monitor", col("monitor.id").eq(col("member.monitor_id")))
            .filter(col("monitor.group_id").eq(group.id))
            .group_by(["role.service_id"])
            .select(("role.service_id", col("monitor.id").count_distinct()))
            .get::<(Uuid, i64)>()
            .await?,
    );

    Ok(shares)
}
