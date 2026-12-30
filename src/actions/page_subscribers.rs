//! Visitors who want the news of a status page by email. They sign up without an account, so an address counts only
//! once its reader confirmed it, and no answer ever says whether an address is known.

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::actions::mail_settings;
use crate::jobs::SendSubscriptionConfirmation;
use crate::models::{PageSubscriber, StatusPage};

/// How long someone has to confirm before their address is forgotten.
pub const HOURS_TO_CONFIRM: i64 = 48;

/// Whether visitors can subscribe right now. Without mail that arrives nobody could confirm.
pub async fn are_welcome(page: &StatusPage) -> laravel::Result<bool> {
    Ok(page.published && page.subscriptions_enabled && mail_settings::is_configured().await?)
}

/// Notes the address and lets a job find out whether it needs an email, so a known address takes the same work, and
/// the same time, as a new one.
pub async fn subscribe(page: &StatusPage, email: &str) -> laravel::Result<()> {
    let (id, page_id, token, now) = (
        laravel::str::uuid7(),
        page.id,
        PageSubscriber::new_token(),
        laravel::now().timestamp(),
    );

    db::query!(
        "INSERT INTO page_subscribers (id, status_page_id, email, token, created_at, updated_at)
         VALUES ({id}, {page_id}, {email}, {token}, {now}, {now})
         ON CONFLICT (status_page_id, email) DO NOTHING"
    )
    .insert()
    .await?;

    let subscriber = PageSubscriber::query()
        .filter(PageSubscriber::status_page_id.eq(page.id) & PageSubscriber::email.eq(email))
        .first_or_fail()
        .await?;

    SendSubscriptionConfirmation {
        subscriber_id: subscriber.id,
        reference: laravel::str::uuid7(),
    }
    .dispatch()
    .await?;

    Ok(())
}

/// Takes the right to send a confirmation, which an address gets at most once an hour and only while it is
/// unconfirmed. Whoever does not get it sends nothing.
pub async fn claim_confirmation(subscriber_id: Uuid) -> laravel::Result<bool> {
    let now = laravel::now();
    let claimed = update!(
        PageSubscriber::query()
            .filter(PageSubscriber::id.eq(subscriber_id) & PageSubscriber::confirmed_at.is_null())
            .filter(
                PageSubscriber::confirmation_sent_at.is_null()
                    | PageSubscriber::confirmation_sent_at.le(now.clone().minus(1.hour()).timestamp())
            ) {
            confirmation_sent_at: Some(now.timestamp()),
        }
    )
    .await?;

    Ok(claimed > 0)
}

/// Gives the right back when the email did not leave, so the next attempt can have it.
pub async fn release_confirmation(subscriber_id: Uuid) -> laravel::Result<()> {
    update!(PageSubscriber::query().filter(PageSubscriber::id.eq(subscriber_id)) {
        confirmation_sent_at: None::<laravel::time::Timestamp>,
    })
    .await?;

    Ok(())
}

/// The subscriber a link in an email belongs to.
pub async fn holding(page: &StatusPage, token: &str) -> laravel::Result<Option<PageSubscriber>> {
    PageSubscriber::query()
        .filter(PageSubscriber::status_page_id.eq(page.id) & PageSubscriber::token.eq(token))
        .first()
        .await
}

pub async fn confirm(mut subscriber: PageSubscriber) -> laravel::Result<()> {
    if subscriber.confirmed_at.is_none() {
        update!(subscriber {
            confirmed_at: Some(laravel::now().timestamp())
        })
        .await?;
    }

    Ok(())
}

pub async fn count(page: &StatusPage) -> laravel::Result<u64> {
    PageSubscriber::query()
        .filter(PageSubscriber::status_page_id.eq(page.id) & PageSubscriber::confirmed_at.is_not_null())
        .count()
        .await
}

/// Forgets the addresses nobody confirmed in time.
pub async fn prune() -> laravel::Result<()> {
    let cutoff = laravel::now().minus(HOURS_TO_CONFIRM.hours()).timestamp();

    db::query!(
        "DELETE FROM page_subscribers
         WHERE confirmed_at IS NULL AND coalesce(confirmation_sent_at, created_at) < {cutoff}"
    )
    .delete()
    .await?;

    Ok(())
}
