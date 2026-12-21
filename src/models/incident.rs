use laravel::model::{BelongsTo, HasMany, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::{AlertDelivery, Monitor};

/// One stretch of downtime, from the check that marked the monitor down to its recovery.
#[model]
pub struct Incident {
    pub id: Uuid,
    /// `None` for downtime of something that is not one monitor.
    pub monitor_id: Option<Uuid>,
    pub cause: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
    /// When the alert was last repeated because the monitor was still down.
    #[serde(skip)]
    pub reminded_at: Option<Timestamp>,

    #[belongs_to]
    pub monitor: BelongsTo<Option<Monitor>>,
    #[has_many]
    pub alert_deliveries: HasMany<AlertDelivery>,
}
