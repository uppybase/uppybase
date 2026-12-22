use laravel::crypt::Encrypted;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// One attempt to move this installation to another server, as the server that is being left sees it.
#[model]
pub struct ServerMove {
    pub id: Uuid,
    pub status: MoveStatus,
    /// The pairing code, kept only while the other server still needs to prove it knows it.
    #[serde(skip)]
    pub code: Option<Encrypted<String>>,
    /// A name and not a user, so it still says who after that person is gone.
    pub started_by: Option<String>,
    /// Until when a code nobody used yet is accepted.
    pub expires_at: Timestamp,
    /// Where the other server called from.
    pub peer_address: Option<String>,
    /// Where the installation lives once the move is done.
    pub new_address: Option<String>,
    #[default]
    pub failed_attempts: i32,
    pub connected_at: Option<Timestamp>,
    pub handed_over_at: Option<Timestamp>,
    pub ended_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MoveStatus {
    /// The code was shown and no server used it yet.
    Waiting,
    /// Another server holds a copy and stands by.
    Connected,
    /// This server stopped working and gave its last data away; the other has not confirmed yet.
    HandedOver,
    Completed,
    Cancelled,
    Expired,
}

impl MoveStatus {
    pub const OPEN: [Self; 3] = [Self::Waiting, Self::Connected, Self::HandedOver];

    pub fn is_open(self) -> bool {
        Self::OPEN.contains(&self)
    }
}
