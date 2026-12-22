use laravel::model::create;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::automations::scope;
use crate::automations::subject::Subject;
use crate::jobs::MatchFlows;
use crate::models::{Incident, Monitor, ProbeKind, RecordedEvent, RoleKind, Service, ServiceStatus};

/// The events flows can start on. More kinds of event may be recorded than are listed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventType {
    #[serde(rename = "monitor.down")]
    MonitorDown,
    #[serde(rename = "monitor.up")]
    MonitorUp,
    #[serde(rename = "certificate.expiring")]
    CertificateExpiring,
    #[serde(rename = "certificate.renewed")]
    CertificateRenewed,
    #[serde(rename = "service.down")]
    ServiceDown,
    #[serde(rename = "service.up")]
    ServiceUp,
    #[serde(rename = "service.degraded")]
    ServiceDegraded,
    #[serde(rename = "service.at_risk")]
    ServiceAtRisk,
}

impl EventType {
    pub const ALL: [EventType; 8] = [
        EventType::MonitorDown,
        EventType::MonitorUp,
        EventType::CertificateExpiring,
        EventType::CertificateRenewed,
        EventType::ServiceDown,
        EventType::ServiceUp,
        EventType::ServiceDegraded,
        EventType::ServiceAtRisk,
    ];

    pub fn named(name: &str) -> Option<EventType> {
        Self::ALL.into_iter().find(|event| event.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            EventType::MonitorDown => "monitor.down",
            EventType::MonitorUp => "monitor.up",
            EventType::CertificateExpiring => "certificate.expiring",
            EventType::CertificateRenewed => "certificate.renewed",
            EventType::ServiceDown => "service.down",
            EventType::ServiceUp => "service.up",
            EventType::ServiceDegraded => "service.degraded",
            EventType::ServiceAtRisk => "service.at_risk",
        }
    }

    pub fn is_about_service(self) -> bool {
        matches!(
            self,
            EventType::ServiceDown | EventType::ServiceUp | EventType::ServiceDegraded | EventType::ServiceAtRisk
        )
    }

    /// Whether the event is the start of something that ends, which a flow can wait for and remind about.
    pub fn opens_trouble(self) -> bool {
        matches!(
            self,
            EventType::MonitorDown | EventType::ServiceDown | EventType::ServiceDegraded | EventType::ServiceAtRisk
        )
    }
}

