//! Keeps the record of services in step with how they read: one incident at the service where the trouble is, the
//! services it drags along, and an event for every change.

use std::collections::HashMap;

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self, Maintenance};
use crate::actions::services::{self, Link, RoleState};
use crate::automations::events::{self, AffectedSnapshot, EventType, RoleSnapshot, ServiceSnapshot};
use crate::models::{
    AffectedService, Impact, Incident, ReportedStatus, Service, ServiceRole, ServiceRoleMember, ServiceStatus,
};

/// A service that goes down again this soon after recovering continues its incident instead of opening another.
const REOPEN_MINUTES: i64 = 5;
/// Any number no other advisory lock uses.
const LOCK: i64 = 7_311_001;

/// Records what changed since the last time, for changes that no check reports.
pub async fn sync() -> laravel::Result<()> {
    if !Service::query().exists().await? {
        return Ok(());
    }

    db::transaction(async |_| {
        lock().await?;
        Box::pin(reconcile()).await
    })
    .await
}

/// Makes everyone else wait until this transaction ends. Take it before writing incidents: whoever holds it writes to
/// those of other monitors too, and would wait forever for one that waits here.
pub async fn lock() -> laravel::Result<()> {
    let lock = LOCK;
    db::query!("SELECT pg_advisory_xact_lock({lock})::text")
        .select()
        .await?;

    Ok(())
}

/// Compares how every service reads with what was recorded, and records the difference. Needs the lock.
pub async fn reconcile() -> laravel::Result<()> {
    reconcile_after_closing(None).await
}

/// The same, right after someone closed the incident they reported at this service. A pause or maintenance would keep
/// it open otherwise, as those say nothing new.
pub async fn reconcile_after_closing(closed: Option<Uuid>) -> laravel::Result<()> {
    // Without the groups and environments `services::all` brings along: this runs every few seconds.
    let services = Service::query()
        .with(Service::roles.with(ServiceRole::members.with(ServiceRoleMember::monitor)))
        .order_by(Service::name.asc())
        .order_by(Service::id.asc())
        .get()
        .await?;
    let members: Vec<Uuid> = services
        .iter()
        .flat_map(|service| service.roles.iter())
        .flat_map(|role| role.members.iter().map(|member| member.monitor_id))
        .collect();
    let maintenance = maintenance::current_for(&members).await?;
    let links = services::links().await?;
    let mut own = HashMap::new();

    for service in &services {
        let (roles, status) = services::states(service, &maintenance);
        own.insert(service.id, status);

        if Box::pin(is_outage_on_hold(service, &maintenance)).await? {
            continue;
        }

        let status = match recordable(status) {
            None if closed == Some(service.id) => ServiceStatus::Up,
            _ => status,
        };

        // Boxed, like the other steps here: this runs deep inside the scheduler's task, and in place a debug build
        // overflows the stack of its thread...
        Box::pin(track(service, status, &roles, &services, &links)).await?;
    }

    let open: HashMap<Uuid, Incident> = Incident::query()
        .filter(Incident::service_id.is_not_null() & Incident::resolved_at.is_null() & Incident::is_downtime())
        .get()
        .await?
        .into_iter()
        .filter_map(|incident| Some((incident.service_id?, incident)))
        .filter(|(service_id, _)| own.get(service_id) == Some(&ServiceStatus::Down))
        .collect();

    for service in &services {
        if let Some(incident) = open.get(&service.id) {
            Box::pin(adopt(service, incident)).await?;
        }
    }

    Box::pin(track_affected(&services, &open, &links)).await
}

/// Whether the checks found an outage and look away by now, for a pause or maintenance. That does not end it, also when
/// a person reported the service as degraded and that is what it reads as meanwhile.
async fn is_outage_on_hold(service: &Service, maintenance: &Maintenance) -> laravel::Result<bool> {
    let (_, monitors_say) = services::states_by(service, &|monitor| {
        monitor.display_status(maintenance.covers(monitor.id))
    });

    if service.recorded_status != Some(ServiceStatus::Down) || recordable(monitors_say).is_some() {
        return Ok(false);
    }

    Incident::query()
        .filter(Incident::service_id.eq(service.id) & Incident::resolved_at.is_null())
        .filter(Incident::reported_as.is_null())
        .exists()
        .await
}

