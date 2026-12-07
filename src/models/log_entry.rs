use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One thing that happened: an action someone took, a change to the setup, or an event the app noticed itself.
/// Entries are never changed; they only leave when their retention runs out.
#[model]
pub struct LogEntry {
    pub id: Uuid,
    pub level: LogLevel,
    pub category: LogCategory,
    /// A key from `actions::logs::Event`, such as `monitor.paused`. Kept as text so an entry still loads
    /// after its event is retired.
    pub event: String,
    pub actor_kind: ActorKind,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub subject_kind: Option<String>,
    pub subject_id: Option<Uuid>,
    pub subject_name: Option<String>,
    pub ip: Option<String>,
    pub context: Value,
    pub created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum LogCategory {
    /// What monitoring noticed: a monitor going down or recovering, a certificate running out.
    Check,
    Alert,
    /// Changes to monitors, status pages, channels and everything else that is set up.
    Change,
    /// Sign-ins, people, roles and API keys.
    Team,
    System,
}

impl LogCategory {
    /// Monitoring repeats itself and is kept briefly; who did what is kept longer.
    pub fn is_operational(self) -> bool {
        matches!(self, LogCategory::Check | LogCategory::Alert)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ActorKind {
    User,
    ApiKey,
    System,
    /// Someone who was not signed in, such as whoever failed a login.
    Unknown,
}
