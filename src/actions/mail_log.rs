//! Every email this installation hands to a provider, in one table whichever provider that is. The transport writes
//! here, so a new kind of email is logged without doing anything for it.

use laravel::cache;
use laravel::db;
use laravel::mail::{Address, Email, SentMessage};
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::{Uuid, uuid7};
use laravel::time::Timestamp;

use crate::actions::logs::{self, Event};
use crate::mail::Purpose;
use crate::models::{MailKind, MailMessage, MailProvider, MailStatus};
use crate::support::mail_verdict::Verdict;

/// Longer than anything keeps trying, so an email that still waits after this has nobody looking after it.
const LOST_AFTER_HOURS: i64 = 2;

/// An email on its way out, as the log knows it.
pub struct Attempt {
    pub reference: Uuid,
    kind: MailKind,
    /// The record the email belongs to, which tries again when sending fails.
    owner: Option<Uuid>,
    provider: MailProvider,
}

impl Attempt {
    pub fn at(email: &Email, provider: MailProvider) -> laravel::Result<Self> {
        let purpose = email.option::<Purpose>()?;
        let owner = purpose.as_ref().and_then(|purpose| purpose.reference);

        Ok(Self {
            reference: match owner {
                Some(reference) => reference,
                None => email.id().parse().unwrap_or_else(|_| uuid7()),
            },
            // An email queued before the log existed says nothing about itself.
            kind: purpose.map_or(MailKind::AdminNotice, |purpose| purpose.kind),
            owner,
            provider,
        })
    }

    /// Nothing sends a test again, be it of the mail settings or of a channel.
    fn is_retried(&self) -> bool {
        match self.kind {
            MailKind::Test => false,
            MailKind::Alert => self.owner.is_some(),
            _ => true,
        }
    }

    /// Notes that the email is handed over now. Another attempt at the same email counts on the row it has.
    pub async fn begin(&self, email: &Email) -> laravel::Result<()> {
        let (id, kind, provider, now) = (self.reference, self.kind, self.provider, laravel::now().timestamp());
        let recipient = email.to().iter().map(Address::email).collect::<Vec<_>>().join(", ");
        let subject = email.subject();
        let alert_delivery_id = self.owner.filter(|_| kind == MailKind::Alert);
        let page_mail_delivery_id = self.owner.filter(|_| kind == MailKind::PageNews);

        // The records an email belongs to may be gone by now, which is no reason to lose the row.
        db::transaction(async |_| {
            db::query!(
                "INSERT INTO mail_messages (id, kind, provider, recipient, subject, status, attempts,
                                            alert_delivery_id, page_mail_delivery_id, created_at, last_attempt_at)
                 VALUES ({id}, {kind}, {provider}, {recipient}, {subject}, 'sending', 1,
                         (SELECT id FROM alert_deliveries WHERE id = {alert_delivery_id}),
                         (SELECT id FROM page_mail_deliveries WHERE id = {page_mail_delivery_id}),
                         {now}, {now})
                 ON CONFLICT (id) DO UPDATE SET
                     provider = excluded.provider,
                     subject = excluded.subject,
                     attempts = mail_messages.attempts + 1,
                     last_attempt_at = excluded.last_attempt_at,
                     status = CASE WHEN mail_messages.status IN ('retrying', 'failed', 'suppressed')
                                   THEN 'sending' ELSE mail_messages.status END"
            )
            .insert()
            .await
        })
        .await?;

