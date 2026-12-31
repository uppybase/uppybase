use std::collections::{HashMap, HashSet};

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::groups;
use crate::actions::identity::{self, Identity, Saved, differing};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::Maintenance;
use crate::actions::monitors;
use crate::actions::names;
use crate::actions::uptime;
use crate::automations::flows;
use crate::models::{
    DisplayStatus, Impact, Monitor, Requirement, RoleKind, Service, ServiceDependency, ServiceRole, ServiceRoleMember,
    ServiceStatus,
};

const UPTIME_DAYS: i64 = 30;

/// Everything a person or API client chooses about a service.
pub struct ServiceSettings {
    pub name: String,
    /// A blank name means no group.
    pub group: Option<String>,
    pub roles: Vec<RoleSettings>,
    pub dependencies: Vec<DependencySettings>,
    /// `None` leaves a muted service muted.
    pub muted: Option<bool>,
    pub identity: Identity,
}

/// Another service this one needs.
pub struct DependencySettings {
    pub service_id: Uuid,
    /// Left out, the service cannot do without the other.
    pub impact: Option<Impact>,
}

pub struct RoleSettings {
    /// The role being changed. Without one, a role of the same kind and name is, or else the role is new.
    pub id: Option<Uuid>,
    pub kind: RoleKind,
    /// Left blank, the role goes by its kind.
    pub name: Option<String>,
    pub impact: Option<Impact>,
    pub requirement: Option<Requirement>,
    pub min_up: Option<i32>,
    pub external: bool,
    pub members: Vec<MemberSettings>,
}

pub struct MemberSettings {
    pub monitor_id: Uuid,
    pub is_primary: bool,
}

