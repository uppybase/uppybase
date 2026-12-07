use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::models::ChannelKind;

/// One alert about an incident that reached a channel, or was given up on after its retries.
#[model]
pub struct AlertDelivery {
    pub id: Uuid,
    pub incident_id: Uuid,
    /// Empty once the channel is deleted; its name and kind stay behind.
    #[serde(skip)]
    pub notification_channel_id: Option<Uuid>,
    pub channel_name: String,
    pub channel_kind: ChannelKind,
    /// `monitor.down`, `monitor.still_down` or `monitor.up`.
    pub event: String,
    /// Why the channel could not be reached; empty for an alert that arrived. May quote the channel's response.
    #[serde(skip)]
    pub error: Option<String>,
    pub created_at: Timestamp,
}
