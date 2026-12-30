use std::collections::BTreeSet;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::Sometimes;
use serde::Serialize;
use serde_json::{Value, json};

use crate::actions::identity::{Identity, Key};
use crate::actions::logs::{self, Event, Subject};
use crate::actions::maintenance::{self, Maintenance};
use crate::actions::page_mails;
use crate::actions::services::{
    self, DependencySettings, MemberSettings, Neighbour, Overview, RoleSettings, RoleState, ServiceRef, ServiceSettings,
};
use crate::http::toast;
use crate::models::{
    AffectedService, DisplayStatus, Impact, Incident, LogEntry, ManagedBy, Monitor, MonitorGroup, ProbeKind,
    ReportedStatus, Requirement, RoleKind, Service, ServiceRole, ServiceStatus, User,
};

const ACTIVITY_LIMIT: u64 = 8;

/// A service as a person or API client describes it: a name and the roles its monitors play.
#[laravel::input]
#[validate(authenticated)]
pub struct ServiceForm {
    #[validate(required, max_length(64))]
    name: String,
    #[validate(max_length(64))]
    group: Option<String>,
    #[serde(default)]
    #[validate(max_items(50))]
    roles: Vec<RoleForm>,
    /// The other services this one needs.
    #[serde(default)]
    #[validate(max_items(50))]
    depends_on: Vec<DependencyForm>,
    /// Omitted keeps the service as it is.
    muted: Option<bool>,
    /// What scripts and tools find it by. Omitted keeps it, `null` clears it.
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

#[laravel::input]
pub struct DependencyForm {
    id: Uuid,
    impact: Option<Impact>,
}

#[laravel::input]
pub struct RoleForm {
    id: Option<Uuid>,
    kind: RoleKind,
    #[validate(max_length(64))]
    name: Option<String>,
    impact: Option<Impact>,
    requirement: Option<Requirement>,
    #[validate(between(1, 1000), label = "minimum")]
    min_up: Option<i32>,
    #[serde(default)]
    external: bool,
    #[serde(default)]
    #[validate(max_items(200))]
    monitors: Vec<MemberForm>,
}

#[laravel::input]
pub struct MemberForm {
    id: Uuid,
    #[serde(default)]
    primary: bool,
}

#[laravel::query]
pub struct CreateQuery {
    /// The monitors picked in the overview, as ids separated by commas.
    monitors: Option<String>,
}

#[derive(Serialize)]
pub struct ServiceSummary {
    pub id: Uuid,
    pub name: String,
    pub group: Option<String>,
    pub status: ServiceStatus,
    /// What its own roles say, before the services it depends on are counted in.
    pub own_status: ServiceStatus,
    /// The service at the start of the chain that makes this one read worse than its own roles do.
    pub cause: Option<ServiceRef>,
    pub depends_on: Vec<Neighbour>,
    pub used_by: Vec<Neighbour>,
    /// The share of the last 30 days that the service was not down, from 0 to 1.
    pub uptime: Option<f64>,
    /// Since when its uptime is measured.
    pub measured_since: Timestamp,
    /// Whether every monitor in the service is paused.
    pub paused: bool,
    /// What someone reported about it, for as long as that incident is open.
    pub reported_status: Option<ReportedStatus>,
    /// Since when nothing is sent about the service itself, or `None` when it is not muted.
    pub muted_at: Option<Timestamp>,
    /// The environments its monitors run in; more than one usually means a monitor ended up in the wrong service.
    pub environments: Vec<String>,
    pub managed_by: Option<ManagedBy>,
    pub roles: Vec<RoleSummary>,
}

#[derive(Serialize)]
pub struct RoleSummary {
    pub id: Uuid,
    pub kind: RoleKind,
    pub name: String,
    pub impact: Impact,
    pub requirement: Requirement,
    pub min_up: Option<i32>,
    pub external: bool,
    #[serde(flatten)]
    pub state: RoleState,
    pub monitors: Vec<MemberSummary>,
}

#[derive(Serialize)]
pub struct MemberSummary {
    pub id: Uuid,
    pub name: String,
    pub kind: ProbeKind,
    pub target: Option<String>,
    pub status: DisplayStatus,
    /// Since when the monitor has been up, down or pending.
    pub status_changed_at: Option<Timestamp>,
    pub primary: bool,
}

impl ServiceSummary {
    /// Expects the service's group, roles and their monitors to be loaded.
    pub fn new(service: &Service, maintenance: &Maintenance, overview: &Overview) -> Self {
        let (states, _) = services::states(service, maintenance);
        let reading = overview.reading(service.id);
        let monitors = || {
            service
                .roles
                .iter()
                .flat_map(|role| role.members.iter().map(|member| &*member.monitor))
        };
        let environments: BTreeSet<String> = monitors()
            .filter_map(|monitor| monitor.environment.as_ref().map(|environment| environment.name.clone()))
            .collect();

        Self {
            id: service.id,
            name: service.name.clone(),
            group: service.group.as_ref().map(|group| group.name.clone()),
            status: reading.status,
            own_status: reading.own,
            cause: overview.cause(service.id),
            depends_on: overview.depends_on(service.id),
            used_by: overview.used_by(service.id),
            uptime: overview.uptime(service.id),
            measured_since: service.measured_since,
            paused: monitors().next().is_some() && monitors().all(|monitor| monitor.paused),
            reported_status: service.reported_status,
            muted_at: service.muted_at,
            environments: environments.into_iter().collect(),
            managed_by: service.managed_by.clone(),
            roles: states
                .into_iter()
                .map(|(role, state)| RoleSummary::new(role, state, maintenance))
                .collect(),
        }
    }
}

impl ServiceSummary {
    /// One service, read next to every other so its dependencies count.
    pub async fn load(service: &Service, maintenance: &Maintenance) -> laravel::Result<Self> {
        let overview = services::overview(maintenance).await?;
        let service = overview.service(service.id).ok_or_else(|| laravel::abort(404))?;

        Ok(Self::new(service, maintenance, &overview))
    }
}

impl RoleSummary {
    fn new(role: &ServiceRole, state: RoleState, maintenance: &Maintenance) -> Self {
        let mut monitors: Vec<MemberSummary> = role
            .members
            .iter()
            .map(|member| MemberSummary {
                id: member.monitor_id,
                name: member.monitor.name.clone(),
                kind: member.monitor.probe.kind(),
                target: member.monitor.probe.target(),
                status: member.monitor.display_status(maintenance.covers(member.monitor_id)),
                status_changed_at: member.monitor.status_changed_at,
                primary: member.is_primary,
            })
            .collect();
        monitors.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));

