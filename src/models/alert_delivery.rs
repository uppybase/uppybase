use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// One alert handed to one channel, or held back from it.
#[model(table = "alert_deliveries")]
pub struct AlertDelivery {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub flow_run_id: Option<Uuid>,
    pub node_id: Option<String>,
    pub notification_channel_id: Uuid,
    pub incident_id: Option<Uuid>,
    pub kind: DeliveryKind,
    pub status: DeliveryStatus,
    pub error: Option<String>,
    pub sent_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryKind {
    Alert,
    Reminder,
    Recovery,
    Escalation,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Sent,
    Failed,
    /// Held back because the channel already got its fill of alerts for now.
    Suppressed,
}