/// What a status means for the record. A pause or maintenance says nothing new about a service, so an incident stays
/// open through it, as a monitor's does.
fn recordable(status: ServiceStatus) -> Option<ServiceStatus> {
    match status {
        ServiceStatus::Paused | ServiceStatus::Maintenance => None,
        ServiceStatus::Pending => Some(ServiceStatus::Up),
        status => Some(status),
    }
}

async fn track(
    service: &Service,
    status: ServiceStatus,
    roles: &[(&ServiceRole, RoleState)],
    services: &[Service],
    links: &[Link],
) -> laravel::Result<()> {
    let Some(status) = recordable(status).filter(|status| Some(*status) != service.recorded_status) else {
        return Ok(());
    };
    let snapshot = |suffered_from: ServiceStatus| ServiceSnapshot {
        name: service.name.clone(),
        status,
        affected: dragged_along(service.id, suffered_from, services, links)
            .into_iter()
            .map(|(affected, status)| AffectedSnapshot {
                id: affected.id,
                name: affected.name.clone(),
                status,
            })
            .collect(),
        roles: roles
            .iter()
            .map(|(role, state)| RoleSnapshot {
                name: role.name.clone(),
                kind: role.kind,
                external: role.external,
                status: state.status,
            })
            .collect(),
    };

    let before = service.recorded_status.unwrap_or(ServiceStatus::Up);

    if status == ServiceStatus::Down {
        let incident = open(service, cause(roles)).await?;
        events::record_for_service(EventType::ServiceDown, service, snapshot(status), Some(&incident)).await?;
    } else if service.recorded_status == Some(ServiceStatus::Down) {
        let incident = resolve(service).await?;
        events::record_for_service(EventType::ServiceUp, service, snapshot(before), incident.as_ref()).await?;
    }

    match status {
        ServiceStatus::Degraded => {
            let reported = reported_as_degraded(service).await?;
            events::record_for_service(EventType::ServiceDegraded, service, snapshot(status), reported.as_ref())
                .await?;
        }
        ServiceStatus::AtRisk => {
            events::record_for_service(EventType::ServiceAtRisk, service, snapshot(status), None).await?;
        }
        ServiceStatus::Up
            if matches!(
                service.recorded_status,
                Some(ServiceStatus::Degraded | ServiceStatus::AtRisk)
            ) =>
        {
            events::record_for_service(EventType::ServiceUp, service, snapshot(before), None).await?;
        }
        _ => {}
    }

    // Past the model, as this is no edit and must not look like one in `updated_at`...
    let id = service.id;
    db::query!("UPDATE services SET recorded_status = {status} WHERE id = {id}")
        .update()
        .await?;

    Ok(())
}

async fn reported_as_degraded(service: &Service) -> laravel::Result<Option<Incident>> {
    Incident::query()
        .filter(Incident::service_id.eq(service.id) & Incident::resolved_at.is_null())
        .filter(Incident::reported_as.eq(ReportedStatus::Degraded))
        .first()
        .await
}

async fn open(service: &Service, cause: String) -> laravel::Result<Incident> {
    let now = laravel::now();
    // What someone reported and closed is over. A new outage does not continue it, however soon...
    let latest = Incident::query()
        .filter(Incident::service_id.eq(service.id) & Incident::is_downtime())
        .filter(Incident::reported_as.is_null() | Incident::resolved_at.is_null())
        .order_by(Incident::started_at.desc())
        .order_by(Incident::id.desc())
        .first()
        .await?;
    let may_continue = now.minus(REOPEN_MINUTES.minutes()).timestamp();

    let incident = match latest {
        Some(mut incident) if incident.resolved_at.is_none_or(|at| at >= may_continue) => {
            update!(incident { resolved_at: None }).await?;
            incident
        }
        _ => {
            create!(Incident {
                service_id: service.id,
                cause,
                started_at: now,
            })
            .await?
        }
    };

    log(Event::ServiceDown, service, &incident).await?;

    Ok(incident)
}

