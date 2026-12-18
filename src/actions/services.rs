use std::collections::{HashMap, HashSet};

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::groups;
use crate::actions::maintenance::Maintenance;
use crate::models::{
    DisplayStatus, Impact, Monitor, Requirement, RoleKind, Service, ServiceRole, ServiceRoleMember, ServiceStatus,
};

/// Everything a person or API client chooses about a service.
pub struct ServiceSettings {
    pub name: String,
    /// A blank name means no group.
    pub group: Option<String>,
    pub roles: Vec<RoleSettings>,
}

pub struct RoleSettings {
    /// The role being changed; a role without one is new.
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
    settings.check(None).await?;

    let service = create!(Service {
        name: settings.name.trim(),
        group_id: groups::resolve(settings.group.as_deref()).await?,
    })
    .await?;

    for (position, role) in settings.roles.into_iter().enumerate() {
        role.save(&service, None, position).await?;
    }

    Ok(service)
}

/// Roles sent with their id keep it, so whatever points at a role still does after an edit.
pub async fn update(mut service: Service, settings: ServiceSettings) -> laravel::Result<Service> {
    settings.check(Some(service.id)).await?;

    update!(service {
        name: settings.name.trim(),
        group_id: groups::resolve(settings.group.as_deref()).await?,
    })
    .await?;

    let mut existing = service.roles().get().await?;

    for (position, role) in settings.roles.into_iter().enumerate() {
        let current = role
            .id
            .and_then(|id| existing.iter().position(|existing| existing.id == id))
            .map(|index| existing.swap_remove(index));

        role.save(&service, current, position).await?;
    }

    for removed in existing {
        removed.delete().await?;
    }

    Ok(service)
}

/// The service that already goes by this name, if any. Names are unique regardless of case.
pub async fn named(name: &str) -> laravel::Result<Option<Service>> {
    let services = Service::all().await?;

    Ok(services
        .into_iter()
        .find(|service| service.name.trim().to_lowercase() == name.trim().to_lowercase()))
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
    let ids = monitor_ids(service).await?;

    update!(Monitor::query().filter(Monitor::id.is_in(&ids)) { paused: true }).await?;

    Ok(())
}

/// Only monitors that were paused are checked right away, so running ones keep their rhythm.
pub async fn resume(service: &Service) -> laravel::Result<()> {
    let ids = monitor_ids(service).await?;

    update!(Monitor::query().filter(Monitor::id.is_in(&ids) & Monitor::paused.eq(true)) {
        paused: false,
        next_check_at: laravel::now(),
    })
    .await?;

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

        Ok(())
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

    async fn save(self, service: &Service, current: Option<ServiceRole>, position: usize) -> laravel::Result<()> {
        let name = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(self.kind.label())
            .to_owned();
        let impact = self.impact.unwrap_or(self.kind.default_impact());
        let requirement = self
            .requirement
            .unwrap_or(self.kind.default_requirement(self.members.len()));
        let min_up = self.min_up.filter(|_| requirement == Requirement::Custom);
        let position = i32::try_from(position).unwrap_or(i32::MAX);

        let role = match current {
            Some(mut role) => {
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

        for member in self.members {
            create!(ServiceRoleMember {
                service_role_id: role.id,
                monitor_id: member.monitor_id,
                is_primary: member.is_primary,
            })
            .await?;
        }

        Ok(())
    }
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

/// The loaded roles of a service in the order they were given, each with its state, and the service's own status.
pub fn states<'a>(
    service: &'a Service,
    maintenance: &Maintenance,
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
                    status: member.monitor.display_status(maintenance.covers(member.monitor_id)),
                    is_primary: member.is_primary,
                })
                .collect();

            (role, role_state(role.requirement, role.min_up, &members))
        })
        .collect();
    let status = status(states.iter().map(|(role, state)| (role.impact, state.status)));

    (states, status)
}