pub async fn create(settings: ServiceSettings) -> laravel::Result<Service> {
    let key = settings.identity.asked();
    let created = db::transaction(async |_| {
        settings.identity.claim::<Service>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await;

    identity::or_taken::<Service, _>(created, key.as_deref()).await
}

/// Roles that stay keep their id, so whatever points at a role still does after an edit.
pub async fn update(service: Service, settings: ServiceSettings) -> laravel::Result<Saved<Service>> {
    let key = settings.identity.asked();
    let saved = db::transaction(async |_| Box::pin(change(service.id, settings)).await).await;

    identity::or_taken::<Service, _>(saved, key.as_deref()).await
}

/// Updates the service with this key, or creates it when there is none.
pub async fn put(key: &str, settings: ServiceSettings) -> laravel::Result<Saved<Service>> {
    let saved = db::transaction(async |_| match identity::reserve::<Service>(key).await? {
        Some(id) => Box::pin(change(id, settings)).await,
        None => Ok(Saved::Created(Box::pin(insert(settings)).await?)),
    })
    .await;

    identity::or_taken::<Service, _>(saved, Some(key)).await
}

async fn insert(settings: ServiceSettings) -> laravel::Result<Service> {
    names::lock().await?;
    settings.check(None).await?;

    let service = create!(Service {
        name: settings.name.trim(),
        group_id: groups::resolve(settings.group.as_deref()).await?,
        measured_since: laravel::now(),
        muted_at: settings.muted.unwrap_or(false).then(|| laravel::now().timestamp()),
        key: settings.identity.key_or(None),
        managed_by: settings.identity.managed_by_or(None),
    })
    .await?;

    for (position, role) in settings.roles.into_iter().enumerate() {
        role.save(&service, None, position).await?;
    }

    depend(&service, settings.dependencies).await?;

    Ok(service)
}

async fn change(id: Uuid, settings: ServiceSettings) -> laravel::Result<Saved<Service>> {
    identity::hold::<Service>(id).await?;
    let mut service = Service::find_or_fail(id).await?;
    settings.identity.claim::<Service>(service.key.as_ref()).await?;
    names::lock().await?;
    settings.check(Some(id)).await?;

    let stored = service.clone();

    update!(service {
        name: settings.name.trim(),
        group_id: groups::resolve(settings.group.as_deref()).await?,
        key: settings.identity.key_or(service.key.as_ref()),
        managed_by: settings.identity.managed_by_or(service.managed_by.as_ref()),
    })
    .await?;

    let mut changed = differing!(stored, service, [name, group_id, key, managed_by]);
    let mut has_other_roles = false;
    let existing = service
        .roles()
        .with(ServiceRole::members)
        .order_by(ServiceRole::position.asc())
        .order_by(ServiceRole::id.asc())
        .get()
        .await?;
    let (current, removed) = pair(&settings.roles, existing);

    for role in removed {
        role.delete().await?;
        has_other_roles = true;
    }

    for (position, (role, current)) in settings.roles.into_iter().zip(current).enumerate() {
        has_other_roles |= role.save(&service, current, position).await?;
    }

    if has_other_roles {
        changed.push("roles".to_owned());
    }

    if depend(&service, settings.dependencies).await? {
        changed.push("depends_on".to_owned());
    }

    if let Some(muted) = settings.muted.filter(|muted| *muted != service.muted_at.is_some()) {
        let event = if muted {
            mute(&mut service).await?;

            Event::ServiceMuted
        } else {
            unmute(&mut service).await?;

            Event::ServiceUnmuted
        };
        logs::record(event).on(&service).await?;
    }

    Ok(Saved::changed(service, changed))
}

/// The stored role behind each of these, and the stored roles that none of them is. An id decides. Without one, kind
/// and name do; of several roles that share those, the one with the same monitors is meant, and otherwise the first.
fn pair(roles: &[RoleSettings], mut existing: Vec<ServiceRole>) -> (Vec<Option<ServiceRole>>, Vec<ServiceRole>) {
    let mut pairs: Vec<Option<ServiceRole>> = roles.iter().map(|_| None).collect();
    let tests: [fn(&RoleSettings, &ServiceRole) -> bool; 3] = [
        |role, stored| role.id == Some(stored.id),
        |role, stored| role.goes_by_name_of(stored) && role.has_monitors_of(stored),
        RoleSettings::goes_by_name_of,
    ];

    for is_same in tests {
        for (role, pair) in roles.iter().zip(&mut pairs) {
            if pair.is_none() {
                *pair = existing
                    .iter()
                    .position(|stored| is_same(role, stored))
                    .map(|index| existing.remove(index));
            }
        }
    }

    (pairs, existing)
}

/// The service that already goes by this name, if any. Names are unique regardless of case.
pub async fn named(name: &str) -> laravel::Result<Option<Service>> {
    let services = Service::all().await?;

    Ok(services.into_iter().find(|service| names::is_same(&service.name, name)))
}

/// Every service with its roles and their monitors, in the order people read them.
pub async fn all() -> laravel::Result<Vec<Service>> {
    Service::query()
        .with((
            Service::group,
            Service::roles.with(ServiceRole::members.with(ServiceRoleMember::monitor.with(Monitor::environment))),
        ))
        .order_by(Service::name.asc())
        .order_by(Service::id.asc())
        .get()
        .await
}

pub async fn load(service: &mut Service) -> laravel::Result<()> {
    service
        .load((
            Service::group,
            Service::roles.with(ServiceRole::members.with(ServiceRoleMember::monitor.with(Monitor::environment))),
        ))
        .await
}

/// A service as a monitor names it.
#[derive(Clone, Serialize)]
pub struct ServiceRef {
    pub id: Uuid,
    pub name: String,
}

/// The service each monitor sits in, for the monitors that sit in one.
pub async fn by_monitor() -> laravel::Result<HashMap<Uuid, ServiceRef>> {
    let roles = ServiceRole::query()
        .with((ServiceRole::service, ServiceRole::members))
        .get()
        .await?;

    Ok(roles
        .iter()
        .flat_map(|role| {
            let service = ServiceRef {
                id: role.service.id,
                name: role.service.name.clone(),
            };

            role.members
                .iter()
                .map(move |member| (member.monitor_id, service.clone()))
        })
        .collect())
}

/// The service a monitor plays a role in, if any.
pub async fn of_monitor(monitor_id: Uuid) -> laravel::Result<Option<Uuid>> {
    let member = ServiceRoleMember::query()
        .with(ServiceRoleMember::service_role)
        .filter(ServiceRoleMember::monitor_id.eq(monitor_id))
        .first()
        .await?;

    Ok(member.map(|member| member.service_role.service_id))
}

pub async fn delete(service: Service) -> laravel::Result<()> {
    let id = service.id;
    service.delete().await?;

    flows::stop_runs_about_service(id).await
}

pub async fn has_monitor(monitor_id: Uuid) -> laravel::Result<bool> {
    ServiceRoleMember::query()
        .filter(ServiceRoleMember::monitor_id.eq(monitor_id))
        .exists()
        .await
}

/// The ids of the monitors that play a role in the service, each once.
pub async fn monitor_ids(service: &Service) -> laravel::Result<Vec<Uuid>> {
    let role_ids: Vec<Uuid> = service.roles().get().await?.iter().map(|role| role.id).collect();
    let members = ServiceRoleMember::query()
        .filter(ServiceRoleMember::service_role_id.is_in(&role_ids))
        .get()
        .await?;
    let ids: HashSet<Uuid> = members.iter().map(|member| member.monitor_id).collect();

    Ok(ids.into_iter().collect())
}

/// Stops the checks of every monitor in the service.
pub async fn pause(service: &Service) -> laravel::Result<()> {
    monitors::pause(&monitor_ids(service).await?).await
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn resume(service: &Service) -> laravel::Result<()> {
    monitors::resume(&monitor_ids(service).await?).await?;

    Ok(())
}

/// Muting a service that is muted already leaves since when.
pub async fn mute(service: &mut Service) -> laravel::Result<()> {
    if service.muted_at.is_none() {
        update!(service {
            muted_at: Some(laravel::now().timestamp())
        })
        .await?;
    }

    Ok(())
}

pub async fn unmute(service: &mut Service) -> laravel::Result<()> {
    update!(service { muted_at: None }).await?;

    Ok(())
}

impl ServiceSettings {
    async fn check(&self, service_id: Option<Uuid>) -> laravel::Result<()> {
        if self.name.trim().is_empty() {
            invalid!(name => "Give the service a name.");
        }

        if named(&self.name)
            .await?
            .is_some_and(|service| Some(service.id) != service_id)
        {
            invalid!(name => "Another service already has this name.");
        }

        if self.roles.is_empty() {
            invalid!(roles => "A service needs at least one role.");
        }

        let taken = monitors_in_other_services(service_id).await?;

        for (index, role) in self.roles.iter().enumerate() {
            role.check(index, &taken).await?;
        }

        check_dependencies(service_id, &self.dependencies).await
    }
}

impl RoleSettings {
    /// The field that makes this role unusable and why, as far as the role alone can tell.
    pub fn problem(&self) -> Option<(&'static str, &'static str)> {
        let ids: HashSet<Uuid> = self.members.iter().map(|member| member.monitor_id).collect();

        if ids.is_empty() {
            return Some(("monitors", "Pick at least one monitor for this role."));
        }

        if ids.len() != self.members.len() {
            return Some(("monitors", "A monitor can play this role only once."));
        }

        if self.members.iter().filter(|member| member.is_primary).count() > 1 {
            return Some(("monitors", "A role has at most one primary monitor."));
        }

        let fits = self
            .min_up
            .and_then(|min_up| usize::try_from(min_up).ok())
            .is_some_and(|min_up| (1..=ids.len()).contains(&min_up));

        if self.requirement == Some(Requirement::Custom) && !fits {
            return Some((
                "min_up",
                "Choose a number between 1 and the number of monitors in this role.",
            ));
        }

        None
    }

    async fn check(&self, index: usize, taken: &HashSet<Uuid>) -> laravel::Result<()> {
        if let Some((field, problem)) = self.problem() {
            invalid!(format!("roles.{index}.{field}") => problem);
        }

        let ids: Vec<Uuid> = self.members.iter().map(|member| member.monitor_id).collect();

        if Monitor::find_many(ids.clone()).await?.len() != ids.len() {
            invalid!(format!("roles.{index}.monitors") => "One of these monitors no longer exists.");
        }

        if ids.iter().any(|id| taken.contains(id)) {
            invalid!(format!("roles.{index}.monitors") => "One of these monitors is already part of another service.");
        }

        Ok(())
    }

    fn label(&self) -> &str {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.kind.label())
    }

    fn goes_by_name_of(&self, stored: &ServiceRole) -> bool {
        self.kind == stored.kind && names::is_same(self.label(), &stored.name)
    }

    fn has_monitors_of(&self, stored: &ServiceRole) -> bool {
        let ids: HashSet<Uuid> = self.members.iter().map(|member| member.monitor_id).collect();

        ids == stored.members.iter().map(|member| member.monitor_id).collect()
    }

    /// Says whether anything about the role changed. Expects the members of the current one to be loaded.
    async fn save(self, service: &Service, current: Option<ServiceRole>, position: usize) -> laravel::Result<bool> {
        let name = self.label().to_owned();
        let impact = self.impact.unwrap_or(self.kind.default_impact());
        let requirement = self
            .requirement
            .unwrap_or(self.kind.default_requirement(self.members.len()));
        let min_up = self.min_up.filter(|_| requirement == Requirement::Custom);
        let position = i32::try_from(position).unwrap_or(i32::MAX);
        let members: Vec<(Uuid, bool)> = self
            .members
            .iter()
            .map(|member| (member.monitor_id, member.is_primary))
            .collect();

        let role = match current {
            Some(mut role) => {
                let before = role.clone();
                let team: HashSet<(Uuid, bool)> = role
                    .members
                    .iter()
                    .map(|member| (member.monitor_id, member.is_primary))
                    .collect();
                let is_same_team = team == members.iter().copied().collect();

                update!(role {
                    kind: self.kind,
                    name,
                    impact,
                    requirement,
                    min_up,
                    external: self.external,
                    position,
                })
                .await?;

                if is_same_team {
                    return Ok(!role.reads_like(&before));
                }

                role.members().delete().await?;
                role
            }
            None => {
                create!(ServiceRole {
                    service_id: service.id,
                    kind: self.kind,
                    name,
                    impact,
                    requirement,
                    min_up,
                    external: self.external,
                    position,
                })
                .await?
            }
        };

        for (monitor_id, is_primary) in members {
            create!(ServiceRoleMember {
                service_role_id: role.id,
                monitor_id,
                is_primary,
            })
            .await?;
        }

        Ok(true)
    }
}

/// Makes the service depend on exactly these services, when they can be depended on.
pub async fn set_dependencies(service: &Service, dependencies: Vec<DependencySettings>) -> laravel::Result<()> {
    check_dependencies(Some(service.id), &dependencies).await?;

    db::transaction(async |_| depend(service, dependencies).await).await?;

    Ok(())
}

async fn check_dependencies(service_id: Option<Uuid>, dependencies: &[DependencySettings]) -> laravel::Result<()> {
    if dependencies.is_empty() {
        return Ok(());
    }

    let services = Service::all().await?;
    let links = links().await?;

    for (index, dependency) in dependencies.iter().enumerate() {
        if Some(dependency.service_id) == service_id {
            invalid!(format!("depends_on.{index}") => "A service cannot depend on itself.");
        }

        if dependencies[..index]
            .iter()
            .any(|earlier| earlier.service_id == dependency.service_id)
        {
            invalid!(format!("depends_on.{index}") => "This service is listed twice.");
        }

        let Some(other) = services.iter().find(|service| service.id == dependency.service_id) else {
            invalid!(format!("depends_on.{index}") => "This service no longer exists.");
        };

        if service_id.is_some_and(|id| needs(&links, other.id, id)) {
            invalid!(
                format!("depends_on.{index}") => format!("{} already depends on this service, so this would make a circle.", other.name)
            );
        }
    }

    Ok(())
}

/// Says whether what the service depends on changed.
async fn depend(service: &Service, dependencies: Vec<DependencySettings>) -> laravel::Result<bool> {
    let mut wanted: Vec<(Uuid, Impact)> = dependencies
        .iter()
        .map(|dependency| (dependency.service_id, dependency.impact.unwrap_or(Impact::Critical)))
        .collect();
    wanted.sort_by_key(|(id, _)| *id);
    wanted.dedup_by_key(|(id, _)| *id);
    let current = ServiceDependency::query().filter(ServiceDependency::service_id.eq(service.id));
    let mut stored: Vec<(Uuid, Impact)> = current
        .clone()
        .get()
        .await?
        .iter()
        .map(|dependency| (dependency.depends_on_service_id, dependency.impact))
        .collect();
    stored.sort_by_key(|(id, _)| *id);

    if wanted == stored {
        return Ok(false);
    }

    current.delete().await?;

    for (depends_on_service_id, impact) in wanted {
        create!(ServiceDependency {
            service_id: service.id,
            depends_on_service_id,
            impact,
        })
        .await?;
    }

    Ok(true)
}

pub async fn links() -> laravel::Result<Vec<Link>> {
    let dependencies = ServiceDependency::all().await?;

    Ok(dependencies
        .iter()
        .map(|dependency| Link {
            service: dependency.service_id,
            depends_on: dependency.depends_on_service_id,
            impact: dependency.impact,
        })
        .collect())
}

async fn monitors_in_other_services(service_id: Option<Uuid>) -> laravel::Result<HashSet<Uuid>> {
    let members = ServiceRoleMember::query()
        .with(ServiceRoleMember::service_role)
        .get()
        .await?;

    Ok(members
        .iter()
        .filter(|member| Some(member.service_role.service_id) != service_id)
        .map(|member| member.monitor_id)
        .collect())
}

/// How one role of a service is doing, with the numbers behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct RoleState {
    pub status: ServiceStatus,
    pub working: usize,
    pub total: usize,
    pub minimum: usize,
}

/// A monitor as a role sees it: how it reads, and whether the role cannot do without it.
pub struct Member {
    pub status: DisplayStatus,
    pub is_primary: bool,
}

/// A role is down below its minimum or without its primary. A monitor that is paused or under maintenance does not
/// work either, but a role short only because of those reads as paused or under maintenance instead of down.
pub fn role_state(requirement: Requirement, min_up: Option<i32>, members: &[Member]) -> RoleState {
    let total = members.len();
    let minimum = requirement.minimum(min_up, total);
    let works = |status: DisplayStatus| {
        matches!(
            status,
            DisplayStatus::Up | DisplayStatus::Degraded | DisplayStatus::Pending
        )
    };
    let working = members.iter().filter(|member| works(member.status)).count();
    let has = |status: DisplayStatus| members.iter().any(|member| member.status == status);
    let is_short = working < minimum || members.iter().any(|member| member.is_primary && !works(member.status));

    let status = if total == 0 {
        ServiceStatus::Pending
    } else if is_short && has(DisplayStatus::Down) {
        ServiceStatus::Down
    } else if is_short && has(DisplayStatus::Maintenance) {
        ServiceStatus::Maintenance
    } else if is_short {
        ServiceStatus::Paused
    } else if has(DisplayStatus::Degraded) {
        ServiceStatus::Degraded
    } else if working < total {
        ServiceStatus::AtRisk
    } else if members.iter().all(|member| member.status == DisplayStatus::Pending) {
        ServiceStatus::Pending
    } else {
        ServiceStatus::Up
    };

    RoleState {
        status,
        working,
        total,
        minimum,
    }
}

/// A service reads as its most alarming role, except that a supporting role that is down only degrades it.
pub fn status(roles: impl IntoIterator<Item = (Impact, ServiceStatus)>) -> ServiceStatus {
    roles
        .into_iter()
        .map(|(impact, status)| match (impact, status) {
            (Impact::Supporting, ServiceStatus::Down) => ServiceStatus::Degraded,
            (_, status) => status,
        })
        .max()
        .unwrap_or(ServiceStatus::Pending)
}

/// The loaded roles of a service in the order they were given, each with its state, and the service's own status with
/// what someone reported about it counted in.
pub fn states<'a>(
    service: &'a Service,
    maintenance: &Maintenance,
) -> (Vec<(&'a ServiceRole, RoleState)>, ServiceStatus) {
    let (roles, status) = states_by(service, &|monitor| {
        monitor.display_status(maintenance.covers(monitor.id))
    });

    (roles, with_report(service, status))
}

/// The monitors cannot say it is better than a person reported, but they can say it is worse.
pub fn with_report(service: &Service, status: ServiceStatus) -> ServiceStatus {
    match service.reported_status {
        Some(reported) if status != ServiceStatus::Down => reported.into(),
        _ => status,
    }
}

/// What the monitors alone say, with the state of each given.
pub fn states_by<'a>(
    service: &'a Service,
    status_of: &impl Fn(&Monitor) -> DisplayStatus,
) -> (Vec<(&'a ServiceRole, RoleState)>, ServiceStatus) {
    let mut roles: Vec<&ServiceRole> = service.roles.iter().collect();
    roles.sort_by_key(|role| (role.position, role.id));

    let states: Vec<(&ServiceRole, RoleState)> = roles
        .into_iter()
        .map(|role| {
            let members: Vec<Member> = role
                .members
                .iter()
                .map(|member| Member {
                    status: status_of(&member.monitor),
                    is_primary: member.is_primary,
                })
                .collect();

            (role, role_state(role.requirement, role.min_up, &members))
        })
        .collect();
    let status = status(states.iter().map(|(role, state)| (role.impact, state.status)));

    (states, status)
}

/// One service needing another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub service: Uuid,
    pub depends_on: Uuid,
    pub impact: Impact,
}