async fn resolve(service: &Service) -> laravel::Result<Option<Incident>> {
    let open = Incident::query()
        .filter(Incident::service_id.eq(service.id) & Incident::resolved_at.is_null() & Incident::is_downtime())
        .first()
        .await?;
    let Some(mut incident) = open else {
        return Ok(None);
    };

    update!(incident {
        resolved_at: laravel::now()
    })
    .await?;
    log(Event::ServiceRecovered, service, &incident).await?;

    Ok(Some(incident))
}

async fn log(event: Event, service: &Service, incident: &Incident) -> laravel::Result<()> {
    logs::record(event)
        .by_system()
        .on(service)
        .with("incident_id", incident.id)
        .with("cause", &incident.cause)
        .await?;

    Ok(())
}

/// Names the roles that took the service down, such as "Database and Front door down".
fn cause(roles: &[(&ServiceRole, RoleState)]) -> String {
    let names: Vec<&str> = roles
        .iter()
        .filter(|(role, state)| role.impact == Impact::Critical && state.status == ServiceStatus::Down)
        .map(|(role, _)| role.name.as_str())
        .collect();

    // A role's name can be singular or plural, so there is no verb...
    match names.as_slice() {
        [] => "The service is down".to_owned(),
        names => format!("{} down", events::joined(names)),
    }
}

/// Makes the open incidents of the service's monitors part of the service's. One that was part of an earlier service
/// incident stays there, so that one keeps its story.
async fn adopt(service: &Service, incident: &Incident) -> laravel::Result<()> {
    let ids: Vec<Uuid> = service
        .roles
        .iter()
        .flat_map(|role| role.members.iter().map(|member| member.monitor_id))
        .collect();

    update!(Incident::query().filter(
        Incident::monitor_id.is_in(ids) & Incident::resolved_at.is_null() & Incident::parent_incident_id.is_null()
    ) {
        parent_incident_id: Some(incident.id)
    })
    .await?;

    Ok(())
}

/// The services that would read worse if only `cause` were in trouble, by name: trouble a service has itself does not
/// hide that it was dragged along.
fn dragged_along<'a>(
    cause: Uuid,
    status: ServiceStatus,
    services: &'a [Service],
    links: &[Link],
) -> Vec<(&'a Service, ServiceStatus)> {
    let alone = services
        .iter()
        .map(|service| match service.id == cause {
            true => (service.id, status),
            false => (service.id, ServiceStatus::Up),
        })
        .collect();
    let readings = services::readings(&alone, links);

    services
        .iter()
        .filter_map(|service| Some((service, readings.get(&service.id)?)))
        .filter(|(_, reading)| reading.cause == Some(cause))
        .map(|(service, reading)| (service, reading.status))
        .collect()
}

/// What each open incident does to the services that need the one it is at.
async fn track_affected(services: &[Service], open: &HashMap<Uuid, Incident>, links: &[Link]) -> laravel::Result<()> {
    let mut wanted: Vec<(Uuid, Uuid, ServiceStatus)> = Vec::new();

    for (cause, incident) in open {
        wanted.extend(
            dragged_along(*cause, ServiceStatus::Down, services, links)
                .into_iter()
                .map(|(service, status)| (incident.id, service.id, status)),
        );
    }

    let current = AffectedService::query()
        .filter(AffectedService::ended_at.is_null())
        .get()
        .await?;

    for mut row in current {
        let position = wanted.iter().position(|(incident_id, service_id, status)| {
            Some(*incident_id) == row.incident_id && *service_id == row.service_id && *status == row.status
        });

        match position {
            Some(position) => {
                wanted.swap_remove(position);
            }
            None => {
                update!(row {
                    ended_at: laravel::now()
                })
                .await?;
            }
        }
    }

    for (incident_id, service_id, status) in wanted {
        create!(AffectedService {
            incident_id: Some(incident_id),
            service_id,
            status,
            started_at: laravel::now(),
        })
        .await?;
    }

    Ok(())
}
