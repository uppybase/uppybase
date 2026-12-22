use laravel::db::Condition;
use laravel::model::{BelongsTo, HasMany, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::{AlertDelivery, Monitor, Service, ServiceStatus};

/// One stretch of downtime of a monitor or a service, from the check that marked it down to its recovery. The one
/// exception is a service that someone reported as degraded: that is an incident too, but no downtime.
#[model]
pub struct Incident {
    pub id: Uuid,
    /// Set when the incident is a monitor's; a service's has `service_id` instead.
    pub monitor_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    /// The service incident that a monitor's incident is part of.
    pub parent_incident_id: Option<Uuid>,
    pub cause: Option<String>,
    /// How bad it is according to the person who reported it, or `None` when the checks opened it.
    pub reported_as: Option<ReportedStatus>,
    /// The name of the person or API key that reported it.
    pub reported_by: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
    /// When the alert was last repeated because the monitor was still down.
    #[serde(skip)]
    pub reminded_at: Option<Timestamp>,

    #[belongs_to]
    pub monitor: BelongsTo<Option<Monitor>>,
    #[belongs_to]
    pub service: BelongsTo<Option<Service>>,
    #[has_many]
    pub alert_deliveries: HasMany<AlertDelivery>,
    #[has_many]
    pub messages: HasMany<IncidentMessage>,
}

impl Incident {
    /// Only incidents that are downtime.
    pub fn is_downtime() -> Condition {
        Incident::reported_as.is_null() | Incident::reported_as.eq(ReportedStatus::Down)
    }
}

/// What a person can say about a service that its monitors do not see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ReportedStatus {
    Degraded,
    Down,
}

impl From<ReportedStatus> for ServiceStatus {
    fn from(status: ReportedStatus) -> Self {
        match status {
            ReportedStatus::Degraded => ServiceStatus::Degraded,
            ReportedStatus::Down => ServiceStatus::Down,
        }
    }
}

/// Something the team wrote about an incident of a service.
#[model]
pub struct IncidentMessage {
    pub id: Uuid,
    pub incident_id: Uuid,
    /// The name of the person or API key that wrote it.
    pub author: Option<String>,
    pub body: String,
    /// Whether status pages that show the service show it too, for as long as the incident is open.
    #[default]
    pub is_public: bool,
    pub posted_at: Timestamp,
}

/// A stretch in which an incident at one service dragged another along.
#[model]
pub struct AffectedService {
    pub id: Uuid,
    /// `None` once the service that caused it was deleted.
    pub incident_id: Option<Uuid>,
    pub service_id: Uuid,
    /// How the incident alone made the service read: down or degraded.
    pub status: ServiceStatus,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,

    #[belongs_to]
    pub service: BelongsTo<Service>,
}