/// How a service reads once the services it depends on are counted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// What its own roles say.
    pub own: ServiceStatus,
    pub status: ServiceStatus,
    /// The service at the start of the chain that makes this one read worse than its own roles do.
    pub cause: Option<Uuid>,
}

/// Whether `from` needs `to`, directly or through other services.
pub fn needs(links: &[Link], from: Uuid, to: Uuid) -> bool {
    let mut seen = HashSet::new();
    let mut open = vec![from];

    while let Some(service) = open.pop() {
        if service == to {
            return true;
        }

        if seen.insert(service) {
            open.extend(
                links
                    .iter()
                    .filter(|link| link.service == service)
                    .map(|link| link.depends_on),
            );
        }
    }

    false
}

/// What a service passes on to one that depends on it. Only trouble visitors notice travels: a service that is at
/// risk, paused or under maintenance leaves the others alone. A degraded one degrades at most, so along a chain the
/// lightest link decides.
fn passed_on(status: ServiceStatus, impact: Impact) -> Option<ServiceStatus> {
    match (status, impact) {
        (ServiceStatus::Down, Impact::Critical) => Some(ServiceStatus::Down),
        (ServiceStatus::Down, Impact::Supporting) | (ServiceStatus::Degraded, _) => Some(ServiceStatus::Degraded),
        _ => None,
    }
}

