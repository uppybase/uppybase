use laravel::auth::Authenticatable;
use laravel::console::clap;
use laravel::hash::PasswordHash;
use laravel::model::{BelongsTo, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::models::User;

/// A bearer token for the REST API. Only its hash is stored; the token itself is shown once, on creation.
///
/// A personal key belongs to one person and can never do more than they can; it goes when they go.
/// A team key belongs to no one, so automations keep running when the person who made it leaves.
#[model]
pub struct ApiKey {
    pub id: Uuid,
    /// The person a personal key belongs to; a team key has none.
    pub user_id: Option<Uuid>,
    pub created_by_id: Option<Uuid>,
    pub name: String,
    #[serde(skip)]
    pub token_hash: String,
    /// The start of the token, kept so a key can be recognized in a list.
    pub token_prefix: String,
    #[default]
    pub access: ApiAccess,
    pub expires_at: Option<Timestamp>,
    /// When the people who rely on this key were told it expires soon; rotating the key clears it.
    #[serde(skip)]
    pub expiry_reminded_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub user: BelongsTo<Option<User>>,
    #[belongs_to(foreign_key = "created_by_id")]
    pub created_by: BelongsTo<Option<User>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum ApiAccess {
    /// Reads everything, changes nothing.
    Read,
    /// Reads and changes everything an admin can.
    Write,
    /// Starts, renews and finishes its own maintenance, and sees nothing else.
    Maintenance,
}

/// How long a new or rotated key works.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, Enum, clap::ValueEnum)]
pub enum KeyLifetime {
    #[serde(rename = "30_days")]
    #[value(name = "30_days")]
    ThirtyDays,
    #[serde(rename = "90_days")]
    #[value(name = "90_days")]
    NinetyDays,
    #[serde(rename = "1_year")]
    #[value(name = "1_year")]
    OneYear,
    #[serde(rename = "never")]
    #[value(name = "never")]
    Never,
}

impl KeyLifetime {
    pub fn expires_at(self) -> Option<Timestamp> {
        let days = match self {
            Self::ThirtyDays => 30,
            Self::NinetyDays => 90,
            Self::OneYear => 365,
            Self::Never => return None,
        };

        Some(laravel::now().plus(days.days()).timestamp())
    }
}

impl ApiKey {
    pub fn generate_token() -> String {
        format!("uppy_{}", laravel::str::random(40))
    }

    pub fn hash(token: &str) -> String {
        hex::encode(Sha256::digest(token.as_bytes()))
    }

    pub fn prefix(token: &str) -> String {
        token.chars().take(10).collect()
    }

    pub fn is_team(&self) -> bool {
        self.user_id.is_none()
    }

    pub fn is_expired(&self) -> bool {
        self.expires_at
            .is_some_and(|expires_at| expires_at <= laravel::now().timestamp())
    }

    /// A personal key is also held to its owner's role, so demoting someone to viewer makes their keys read-only.
    pub async fn can_write(&self) -> laravel::Result<bool> {
        Ok(self.access == ApiAccess::Write && self.has_admin_rights().await?)
    }

    pub async fn can_maintain(&self) -> laravel::Result<bool> {
        Ok(matches!(self.access, ApiAccess::Write | ApiAccess::Maintenance) && self.has_admin_rights().await?)
    }

    async fn has_admin_rights(&self) -> laravel::Result<bool> {
        let Some(user_id) = self.user_id else {
            return Ok(true);
        };

        Ok(User::find(user_id).await?.is_some_and(|user| user.is_admin()))
    }
}

impl Authenticatable for ApiKey {
    type Id = Uuid;

    fn auth_id(&self) -> Uuid {
        self.id
    }

    fn auth_password(&self) -> Option<&PasswordHash> {
        None
    }

    fn remember_token(&self) -> Option<&str> {
        None
    }
}
