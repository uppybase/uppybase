//! Services on a status page. Visitors get a service's public name, its state and its uptime, and the same for the
//! roles someone chose to show. Nothing else about the inside of a service may leave this module.

use std::collections::HashMap;

use laravel::model::create;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::actions::coverage::Coverage;
use crate::actions::maintenance::Maintenance;
use crate::actions::services::{self, Link, RoleState};
use crate::actions::status_pages::Shown;
use crate::actions::uptime::{self, Outage, ServiceDay};
use crate::models::{
    DisplayStatus, Incident, Monitor, PageService, PageServiceRole, Service, ServiceRole, ServiceStatus, StatusPage,
};

/// A service on a page, as people and API clients choose it and read it back.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Placement {
    pub id: Uuid,
    /// What visitors read instead of the service's own name.
    pub public_name: Option<String>,
    /// The roles visitors see. The others stay hidden.
    pub roles: Vec<RolePlacement>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RolePlacement {
    pub id: Uuid,
    pub public_name: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicService {
    pub name: String,
    /// Never at risk: visitors notice nothing of that.
    pub status: ServiceStatus,
    pub uptime: Option<f64>,
    pub days: Vec<ServiceDay>,
    pub parts: Vec<PublicPart>,
}

/// What the team tells visitors about an open incident at a service, newest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicReport {
    pub name: String,
    /// How the service reads on the page, which can be worse or better by now than what was reported.
    pub status: ServiceStatus,
    pub updates: Vec<PublicUpdate>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicUpdate {
    pub body: String,
    pub posted_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicPart {
    pub name: String,
    pub status: ServiceStatus,
}

/// These services without the ones and the roles that no longer exist, as they may have been deleted while the form was
/// open.
pub async fn existing(chosen: Vec<Placement>) -> laravel::Result<Vec<Placement>> {
    let services = Service::query()
        .with(Service::roles)
        .filter(Service::id.is_in(chosen.iter().map(|placement| placement.id).collect::<Vec<Uuid>>()))
        .get()
        .await?;
    let mut existing: Vec<Placement> = Vec::new();

    for placement in chosen {
        let Some(service) = services.iter().find(|service| service.id == placement.id) else {
            continue;
        };
        if existing.iter().any(|placed| placed.id == service.id) {
            continue;
        }

        let roles = service
            .roles
            .iter()
            .filter_map(|role| placement.roles.iter().find(|shown| shown.id == role.id).cloned())
            .collect();

        existing.push(Placement::new(service.id, placement.public_name.as_deref(), roles));
    }

    Ok(existing)
}

impl Placement {
    /// A blank name means none, and roles have no order.
    pub fn new(id: Uuid, public_name: Option<&str>, mut roles: Vec<RolePlacement>) -> Self {
        roles.sort_by_key(|role| role.id);
        for role in &mut roles {
            role.public_name = filled(role.public_name.as_deref());
        }

        Self {
            id,
            public_name: filled(public_name),
            roles,
        }
    }
}

/// Puts exactly these services on the page, in this order.
pub async fn place(page: &StatusPage, placements: Vec<Placement>) -> laravel::Result<()> {
    page.services().delete().await?;

    for (position, placement) in placements.into_iter().enumerate() {
        let row = create!(PageService {
            status_page_id: page.id,
            service_id: placement.id,
            public_name: placement.public_name,
            position: i32::try_from(position)?,
        })
        .await?;

        for role in placement.roles {
            create!(PageServiceRole {
                page_service_id: row.id,
                service_role_id: role.id,
                public_name: role.public_name,
            })
            .await?;
        }
    }

    Ok(())
}

fn filled(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned)
}

/// The services on a page whose `services` are loaded with their roles, in order.
pub fn placements(page: &StatusPage) -> Vec<Placement> {
    let mut rows: Vec<&PageService> = page.services.iter().collect();
    rows.sort_by_key(|row| (row.position, row.id));

    rows.into_iter()
        .map(|row| {
            let mut roles: Vec<&PageServiceRole> = row.roles.iter().collect();
            roles.sort_by_key(|role| role.service_role_id);

            Placement {
                id: row.service_id,
                public_name: row.public_name.clone(),
                roles: roles
                    .into_iter()
                    .map(|role| RolePlacement {
                        id: role.service_role_id,
                        public_name: role.public_name.clone(),
                    })
                    .collect(),
            }
        })
        .collect()
}

async fn placed_on(page: &StatusPage) -> laravel::Result<Vec<Placement>> {
    let mut page = StatusPage::find_or_fail(page.id).await?;
    page.load(StatusPage::services.with(PageService::roles)).await?;

    Ok(placements(&page))
}

/// The services of one page, with everything needed to tell how visitors should read them.
pub struct PageServices {
    placements: Vec<Placement>,
    services: Vec<Service>,
    links: Vec<Link>,
}

impl PageServices {
    pub async fn of(page: &StatusPage) -> laravel::Result<Self> {
        Self::load(placed_on(page).await?).await
    }

    /// As if the page had only these services.
    pub async fn among(page: &StatusPage, service_ids: &[Uuid]) -> laravel::Result<Self> {
        let mut placements = placed_on(page).await?;
        placements.retain(|placement| service_ids.contains(&placement.id));

        Self::load(placements).await
    }

    async fn load(placements: Vec<Placement>) -> laravel::Result<Self> {
        if placements.is_empty() {
            return Ok(Self {
                placements,
                services: Vec::new(),
                links: Vec::new(),
            });
        }

        // All of them, as a service can be down because of one that is not on the page...
        Ok(Self {
            placements,
            services: services::all().await?,
            links: services::links().await?,
        })
    }

    /// Every monitor that has a say in how these services read.
    pub fn monitor_ids(&self) -> impl Iterator<Item = Uuid> {
        self.services
            .iter()
            .flat_map(|service| service.roles.iter())
            .flat_map(|role| role.members.iter().map(|member| member.monitor_id))
    }

    pub fn shown(&self, maintenance: &Maintenance) -> Vec<Shown> {
        let statuses = statuses(&self.services, &self.links, maintenance);

        self.placed()
            .map(|(placement, service)| Shown {
                monitor_id: None,
                service_id: Some(service.id),
                name: public_name(placement, service),
                status: status_of(&statuses, service.id),
            })
            .collect()
    }

    pub async fn public(&self, maintenance: &Maintenance, days: i64) -> laravel::Result<Vec<PublicService>> {
        let status_now = now(maintenance);
        let statuses = statuses(&self.services, &self.links, maintenance);
        let placed: Vec<&Service> = self.placed().map(|(_, service)| service).collect();
        let uptimes = uptime::of_services(&placed, days).await?;
        let mut history = uptime::daily_service_history(&placed, days).await?;

        Ok(self
            .placed()
            .map(|(placement, service)| PublicService {
                name: public_name(placement, service),
                status: status_of(&statuses, service.id),
                uptime: uptimes.get(&service.id).copied(),
                days: history.remove(&service.id).unwrap_or_default(),
                parts: services::states_by(service, &status_now)
                    .0
                    .into_iter()
                    .filter_map(|(role, state)| {
                        let shown = placement.roles.iter().find(|shown| shown.id == role.id)?;

                        Some(PublicPart {
                            name: shown.public_name.clone().unwrap_or_else(|| role.name.clone()),
                            status: to_visitors(state.status),
                        })
                    })
                    .collect(),
            })
            .collect())
    }

    /// What visitors call this service, when the page shows it.
    pub fn name_of(&self, service_id: Uuid) -> Option<String> {
        self.placed()
            .find(|(_, service)| service.id == service_id)
            .map(|(placement, service)| public_name(placement, service))
    }

    /// The updates meant for visitors, at the services on the page. One elsewhere that takes a service down is not
    /// mentioned, as its name may not leave the team.
    pub async fn reports(&self, maintenance: &Maintenance) -> laravel::Result<Vec<PublicReport>> {
        let ids: Vec<Uuid> = self.placed().map(|(_, service)| service.id).collect();

        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let incidents = Incident::query()
            .with(Incident::messages)
            .filter(Incident::service_id.is_in(ids) & Incident::resolved_at.is_null())
            .order_by(Incident::started_at.desc())
            .order_by(Incident::id.desc())
            .get()
            .await?;

        let statuses = statuses(&self.services, &self.links, maintenance);

        Ok(incidents
            .iter()
            .filter_map(|incident| {
                let (placement, service) = self
                    .placed()
                    .find(|(_, service)| Some(service.id) == incident.service_id)?;
                let mut updates: Vec<PublicUpdate> = incident
                    .messages
                    .iter()
                    .filter(|update| update.is_public)
                    .map(|update| PublicUpdate {
                        body: update.body.clone(),
                        posted_at: update.posted_at,
                    })
                    .collect();
                updates.sort_by_key(|update| std::cmp::Reverse(update.posted_at));

                (!updates.is_empty()).then(|| PublicReport {
                    name: public_name(placement, service),
                    status: status_of(&statuses, service.id),
                    updates,
                })
            })
            .collect())
    }

    /// When each service on the page was down since then, by its public name.
    pub async fn outages(&self, since: i64) -> laravel::Result<Vec<(String, Outage)>> {
        let ids = self.placed().map(|(_, service)| service.id).collect();
        let mut outages = uptime::service_outages(ids, since).await?;

        Ok(self
            .placed()
            .flat_map(|(placement, service)| {
                let name = public_name(placement, service);

                outages
                    .remove(&service.id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |outage| (name.clone(), outage))
            })
            .collect())
    }

    /// The services on the page that visitors will notice this work on, by their public name. Work on a part that
    /// has others to take over is left out.
    pub fn touched_by(&self, work: &Coverage) -> Vec<String> {
        let status = |monitor: &Monitor| match work.covers(monitor.id) {
            true => DisplayStatus::Maintenance,
            false => DisplayStatus::Up,
        };
        let statuses = readings(&self.services, &self.links, |service| {
            own_status(&services::states_by(service, &status).0)
        });

        self.placed()
            .filter(|(_, service)| status_of(&statuses, service.id) != ServiceStatus::Up)
            .map(|(placement, service)| public_name(placement, service))
            .collect()
    }

    fn placed(&self) -> impl Iterator<Item = (&Placement, &Service)> {
        self.placements.iter().filter_map(|placement| {
            let service = self.services.iter().find(|service| service.id == placement.id)?;

            Some((placement, service))
        })
    }
}

/// How visitors should read each of these services, with what people reported counted in.
pub fn statuses(services: &[Service], links: &[Link], maintenance: &Maintenance) -> HashMap<Uuid, ServiceStatus> {
    let status = now(maintenance);

    readings(services, links, |service| {
        services::with_report(service, own_status(&services::states_by(service, &status).0))
    })
}

fn readings(
    services: &[Service],
    links: &[Link],
    own: impl Fn(&Service) -> ServiceStatus,
) -> HashMap<Uuid, ServiceStatus> {
    let own = services.iter().map(|service| (service.id, own(service))).collect();

    services::readings(&own, links)
        .into_iter()
        .map(|(id, reading)| (id, reading.status))
        .collect()
}

fn now(maintenance: &Maintenance) -> impl Fn(&Monitor) -> DisplayStatus {
    |monitor| monitor.display_status(maintenance.covers(monitor.id))
}

fn public_name(placement: &Placement, service: &Service) -> String {
    placement.public_name.clone().unwrap_or_else(|| service.name.clone())
}

fn status_of(statuses: &HashMap<Uuid, ServiceStatus>, id: Uuid) -> ServiceStatus {
    statuses.get(&id).copied().unwrap_or(ServiceStatus::Pending)
}

/// Slow answers and lost margin are for the team to watch. To visitors the part works.
fn to_visitors(status: ServiceStatus) -> ServiceStatus {
    match status {
        ServiceStatus::Degraded | ServiceStatus::AtRisk => ServiceStatus::Up,
        status => status,
    }
}

/// What a service's own roles say to a visitor. A part that is paused or was never checked says nothing about the
/// others, so it only counts when nothing else does.
fn own_status(roles: &[(&ServiceRole, RoleState)]) -> ServiceStatus {
    let told = |status| !matches!(status, ServiceStatus::Paused | ServiceStatus::Pending);
    let has_told = roles.iter().any(|(_, state)| told(state.status));

    services::status(
        roles
            .iter()
            .filter(|(_, state)| !has_told || told(state.status))
            .map(|(role, state)| (role.impact, to_visitors(state.status))),
    )
}