/// Every service's reading, from what their own roles say and who depends on whom. Of several services that hurt
/// one equally, the first link names the cause.
pub fn readings(own: &HashMap<Uuid, ServiceStatus>, links: &[Link]) -> HashMap<Uuid, Reading> {
    let mut readings = HashMap::new();

    for service in own.keys() {
        read(*service, own, links, &mut readings, &mut Vec::new());
    }

    readings
}

/// A circle cannot be saved. Should one exist anyway, the link that closes it is left out, so nobody is silenced by
/// a service that in turn waits for them.
fn read(
    service: Uuid,
    own: &HashMap<Uuid, ServiceStatus>,
    links: &[Link],
    readings: &mut HashMap<Uuid, Reading>,
    path: &mut Vec<Uuid>,
) -> Reading {
    if let Some(reading) = readings.get(&service) {
        return *reading;
    }

    let status = own.get(&service).copied().unwrap_or(ServiceStatus::Pending);
    let mut reading = Reading {
        own: status,
        status,
        cause: None,
    };

    path.push(service);

    for link in links.iter().filter(|link| link.service == service) {
        if path.contains(&link.depends_on) {
            continue;
        }

        let other = read(link.depends_on, own, links, readings, path);

        if let Some(passed) = passed_on(other.status, link.impact).filter(|passed| *passed > reading.status) {
            reading.status = passed;
            reading.cause = Some(other.cause.unwrap_or(link.depends_on));
        }
    }

    path.pop();
    readings.insert(service, reading);

    reading
}

