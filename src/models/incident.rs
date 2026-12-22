use laravel::model::{BelongsTo, HasMany, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{AlertDelivery, Monitor, Service, ServiceStatus};

/// One stretch of downtime of a monitor or a service, from the check that marked it down to its recovery.
#[model]
pub struct Incident {
    pub id: Uuid,
    /// Set when the incident is a monitor's; a service's has `service_id` instead.
    pub monitor_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    /// The service incident that a monitor's incident is part of.
    pub parent_incident_id: Option<Uuid>,
    pub cause: Option<String>,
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
