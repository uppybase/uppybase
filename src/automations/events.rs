use laravel::model::create;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::automations::scope;
use crate::automations::subject::Subject;
use crate::jobs::MatchFlows;
use crate::models::{Incident, Monitor, ProbeKind, RecordedEvent};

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
}

impl EventType {
    pub const ALL: [EventType; 4] = [
        EventType::MonitorDown,
        EventType::MonitorUp,
        EventType::CertificateExpiring,
        EventType::CertificateRenewed,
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
        }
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonitorSnapshot {
    pub name: String,
    pub kind: ProbeKind,
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IncidentSnapshot {
    pub cause: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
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
        monitor: Some(MonitorSnapshot {
            name: monitor.name.clone(),
            kind: monitor.probe.kind(),
            target: monitor.probe.target(),
        }),
        incident: incident.map(|incident| IncidentSnapshot {
            cause: incident.cause.clone(),
            started_at: incident.started_at,
            resolved_at: incident.resolved_at,
        }),
        certificate: monitor
            .certificate_expires_at
            .filter(|_| matches!(event, EventType::CertificateExpiring | EventType::CertificateRenewed))
            .map(|expires_at| CertificateSnapshot { expires_at }),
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

/// Makes up an event for trying a flow when nothing real has happened yet. It starts no flows, and is
/// kept apart from real history by its subject.
pub async fn sample(event: EventType, monitor: &Monitor) -> laravel::Result<RecordedEvent> {
    let now = laravel::now().timestamp();
    let incident = match event {
        EventType::MonitorDown | EventType::MonitorUp => Some(IncidentSnapshot {
            cause: Some("Unexpected status 503".into()),
            started_at: now.minus(5.minutes()),
            resolved_at: (event == EventType::MonitorUp).then_some(now),
        }),
        EventType::CertificateExpiring | EventType::CertificateRenewed => None,
    };
    let certificate = match event {
        EventType::CertificateExpiring => Some(now.plus(7.days())),
        EventType::CertificateRenewed => Some(now.plus(90.days())),
        EventType::MonitorDown | EventType::MonitorUp => None,
    };
    let payload = Payload {
        monitor: Some(MonitorSnapshot {
            name: monitor.name.clone(),
            kind: monitor.probe.kind(),
            target: monitor.probe.target(),
        }),
        incident,
        certificate: certificate.map(|expires_at| CertificateSnapshot { expires_at }),
    };

    create!(RecordedEvent {
        team_id: scope::team_id(),
        kind: event.name(),
        subject_type: SAMPLE,
        subject_id: Some(monitor.id),
        monitor_id: Some(monitor.id),
        payload: serde_json::to_value(payload)?,
        occurred_at: laravel::now(),
    })
    .await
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

pub async fn find(id: Uuid) -> laravel::Result<Option<RecordedEvent>> {
    scope::events().filter(RecordedEvent::id.eq(id)).first().await
}
