use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::models::ChannelKind;

/// One alert handed to one channel, or held back from it.
#[model(table = "alert_deliveries")]
pub struct AlertDelivery {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub flow_run_id: Option<Uuid>,
    pub node_id: Option<String>,
    /// Empty once the channel is deleted; its name and kind stay behind.
    #[serde(skip)]
    pub notification_channel_id: Option<Uuid>,
    pub channel_name: String,
    pub channel_kind: ChannelKind,
    pub incident_id: Option<Uuid>,
    /// `monitor.down`, `monitor.still_down`, `monitor.up` or another of the alert's events.
    pub event: String,
    pub kind: DeliveryKind,
    pub status: DeliveryStatus,
    /// Which limit kept a held alert back.
    pub held_by: Option<HoldReason>,
    /// Why the channel could not be reached; empty for an alert that arrived. May quote the channel's response.
    #[serde(skip)]
    pub error: Option<String>,
    /// The delivery whose channel failed, when this one went to that channel's backup instead.
    pub backup_for_id: Option<Uuid>,
    /// When the alert was handed to the channel or held back from it.
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryKind {
    Alert,
    Reminder,
    Recovery,
    Escalation,
    /// The last word of a run that may send no more: says the reminders stop here. The run's own
    /// limit lets it through; the channel's and the installation's do not.
    LastReminder,
    /// Tells a channel how many alerts were held back from it. It is sent whatever the limits say.
    Summary,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    /// Handed to the queue and not delivered yet. It counts towards the limits as if it were sent.
    Queued,
    Sent,
    Failed,
    /// Kept back by a limit: recorded, not sent, and counted in the channel's next summary.
    Held,
}

impl DeliveryStatus {
    /// The alerts that went out, or are on their way: what the limits count and what says a channel was alerted.
    pub const OUT: [DeliveryStatus; 2] = [DeliveryStatus::Queued, DeliveryStatus::Sent];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum HoldReason {
    GlobalLimit,
    FlowLimit,
    ChannelLimit,
}

/// The summary a channel is owed of the alerts held back from it since `starts_at`.
#[model(table = "alert_summaries")]
pub struct AlertSummary {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    pub notification_channel_id: Uuid,
    pub starts_at: Timestamp,
    pub due_at: Timestamp,
    /// `Some(true)` until the summary is sent, `None` after; never false.
    pub pending: Option<bool>,
    pub sent_at: Option<Timestamp>,
}

/// The install-wide brake on alerts. The table holds one row.
#[model(table = "alerting_settings")]
pub struct AlertingSettings {
    pub id: Uuid,
    pub team_id: Option<Uuid>,
    /// `None` turns the brake off.
    pub max_alerts_per_hour: Option<i32>,
    /// When the limit was last reached, which is what the admins were mailed about.
    pub tripped_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}