        Self {
            id: role.id,
            kind: role.kind,
            name: role.name.clone(),
            impact: role.impact,
            requirement: role.requirement,
            min_up: role.min_up,
            external: role.external,
            state,
            monitors,
        }
    }
}

/// Services with a problem come first, so nobody scrolls past healthy ones to find the outage. Among equals the
/// one that is the cause comes before the ones it drags along.
pub async fn index() -> laravel::Result<Page> {
    let maintenance = maintenance::current().await?;
    let overview = services::overview(&maintenance).await?;
    let mut services: Vec<ServiceSummary> = overview
        .services
        .iter()
        .map(|service| ServiceSummary::new(service, &maintenance, &overview))
        .collect();
    services.sort_by_key(|service| (std::cmp::Reverse(service.status), service.cause.is_some()));

    Ok(inertia::render(
        "services/Index",
        props! {
            services,
            reach => page_mails::reach_of_services().await?,
        },
    ))
}

pub async fn show(Authenticated(user): Authenticated<User>, service: Service) -> laravel::Result<Page> {
    let maintenance = maintenance::current().await?;

    Ok(inertia::render(
        "services/Show",
        props! {
            service => ServiceSummary::load(&service, &maintenance).await?,
            incidents => open_incidents(&service).await?,
            activity => activity(&user, &service).await?,
            reach => page_mails::reach_of(service.id).await?,
        },
    ))
}

/// What is going on at the service, newest first: its own incident, those elsewhere that drag it along, and those of
/// its monitors that are not part of one of its own.
async fn open_incidents(service: &Service) -> laravel::Result<Vec<Value>> {
    let ids = services::monitor_ids(service).await?;
    let elsewhere: Vec<Uuid> = AffectedService::query()
        .filter(AffectedService::service_id.eq(service.id) & AffectedService::ended_at.is_null())
        .pluck(AffectedService::incident_id)
        .await?
        .into_iter()
        .flatten()
        .collect();
    let incidents = Incident::query()
        .with((Incident::monitor, Incident::service))
        .filter(
            Incident::resolved_at.is_null()
                & (Incident::monitor_id.is_in(&ids)
                    | Incident::service_id.eq(service.id)
                    | Incident::id.is_in(elsewhere)),
        )
        .order_by(Incident::started_at.desc())
        .order_by(Incident::id.desc())
        .get()
        .await?;
    let own: Vec<Uuid> = incidents
        .iter()
        .filter(|incident| incident.service_id == Some(service.id))
        .map(|incident| incident.id)
        .collect();

    Ok(incidents
        .iter()
        .filter(|incident| incident.parent_incident_id.is_none_or(|parent| !own.contains(&parent)))
        .map(|incident| {
            json!({
                "id": incident.id,
                "monitor": incident.monitor.as_ref().map(|monitor| &monitor.name),
                "service": incident.service.as_ref().map(|service| &service.name),
                "cause": incident.cause,
                "started_at": incident.started_at,
            })
        })
        .collect())
}

