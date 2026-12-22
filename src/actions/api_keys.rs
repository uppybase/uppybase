use laravel::mail as mailer;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::installation;
use crate::actions::logs::{self, Event};
use crate::mail::{self, ApiKeyExpiring};
use crate::models::{ApiKey, Role, User};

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