/// What an event keeps of the moment it happened, so its messages read the same after the monitor changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Payload {
    #[serde(default)]
    pub monitor: Option<MonitorSnapshot>,
    #[serde(default)]
    pub incident: Option<IncidentSnapshot>,
    #[serde(default)]
    pub certificate: Option<CertificateSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<ServiceSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServiceSnapshot {
    pub name: String,
    pub status: ServiceStatus,
    pub roles: Vec<RoleSnapshot>,
    /// The services that suffer from this one, and how they read because of it.
    #[serde(default)]
    pub affected: Vec<AffectedSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AffectedSnapshot {
    pub id: Uuid,
    pub name: String,
    pub status: ServiceStatus,
}

impl ServiceSnapshot {
    /// Which roles make a service that still works less than fine, such as "Cache down".
    pub fn cause(&self) -> String {
        let roles = |status: ServiceStatus| -> Vec<&str> {
            self.roles
                .iter()
                .filter(|role| role.status == status)
                .map(|role| role.name.as_str())
                .collect()
        };

        [
            (ServiceStatus::Down, "down"),
            (ServiceStatus::Degraded, "slow"),
            (ServiceStatus::AtRisk, "without a spare"),
        ]
        .into_iter()
        .map(|(status, state)| (roles(status), state))
        .find(|(names, _)| !names.is_empty())
        .map(|(names, state)| format!("{} {state}", joined(&names)))
        .unwrap_or_default()
    }

    pub fn affected_names(&self) -> String {
        joined(
            &self
                .affected
                .iter()
                .map(|service| service.name.as_str())
                .collect::<Vec<_>>(),
        )
    }
}

/// "Database", "Database and Front door", "API, Database and Front door".
pub fn joined(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [name] => (*name).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleSnapshot {
    pub name: String,
    pub kind: RoleKind,
    pub external: bool,
    pub status: ServiceStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorSnapshot {
    pub name: String,
    pub kind: ProbeKind,
    pub target: Option<String>,
}

impl From<&Monitor> for MonitorSnapshot {
    fn from(monitor: &Monitor) -> Self {
        Self {
            name: monitor.name.clone(),
            kind: monitor.probe.kind(),
            target: monitor.probe.target(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IncidentSnapshot {
    pub cause: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
}

impl From<&Incident> for IncidentSnapshot {
    fn from(incident: &Incident) -> Self {
        Self {
            cause: incident.cause.clone(),
            started_at: incident.started_at,
            resolved_at: incident.resolved_at,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CertificateSnapshot {
    pub expires_at: Timestamp,
}

impl Payload {
    pub fn of(event: &RecordedEvent) -> Payload {
        serde_json::from_value(event.payload.clone()).unwrap_or_default()
    }
}

/// Stores what happened to a monitor and queues the matching of flows. Called inside the transaction
/// that writes the change itself, so there is never one without the other; the job waits for the commit.
pub async fn record(
    event: EventType,
    monitor: &Monitor,
    incident: Option<&Incident>,
) -> laravel::Result<RecordedEvent> {
    let recorded = store(event, monitor, incident).await?;

    MatchFlows { event_id: recorded.id }.dispatch().await?;

    Ok(recorded)
}

/// Stores an event without starting anything on it.
pub async fn store(event: EventType, monitor: &Monitor, incident: Option<&Incident>) -> laravel::Result<RecordedEvent> {
    let payload = Payload {
        monitor: Some(MonitorSnapshot::from(monitor)),
        incident: incident.map(IncidentSnapshot::from),
        certificate: monitor
            .certificate_expires_at
            .filter(|_| matches!(event, EventType::CertificateExpiring | EventType::CertificateRenewed))
            .map(|expires_at| CertificateSnapshot { expires_at }),
        service: None,
    };

    create!(RecordedEvent {
        team_id: scope::team_id(),
        kind: event.name(),
        subject_type: Subject::MONITOR,
        subject_id: Some(monitor.id),
        monitor_id: Some(monitor.id),
        incident_id: incident.map(|incident| incident.id),
        payload: serde_json::to_value(payload)?,
        occurred_at: laravel::now(),
    })
    .await
}

/// The same for a service.
pub async fn record_for_service(
    event: EventType,
    service: &Service,
    snapshot: ServiceSnapshot,
    incident: Option<&Incident>,
) -> laravel::Result<RecordedEvent> {
    let recorded = store_for_service(event, service, snapshot, incident).await?;

    MatchFlows { event_id: recorded.id }.dispatch().await?;

    Ok(recorded)
}

pub async fn store_for_service(
    event: EventType,
    service: &Service,
    snapshot: ServiceSnapshot,
    incident: Option<&Incident>,
) -> laravel::Result<RecordedEvent> {
    let payload = Payload {
        incident: incident.map(IncidentSnapshot::from),
        service: Some(snapshot),
        ..Payload::default()
    };

    create!(RecordedEvent {
        team_id: scope::team_id(),
        kind: event.name(),
        subject_type: Subject::SERVICE,
        subject_id: Some(service.id),
        incident_id: incident.map(|incident| incident.id),
        payload: serde_json::to_value(payload)?,
        occurred_at: laravel::now(),
    })
    .await
}

/// Makes up an event for trying a flow when nothing real has happened yet. It starts no flows, and is
/// kept apart from real history by its subject type.
pub async fn sample(event: EventType, subject: &Subject) -> laravel::Result<RecordedEvent> {
    let now = laravel::now().timestamp();
    let outage = |cause: &str, is_over: bool| IncidentSnapshot {
        cause: Some(cause.into()),
        started_at: now.minus(5.minutes()),
        resolved_at: is_over.then_some(now),
    };
    let certificate = |days: i64| CertificateSnapshot {
        expires_at: now.plus(days.days()),
    };

    let mut payload = match subject {
        Subject::Monitor(monitor) => Payload {
            monitor: Some(MonitorSnapshot::from(&**monitor)),
            ..Payload::default()
        },
        Subject::Service(service) => Payload {
            service: Some(sample_of(event, service)),
            ..Payload::default()
        },
    };

    match event {
        EventType::MonitorDown => payload.incident = Some(outage("Unexpected status 503", false)),
        EventType::MonitorUp => payload.incident = Some(outage("Unexpected status 503", true)),
        EventType::CertificateExpiring => payload.certificate = Some(certificate(7)),
        EventType::CertificateRenewed => payload.certificate = Some(certificate(90)),
        EventType::ServiceDown | EventType::ServiceUp => {
            let role = payload.service.as_ref().and_then(|service| service.roles.first());
            let cause = role.map_or_else(|| "The service is down".into(), |role| format!("{} down", role.name));

            payload.incident = Some(outage(&cause, event == EventType::ServiceUp));
        }
        EventType::ServiceDegraded | EventType::ServiceAtRisk => {}
    }

    create!(RecordedEvent {
        team_id: scope::team_id(),
        kind: event.name(),
        subject_type: SAMPLE,
        subject_id: Some(subject.id()),
        monitor_id: subject.monitor().map(|monitor| monitor.id),
        payload: serde_json::to_value(payload)?,
        occurred_at: laravel::now(),
    })
    .await
}

/// The service as it would stand at the event, with its first role as the one in trouble.
fn sample_of(event: EventType, service: &Service) -> ServiceSnapshot {
    let (status, trouble) = match event {
        EventType::ServiceDown => (ServiceStatus::Down, ServiceStatus::Down),
        EventType::ServiceDegraded => (ServiceStatus::Degraded, ServiceStatus::Down),
        EventType::ServiceAtRisk => (ServiceStatus::AtRisk, ServiceStatus::AtRisk),
        _ => (ServiceStatus::Up, ServiceStatus::Up),
    };

    ServiceSnapshot {
        name: service.name.clone(),
        status,
        roles: service
            .roles
            .iter()
            .enumerate()
            .map(|(index, role)| RoleSnapshot {
                name: role.name.clone(),
                kind: role.kind,
                external: role.external,
                status: if index == 0 { trouble } else { ServiceStatus::Up },
            })
            .collect(),
        affected: Vec::new(),
    }
}

pub const SAMPLE: &str = "sample";

/// The latest real events of these types, for the samples the editor offers.
pub async fn recent(types: &[EventType], limit: u64) -> laravel::Result<Vec<RecordedEvent>> {
    let names: Vec<&str> = types.iter().map(|event| event.name()).collect();

    scope::events()
        .filter(RecordedEvent::kind.is_in(names) & RecordedEvent::subject_type.ne(SAMPLE))
        .order_by(RecordedEvent::occurred_at.desc())
        .order_by(RecordedEvent::id.desc())
        .limit(limit)
        .get()
        .await
}

/// When the trouble that `event` opened at a service was over: at the next thing that happened to it, as one event is
/// recorded per change.
pub async fn ended_at(event: &RecordedEvent) -> laravel::Result<Option<Timestamp>> {
    let next = scope::events()
        .filter(RecordedEvent::subject_type.eq(Subject::SERVICE) & RecordedEvent::subject_id.eq(event.subject_id))
        .filter(RecordedEvent::occurred_at.gt(event.occurred_at))
        .order_by(RecordedEvent::occurred_at.asc())
        .first()
        .await?;

    Ok(next.map(|next| next.occurred_at))
}

/// What happened to the event's service in the `seconds` before it, newest first.
pub async fn before(event: &RecordedEvent, seconds: i64) -> laravel::Result<Vec<RecordedEvent>> {
    scope::events()
        .filter(RecordedEvent::subject_type.eq(Subject::SERVICE) & RecordedEvent::subject_id.eq(event.subject_id))
        .filter(
            RecordedEvent::occurred_at.lt(event.occurred_at)
                & RecordedEvent::occurred_at.ge(event.occurred_at.minus(seconds.seconds())),
        )
        .order_by(RecordedEvent::occurred_at.desc())
        .order_by(RecordedEvent::id.desc())
        .get()
        .await
}

pub async fn find(id: Uuid) -> laravel::Result<Option<RecordedEvent>> {
    scope::events().filter(RecordedEvent::id.eq(id)).first().await
}
