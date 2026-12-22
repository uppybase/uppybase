use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::Value;

/// Something that happened, kept as history and as what flows start on. It stays when its monitor is deleted.
#[model(table = "events")]
pub struct RecordedEvent {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    /// Such as `monitor.down`.
    #[column("type")]
    #[serde(rename = "type")]
    pub kind: String,
    /// The version of the payload's shape.
    #[default]
    pub version: i16,
    pub subject_type: String,
    pub subject_id: Option<Uuid>,
    pub monitor_id: Option<Uuid>,
    pub incident_id: Option<Uuid>,
    /// `system`, `user`, `api_key` or `flow`.
    #[default]
    pub actor_type: String,
    pub actor_id: Option<Uuid>,
    pub payload: Value,
    pub occurred_at: Timestamp,
}

impl RecordedEvent {
    /// The service the event is about, if it is about one. Made-up events count too.
    pub fn service_id(&self) -> Option<Uuid> {
        self.subject_id.filter(|_| self.kind.starts_with("service."))
    }
}