pub async fn create(Query(query): Query<CreateQuery>) -> laravel::Result<Page> {
    let picked: Vec<Uuid> = query
        .monitors
        .iter()
        .flat_map(|ids| ids.split(','))
        .filter_map(|id| id.trim().parse().ok())
        .collect();
    let options = monitor_options(None).await?;
    // Those in a service already cannot join another, so the form says how many of the picked ones it leaves out...
    let taken = options
        .iter()
        .filter(|option| !option["service"].is_null())
        .filter_map(|option| option["id"].as_str()?.parse::<Uuid>().ok())
        .filter(|id| picked.contains(id))
        .count();

    Ok(inertia::render(
        "services/Create",
        props! {
            service => json!({
                "name": "",
                "group": null,
                "roles": suggested_roles(&picked, &options),
                "depends_on": [],
            }),
            picked => json!({ "count": picked.len(), "taken": taken }),
            monitors => options,
            services => service_options(None).await?,
            groupOptions => group_options().await?,
            kinds => kinds(),
        },
    ))
}

pub async fn store(Valid(form): Valid<ServiceForm>) -> laravel::Result<Redirect> {
    let service = services::create(form.settings()).await?;

    logs::record(Event::ServiceCreated).on(&service).await?;
    toast::success("service_created", &service.name)?;

    Ok(redirect!(show, &service))
}

pub async fn edit(service: Service) -> laravel::Result<Page> {
    let maintenance = maintenance::current().await?;
    let summary = ServiceSummary::load(&service, &maintenance).await?;
    let depends_on: Vec<Value> = summary
        .depends_on
        .iter()
        .map(|other| json!({ "id": other.id, "impact": other.impact }))
        .collect();
    let roles: Vec<Value> = summary
        .roles
        .iter()
        .map(|role| {
            json!({
                "id": role.id,
                "kind": role.kind,
                "name": role.name,
                "impact": role.impact,
                "requirement": role.requirement,
                "min_up": role.min_up,
                "external": role.external,
                "monitors": role
                    .monitors
                    .iter()
                    .map(|monitor| json!({ "id": monitor.id, "primary": monitor.primary }))
                    .collect::<Vec<_>>(),
            })
        })
        .collect();

    Ok(inertia::render(
        "services/Edit",
        props! {
            service => json!({
                "id": service.id,
                "name": service.name,
                "group": summary.group,
                "roles": roles,
                "depends_on": depends_on,
            }),
            monitors => monitor_options(Some(service.id)).await?,
            managedBy => &service.managed_by,
            services => service_options(Some(service.id)).await?,
            groupOptions => group_options().await?,
            kinds => kinds(),
        },
    ))
}

pub async fn update(service: Service, Valid(form): Valid<ServiceForm>) -> laravel::Result<Redirect> {
    let saved = services::update(service, form.settings()).await?;

    saved.log(Event::ServiceCreated, Event::ServiceUpdated).await?;
    let service = saved.into_inner();
    toast::success("service_updated", &service.name)?;

    Ok(redirect!(show, &service))
}

/// Its monitors keep running untouched; they only leave the service.
pub async fn destroy(service: Service) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::ServiceDeleted).on(&service);
    toast::success("service_deleted", &service.name)?;
    services::delete(service).await?;
    entry.await?;

    Ok(redirect!(index))
}

impl ServiceForm {
    pub fn settings(self) -> ServiceSettings {
        ServiceSettings {
            identity: Identity::new(&self.key, &self.managed_by),
            muted: self.muted,
            name: self.name,
            group: self.group,
            roles: self
                .roles
                .into_iter()
                .map(|role| RoleSettings {
                    id: role.id,
                    kind: role.kind,
                    name: role.name,
                    impact: role.impact,
                    requirement: role.requirement,
                    min_up: role.min_up,
                    external: role.external,
                    members: role
                        .monitors
                        .into_iter()
                        .map(|monitor| MemberSettings {
                            monitor_id: monitor.id,
                            is_primary: monitor.primary,
                        })
                        .collect(),
                })
                .collect(),
            dependencies: self
                .depends_on
                .into_iter()
                .map(|other| DependencySettings {
                    service_id: other.id,
                    impact: other.impact,
                })
                .collect(),
        }
    }
}

