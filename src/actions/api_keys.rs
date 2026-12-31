use laravel::mail as mailer;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::installation;
use crate::actions::logs::{self, Event};
use crate::mail::{self, ApiKeyExpiring};
use crate::models::{ApiAccess, ApiKey, KeyLifetime, Role, User};

/// Who a new key belongs to and who made it.
pub enum Issuer<'a> {
    /// A team key. Nobody made it when it came from the command line.
    Team {
        created_by: Option<&'a User>,
    },
    Personal(&'a User),
}

/// Makes a key and returns its token, which is known only here: the database keeps its hash.
pub async fn issue(
    issuer: Issuer<'_>,
    name: &str,
    access: ApiAccess,
    lifetime: KeyLifetime,
) -> laravel::Result<String> {
    let (user_id, created_by_id): (Option<Uuid>, Option<Uuid>) = match issuer {
        Issuer::Team { created_by } => (None, created_by.map(|user| user.id)),
        Issuer::Personal(user) => (Some(user.id), Some(user.id)),
    };
    let token = ApiKey::generate_token();

    let key = create!(ApiKey {
        user_id,
        created_by_id,
        name,
        token_hash: ApiKey::hash(&token),
        token_prefix: ApiKey::prefix(&token),
        access,
        expires_at: lifetime.expires_at(),
    })
    .await?;
    logs::record(Event::ApiKeyCreated)
        .on(&key)
        .with("access", key.access)
        .with("team", key.is_team())
        .await?;

    Ok(token)
}

/// The team key that goes by this name and still works, the newest first when there are more.
pub async fn working_team_key(name: &str) -> laravel::Result<Option<ApiKey>> {
    let keys = ApiKey::query()
        .filter(ApiKey::user_id.is_null())
        .filter(ApiKey::name.eq(name))
        .order_by(ApiKey::created_at.desc())
        .order_by(ApiKey::id.desc())
        .get()
        .await?;

    Ok(keys.into_iter().find(|key| !key.is_expired()))
}

/// Emails, once per key, the people who rely on a key that expires within a week: the admins for a team key
/// and the owner for a personal one.
pub async fn remind_expiring() -> laravel::Result<()> {
    if !installation::is_active().await? {
        return Ok(());
    }

    let now = laravel::now();
    let keys = ApiKey::query()
        .filter(ApiKey::expires_at.gt(now.timestamp()))
        .filter(ApiKey::expires_at.le(now.plus(7.days()).timestamp()))
        .filter(ApiKey::expiry_reminded_at.is_null())
        .get()
        .await?;

    if keys.is_empty() {
        return Ok(());
    }

    let sender = mail::sender().await?;
    let admins = User::query().filter(User::role.eq(Role::Admin)).get().await?;

    for mut key in keys {
        let recipients = match key.user_id {
            Some(owner_id) => User::find(owner_id).await?.into_iter().collect(),
            None => admins.clone(),
        };

        for recipient in &recipients {
            mailer::to(recipient)
                .queue(ApiKeyExpiring {
                    sender: sender.clone(),
                    name: key.name.clone(),
                    is_team: key.is_team(),
                    expires_at: key.expires_at.unwrap_or_default(),
                })
                .await?;
        }

        update!(key {
            expiry_reminded_at: now.timestamp()
        })
        .await?;
        logs::record(Event::ApiKeyExpiring)
            .by_system()
            .on(&key)
            .with("expires_at", key.expires_at)
            .await?;
    }

    Ok(())
}
