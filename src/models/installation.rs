use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// What this server does with the data it holds. The table holds one row, created as active the
/// first time it is asked for.
#[model(table = "installation")]
pub struct Installation {
    pub id: i64,
    #[default]
    pub role: InstallationRole,
    /// Where the installation went, on a server that was retired by a move.
    pub moved_to: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum InstallationRole {
    /// Checks, alerts and backs up.
    Active,
    /// Holds a copy of another server's data and waits to take over from it.
    Standby,
    /// Handed its work to another server and keeps its data only to be looked at.
    Retired,
}

impl Installation {
    pub async fn current() -> laravel::Result<Self> {
        match Self::query().order_by(Self::id.asc()).first().await? {
            Some(installation) => Ok(installation),
            None => create!(Installation {}).await,
        }
    }
}