        Ok(())
    }

    /// Notes what the provider answered. A webhook can be quicker than this and know more, and then stands.
    pub async fn finish(&self, result: &laravel::Result<SentMessage>) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let unaccepted = || {
            MailMessage::query()
                .filter(MailMessage::id.eq(self.reference) & MailMessage::status.is_in(MailStatus::UNACCEPTED))
        };

        let error = match result {
            Ok(sent) => {
                // An SMTP server answers with a greeting of its own choosing, which identifies nothing.
                let provider_id = sent
                    .id()
                    .filter(|_| self.provider != MailProvider::Smtp)
                    .map(str::to_owned);

                return db::transaction(async |_| {
                    update!(MailMessage::query().filter(MailMessage::id.eq(self.reference)) {
                        provider_id,
                        sent_at: Some(now),
                    })
                    .await?;
                    update!(unaccepted() {
                        status: MailStatus::Sent,
                        error: None::<String>,
                        failed_at: None::<Timestamp>,
                    })
                    .await?;

                    Ok(())
                })
                .await;
            }
            Err(error) => error,
        };

        let status = match Verdict::of(error) {
            Verdict::Temporary { .. } if self.is_retried() => MailStatus::Retrying,
            Verdict::Suppressed => MailStatus::Suppressed,
            _ => MailStatus::Failed,
        };
        let is_over = status != MailStatus::Retrying;

        let noted = db::transaction(async |_| {
            update!(unaccepted() {
                status,
                error: Some(error.to_string()),
                failed_at: is_over.then_some(now),
            })
            .await
        })
        .await?;
        if is_over && noted > 0 {
            tell(Event::MailFailed, self.kind, self.provider).await?;
        }

        Ok(())
    }
}

/// Closes an email nobody tries to send any more.
pub async fn give_up(reference: Uuid, reason: &str) -> laravel::Result<()> {
    let Some(message) = MailMessage::find(reference).await? else {
        return Ok(());
    };
    let waiting = [MailStatus::Sending, MailStatus::Retrying];
    let closed = update!(
        MailMessage::query().filter(MailMessage::id.eq(reference) & MailMessage::status.is_in(waiting)) {
            status: MailStatus::Failed,
            error: Some(reason.to_owned()),
            failed_at: Some(laravel::now().timestamp()),
        }
    )
    .await?;
    if closed > 0 {
        tell(Event::MailFailed, message.kind, message.provider).await?;
    }

    Ok(())
}

/// Puts an event about an email in the log, once an hour for each kind of email: a provider that is down fails every
/// one of them, and the mail log has the rest. Without the address, which must be able to disappear.
pub async fn tell(event: Event, kind: MailKind, provider: MailProvider) -> laravel::Result<()> {
    let key = format!("mail:told:{}:{kind:?}:{provider:?}", event.key());
    if matches!(cache::add(&key, true, 1.hours()).await, Ok(false)) {
        return Ok(());
    }

    logs::record(event)
        .by_system()
        .with("mail", kind)
        .with("provider", provider)
        .await
}

/// Closes what was lost on the way, such as when a worker stopped in the middle of an email.
pub async fn close_lost() -> laravel::Result<()> {
    let (now, before) = (laravel::now().timestamp(), ago(LOST_AFTER_HOURS.hours()));

    db::query!(
        "UPDATE mail_messages
         SET status = 'failed', failed_at = {now}, error = coalesce(error, 'It never became clear whether this left.')
         WHERE status IN ('sending', 'retrying') AND last_attempt_at < {before}"
    )
    .update()
    .await?;

    Ok(())
}

/// Takes the addresses of people who no longer follow any status page out of the log. An error goes with it, as it may
/// quote the address.
pub async fn forget_former_subscribers() -> laravel::Result<()> {
    db::query!(
        "UPDATE mail_messages SET recipient = NULL, error = NULL
         WHERE kind IN ('page_news', 'subscription_confirmation') AND recipient IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM page_subscribers WHERE lower(email) = lower(mail_messages.recipient))"
    )
    .update()
    .await?;

    Ok(())
}

pub async fn prune(days: i64) -> laravel::Result<()> {
    let before = ago(days.max(1).days());
    MailMessage::query()
        .filter(MailMessage::created_at.lt(before))
        .delete()
        .await?;

    forget_former_subscribers().await
}

fn ago(span: laravel::time::Span) -> Timestamp {
    laravel::now().minus(span).timestamp()
}