/// Another service as one end of a dependency sees it.
#[derive(Clone, Serialize)]
pub struct Neighbour {
    pub id: Uuid,
    pub name: String,
    pub impact: Impact,
    pub status: ServiceStatus,
}

/// Every service with how it reads, and who depends on whom.
pub struct Overview {
    pub services: Vec<Service>,
    pub links: Vec<Link>,
    readings: HashMap<Uuid, Reading>,
    uptimes: HashMap<Uuid, f64>,
}

pub async fn overview(maintenance: &Maintenance) -> laravel::Result<Overview> {
    let services = all().await?;
    let own = services
        .iter()
        .map(|service| (service.id, states(service, maintenance).1))
        .collect();
    let name_of = |id: Uuid| {
        services
            .iter()
            .find(|service| service.id == id)
            .map(|service| service.name.to_lowercase())
    };
    let mut links = links().await?;
    // By name, so the same service is named as the cause on every read.
    links.sort_by_cached_key(|link| name_of(link.depends_on));
    let readings = readings(&own, &links);
    let uptimes = uptime::of_services(&services.iter().collect::<Vec<_>>(), UPTIME_DAYS).await?;

    Ok(Overview {
        services,
        links,
        readings,
        uptimes,
    })
}

impl Overview {
    /// The share of the last 30 days that the service was not down, from 0 to 1.
    pub fn uptime(&self, id: Uuid) -> Option<f64> {
        self.uptimes.get(&id).copied()
    }