/// The latest of what happened to the service and who did it. The log is for admins, so viewers get none.
async fn activity(user: &User, service: &Service) -> laravel::Result<Option<Vec<LogEntry>>> {
    if !user.is_admin() {
        return Ok(None);
    }

    let entries = LogEntry::query()
        .filter(LogEntry::subject_kind.eq(Service::KIND) & LogEntry::subject_id.eq(service.id))
        .order_by(LogEntry::created_at.desc())
        .order_by(LogEntry::id.desc())
        .limit(ACTIVITY_LIMIT)
        .get()
        .await?;

    Ok(Some(entries))
}

/// Every monitor a service could hold. One that already sits in another service says which, so the form can
/// explain why it cannot be picked.
async fn monitor_options(service_id: Option<Uuid>) -> laravel::Result<Vec<Value>> {
    let monitors = Monitor::query()
        .with((Monitor::group, Monitor::environment))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;
    let services = services::by_monitor().await?;
    let service_of = |monitor_id: Uuid| {
        services
            .get(&monitor_id)
            .filter(|service| Some(service.id) != service_id)
    };

    Ok(monitors
        .iter()
        .map(|monitor| {
            json!({
                "id": monitor.id,
                "name": monitor.name,
                "kind": monitor.probe.kind(),
                "target": monitor.probe.target(),
                "group": monitor.group.as_ref().map(|group| &group.name),
                "environment": monitor.environment.as_ref().map(|environment| &environment.name),
                "service": service_of(monitor.id).map(|service| &service.name),
            })
        })
        .collect())
}

/// The other services this one could depend on. One that already needs this service says so, since depending on
/// it would make a circle.
async fn service_options(service_id: Option<Uuid>) -> laravel::Result<Vec<Value>> {
    let overview = services::overview(&maintenance::current().await?).await?;

    Ok(overview
        .services
        .iter()
        .filter(|other| Some(other.id) != service_id)
        .map(|other| {
            json!({
                "id": other.id,
                "name": other.name,
                "needs_this": service_id.is_some_and(|id| overview.needs(other.id, id)),
            })
        })
        .collect())
}

/// One role per kind the picked monitors look like, so a service made from a selection starts out sorted.
fn suggested_roles(picked: &[Uuid], options: &[Value]) -> Vec<Value> {
    let mut roles: Vec<(RoleKind, Vec<Value>)> = Vec::new();

    for option in options {
        let is_free = option["service"].is_null();
        let id = option["id"].as_str().and_then(|id| id.parse::<Uuid>().ok());

        let Some(id) = id.filter(|id| is_free && picked.contains(id)) else {
            continue;
        };

        let kind = match option["kind"].as_str() {
            Some("http") => RoleKind::Frontend,
            Some("tcp") => RoleKind::Database,
            Some("ping") => RoleKind::AppServer,
            Some("push") => RoleKind::Workers,
            _ => RoleKind::Other,
        };
        let member = json!({ "id": id, "primary": false });

        match roles.iter_mut().find(|(existing, _)| *existing == kind) {
            Some((_, members)) => members.push(member),
            None => roles.push((kind, vec![member])),
        }
    }

    roles
        .into_iter()
        .map(|(kind, members)| {
            json!({
                "id": null,
                "kind": kind,
                "name": "",
                "impact": kind.default_impact(),
                "requirement": kind.default_requirement(members.len()),
                "min_up": null,
                "external": false,
                "monitors": members,
            })
        })
        .collect()
}

/// The kinds a role can be, each with what the form fills in for it.
fn kinds() -> Vec<Value> {
    RoleKind::ALL
        .iter()
        .map(|kind| {
            json!({
                "kind": kind,
                "label": kind.label(),
                "impact": kind.default_impact(),
                "requirement": kind.default_requirement(1),
                "requirement_for_many": kind.default_requirement(3),
            })
        })
        .collect()
}

async fn group_options() -> laravel::Result<Vec<MonitorGroup>> {
    MonitorGroup::query().order_by(MonitorGroup::name.asc()).get().await
}
