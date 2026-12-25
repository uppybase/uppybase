use laravel::model::{HasMany, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// A stretch in which something on a status page was down, as its subscribers are told of it. A page has at most
/// one open.
#[model]
pub struct PageOutage {
    pub id: Uuid,
    pub status_page_id: Uuid,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,

    #[has_many]
    pub items: HasMany<PageOutageItem>,
}

/// A monitor or a service that went down in an outage.
#[model]
pub struct PageOutageItem {
    pub id: Uuid,
    pub page_outage_id: Uuid,
    pub monitor_id: Option<Uuid>,
    pub service_id: Option<Uuid>,
    pub created_at: Timestamp,
    /// When subscribers were emailed that it is down.
    pub told_at: Option<Timestamp>,
    /// Since when the page shows it as working again.
    pub resolved_at: Option<Timestamp>,
}

impl PageOutageItem {
    /// The id of the monitor or the service.
    pub fn subject_id(&self) -> Option<Uuid> {
        self.monitor_id.or(self.service_id)
    }
}