    pub fn service(&self, id: Uuid) -> Option<&Service> {
        self.services.iter().find(|service| service.id == id)
    }

    pub fn reading(&self, id: Uuid) -> Reading {
        self.readings.get(&id).copied().unwrap_or(Reading {
            own: ServiceStatus::Pending,
            status: ServiceStatus::Pending,
            cause: None,
        })
    }

    pub fn cause(&self, id: Uuid) -> Option<ServiceRef> {
        let cause = self.reading(id).cause?;

        Some(ServiceRef {
            id: cause,
            name: self.name(cause).to_owned(),
        })
    }

    /// The services this one needs, by name.
    pub fn depends_on(&self, id: Uuid) -> Vec<Neighbour> {
        self.neighbours(|link| (link.service == id).then_some(link.depends_on))
    }

    /// The services that need this one, by name.
    pub fn used_by(&self, id: Uuid) -> Vec<Neighbour> {
        self.neighbours(|link| (link.depends_on == id).then_some(link.service))
    }

    /// Whether `from` needs `to`, directly or through other services.
    pub fn needs(&self, from: Uuid, to: Uuid) -> bool {
        needs(&self.links, from, to)
    }

    fn neighbours(&self, other: impl Fn(&Link) -> Option<Uuid>) -> Vec<Neighbour> {
        let mut neighbours: Vec<Neighbour> = self
            .links
            .iter()
            .filter_map(|link| {
                let id = other(link)?;

                Some(Neighbour {
                    id,
                    name: self.name(id).to_owned(),
                    impact: link.impact,
                    status: self.reading(id).status,
                })
            })
            .collect();
        neighbours.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));

        neighbours
    }

    fn name(&self, id: Uuid) -> &str {
        self.service(id).map_or("", |service| service.name.as_str())
    }
}
