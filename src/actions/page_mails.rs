//! Email to everyone who subscribed to a status page. A mailing is written down with one delivery per subscriber,
//! and the deliveries are queued a few at a time on a queue of their own, so thousands of them never stand in the way
//! of a check or an alert.

use std::collections::HashMap;

use laravel::db::{self, values};
use laravel::mail;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::actions::logs::{self, Event};
use crate::actions::page_services::PageServices;
use crate::actions::{installation, mail_settings, maintenance, page_outages, page_subscribers, status_pages};
use crate::config::subscribers::Subscribers;
use crate::jobs::SendPageMail;
use crate::mail::{PageNews, page_sender};
use crate::models::{
    Announcement, Incident, IncidentMessage, PageMail, PageMailDelivery, PageMailKind, PageMailNames, PageMailStatus,
    PageSubscriber, StatusPage,
};

const LOCK: i64 = 0x7061_6765_6d61;
/// News that could not be sent for this long is old, and no longer worth an email.
const STALE_HOURS: i64 = 24;
/// A job that has not come by after this long is lost, and takes no more than this many retries by then.
const LOST_AFTER_MINUTES: i64 = 60;
/// Longer than any retry takes, so whatever waits longer has no worker looking after it.
const STUCK_AFTER_MINUTES: i64 = 15;
/// Mailings are kept this many days, for the list on the subscribers page.
const KEPT_DAYS: i64 = 30;

pub struct News {
    pub kind: PageMailKind,
    pub subject: String,
    pub body: Option<String>,
    /// The monitors and services it names.
    pub names: Option<PageMailNames>,
    pub announcement_id: Option<Uuid>,
    pub incident_message_id: Option<Uuid>,
}

/// Tells subscribers what an announcement says. One that is resolved is not on the page, so it is not sent.
pub async fn announce(page: &StatusPage, announcement: &Announcement) -> laravel::Result<()> {
    if announcement.resolved_at.is_some() {
        return Ok(());
    }

    send(
        page,
        News {
            kind: PageMailKind::Announcement,
            subject: announcement.title.clone(),
            body: announcement.body.clone(),
            names: None,
            announcement_id: Some(announcement.id),
            incident_message_id: None,
        },
    )
    .await
}

/// Tells the subscribers of every page that shows this update what it says, under the name each page gives the
/// service.
pub async fn tell_update(incident: &Incident, update: &IncidentMessage) -> laravel::Result<()> {
    let Some(service_id) = incident
        .service_id
        .filter(|_| update.is_public && incident.resolved_at.is_none())
    else {
        return Ok(());
    };

    for page in StatusPage::query().order_by(StatusPage::id.asc()).get().await? {
        let Some(name) = PageServices::of(&page).await?.name_of(service_id) else {
            continue;
        };

        send(
            &page,
            News {
                kind: PageMailKind::Update,
                subject: format!("Update about {name}"),
                body: Some(update.body.clone()),
                names: Some(PageMailNames(vec![name])),
                announcement_id: None,
                incident_message_id: Some(update.id),
            },
        )
        .await?;
    }

    Ok(())
}

/// Writes the mailing down for everyone who is subscribed now, and sends the first of it.
pub async fn send(page: &StatusPage, news: News) -> laravel::Result<()> {
    if record(page, news).await? {
        send_recorded().await;
    }

    Ok(())
}

/// Sends the first of what is written down. The scheduler sends it when this does not.
pub async fn send_recorded() {
    if let Err(error) = dispatch_due().await {
        laravel::report(error);
    }
}

/// How many people an email about each of these pages reaches, for the pages that can send any.
pub async fn readers(page_ids: &[Uuid]) -> laravel::Result<HashMap<Uuid, i64>> {
    if page_ids.is_empty() || !mail_settings::is_configured().await? {
        return Ok(HashMap::new());
    }

    let readers = db::query!(
        "SELECT status_page_id, count(*) FROM page_subscribers
         JOIN status_pages ON status_pages.id = status_page_id
         WHERE status_page_id IN ({...page_ids}) AND confirmed_at IS NOT NULL
           AND published AND subscriptions_enabled
         GROUP BY status_page_id"
    )
    .select_as::<(Uuid, i64)>()
    .await?;

    Ok(readers.into_iter().collect())
}

/// Writes down a mailing for each of these announcements, all in a few statements, and gives how many emails that
/// makes. Whoever follows several of the pages gets one for each, as each page is on its own to its readers. They leave
/// with `send_recorded`.
pub async fn record_all(announcements: &[Announcement]) -> laravel::Result<i64> {
    let open: Vec<&Announcement> = announcements.iter().filter(|it| it.resolved_at.is_none()).collect();
    let page_ids: Vec<Uuid> = open.iter().map(|announcement| announcement.status_page_id).collect();
    let readers = readers(&page_ids).await?;
    let now = laravel::now().timestamp();
    let mut mail_ids: Vec<Uuid> = Vec::new();
    let mut mailings = Vec::new();

    for announcement in open {
        let Some(count) = readers.get(&announcement.status_page_id) else {
            continue;
        };
        let id = laravel::str::uuid7();

        mail_ids.push(id);
        mailings.push(values! {
            id: id,
            status_page_id: announcement.status_page_id,
            kind: PageMailKind::Announcement,
            subject: announcement.title.clone(),
            body: announcement.body.clone(),
            announcement_id: announcement.id,
            recipients: i32::try_from(*count)?,
            created_at: now,
        });
    }

    if mailings.is_empty() {
        return Ok(0);
    }

    db::table("page_mails").insert(mailings).await?;
    db::query!(
        "INSERT INTO page_mail_deliveries (id, page_mail_id, page_subscriber_id, status, created_at)
         SELECT gen_random_uuid(), page_mails.id, page_subscribers.id, 'waiting', {now} FROM page_mails
         JOIN page_subscribers ON page_subscribers.status_page_id = page_mails.status_page_id
         WHERE page_mails.id IN ({...mail_ids}) AND confirmed_at IS NOT NULL"
    )
    .insert()
    .await?;

    Ok(readers.values().sum())
}

/// Whether there was anyone to write it down for.
pub async fn record(page: &StatusPage, news: News) -> laravel::Result<bool> {
    if !page_subscribers::are_welcome(page).await? {
        return Ok(false);
    }

    let mailing = db::transaction(async |_| {
        let mut mailing = create!(PageMail {
            status_page_id: page.id,
            kind: news.kind,
            subject: news.subject.clone(),
            body: news.body.clone(),
            names: news.names.clone(),
            announcement_id: news.announcement_id,
            incident_message_id: news.incident_message_id,
            recipients: 0,
            created_at: laravel::now(),
        })
        .await?;
        let (mail_id, page_id, now) = (mailing.id, page.id, mailing.created_at);

        let recipients = db::query!(
            "INSERT INTO page_mail_deliveries (id, page_mail_id, page_subscriber_id, status, created_at)
             SELECT gen_random_uuid(), {mail_id}, id, 'waiting', {now} FROM page_subscribers
             WHERE status_page_id = {page_id} AND confirmed_at IS NOT NULL"
        )
        .insert()
        .await?
        .rows_affected();

        if recipients == 0 {
            mailing.delete().await?;
            return Ok(None);
        }
        update!(mailing {
            recipients: i32::try_from(recipients)?
        })
        .await?;

        Ok(Some(mailing))
    })
    .await?;

    let Some(mailing) = mailing else {
        return Ok(false);
    };
    logs::record(Event::SubscriberMailSent)
        .by_system()
        .on(page)
        .with("kind", mailing.kind)
        .with("count", mailing.recipients)
        .await?;

    Ok(true)
}

/// Queues what may leave this minute, spread over it. It runs every minute and right after something was written
/// down.
pub async fn dispatch_due() -> laravel::Result<()> {
    if !installation::is_active().await? {
        return Ok(());
    }

    let per_minute = laravel::config().section::<Subscribers>().mails_per_minute.max(1);
    let taken = db::transaction(async |_| {
        let lock = LOCK;
        db::query!("SELECT pg_advisory_xact_lock({lock})::text")
            .select()
            .await?;
        tidy().await?;

        // Just under a minute, or what the scheduler queued a minute ago would sometimes still count.
        let last_minute = ago(55.seconds());
        let counts = db::query!(
            "SELECT count(*) FILTER (WHERE queued_at > {last_minute}) AS recent,
                    count(*) FILTER (WHERE status = 'queued') AS queued
             FROM page_mail_deliveries WHERE queued_at IS NOT NULL"
        )
        .select()
        .await?;
        let (recent, queued): (i64, i64) = match counts.first() {
            Some(counts) => (counts.try_get("recent")?, counts.try_get("queued")?),
            None => (0, 0),
        };
        // With no worker taking them, no more than a minute's worth ever piles up on the queue.
        let room = per_minute - recent.max(queued);
        if room <= 0 {
            return Ok(Vec::new());
        }

        let due = PageMailDelivery::query()
            .filter(PageMailDelivery::status.eq(PageMailStatus::Waiting))
            .order_by(PageMailDelivery::created_at.asc())
            .order_by(PageMailDelivery::id.asc())
            .limit(room.unsigned_abs())
            .get()
            .await?;
        let ids: Vec<Uuid> = due.iter().map(|delivery| delivery.id).collect();
        update!(PageMailDelivery::query().filter(PageMailDelivery::id.is_in(ids.clone())) {
            status: PageMailStatus::Queued,
            queued_at: Some(laravel::now().timestamp()),
        })
        .await?;

        Ok(ids)
    })
    .await?;

    for (index, delivery_id) in taken.iter().enumerate() {
        let wait = i64::try_from(index)? * 60 / per_minute;

        SendPageMail {
            delivery_id: *delivery_id,
        }
        .dispatch()
        .delay(wait.seconds())
        .await?;
    }

    Ok(())
}

/// Puts back what got lost on the way, and gives up on what is too old.
async fn tidy() -> laravel::Result<()> {
    let (lost, stale) = (ago(LOST_AFTER_MINUTES.minutes()), ago(STALE_HOURS.hours()));

    // Its job stopped half way. Whether the email left is unknown, and twice is worse than not at all.
    db::query!("UPDATE page_mail_deliveries SET status = 'failed' WHERE status = 'sending' AND queued_at < {lost}")
        .update()
        .await?;
    db::query!(
        "UPDATE page_mail_deliveries SET status = 'skipped'
         WHERE status IN ('waiting', 'queued') AND created_at < {stale}"
    )
    .update()
    .await?;
    db::query!("UPDATE page_mail_deliveries SET status = 'waiting' WHERE status = 'queued' AND queued_at < {lost}")
        .update()
        .await?;

    Ok(())
}

/// Sends one delivery. Only the job that turns it from queued into sending sends it, however often it runs.
pub async fn deliver(delivery_id: Uuid) -> laravel::Result<()> {
    let claimed = update!(
        PageMailDelivery::query()
            .filter(PageMailDelivery::id.eq(delivery_id) & PageMailDelivery::status.eq(PageMailStatus::Queued)) {
            status: PageMailStatus::Sending,
        }
    )
    .await?;
    if claimed == 0 {
        return Ok(());
    }

    let Some((email, news)) = letter(delivery_id).await? else {
        return mark(delivery_id, PageMailStatus::Skipped).await;
    };

    if let Err(error) = mail::to(email.as_str()).send(news).await {
        // It did not leave, so the next attempt may have it.
        mark(delivery_id, PageMailStatus::Queued).await?;

        return Err(error);
    }

    // It is out: failing the job over its record would only send it a second time.
    if let Err(error) = mark(delivery_id, PageMailStatus::Sent).await {
        laravel::report(error);
    }

    Ok(())
}

pub async fn mark(delivery_id: Uuid, status: PageMailStatus) -> laravel::Result<()> {
    update!(PageMailDelivery::query().filter(PageMailDelivery::id.eq(delivery_id)) { status }).await?;

    Ok(())
}

/// Who gets the email and what is in it, unless there is no reason to send it any more.
async fn letter(delivery_id: Uuid) -> laravel::Result<Option<(String, PageNews)>> {
    let delivery = PageMailDelivery::find_or_fail(delivery_id).await?;
    let mailing = PageMail::find_or_fail(delivery.page_mail_id).await?;
    let page = StatusPage::find_or_fail(mailing.status_page_id).await?;
    let subscriber = match delivery.page_subscriber_id {
        Some(id) => PageSubscriber::find(id).await?,
        None => None,
    };
    let Some(subscriber) = subscriber else {
        return Ok(None);
    };

    if !page_subscribers::are_welcome(&page).await? {
        return Ok(None);
    }
    let kind = mailing.kind;
    let Some((subject, body)) = still_shown(&page, mailing).await? else {
        return Ok(None);
    };

    let news = PageNews {
        sender: page_sender(&page).await?,
        delivery_id,
        kind,
        page: page.name.clone(),
        page_url: page.address(),
        subject,
        body,
        unsubscribe_url: format!("{}/cancellation", page.subscription_url(&subscriber.token)),
    };

    Ok(Some((subscriber.email, news)))
}

/// The subject and text, as long as the page still shows them. An announcement that was corrected while its email
/// waited goes out corrected.
async fn still_shown(page: &StatusPage, mailing: PageMail) -> laravel::Result<Option<(String, Option<String>)>> {
    let is_shown = match mailing.kind {
        PageMailKind::Announcement => {
            let announcement = match mailing.announcement_id {
                Some(id) => Announcement::find(id).await?,
                None => None,
            };

            return Ok(announcement
                .filter(|announcement| announcement.resolved_at.is_none())
                .map(|announcement| (announcement.title, announcement.body)));
        }
        PageMailKind::Update => match mailing.incident_message_id {
            Some(id) => is_public(id).await?,
            None => false,
        },
        PageMailKind::Outage | PageMailKind::Recovery => page.outage_mails_enabled,
    };

    let is_shown = is_shown && still_named(page, mailing.names.as_ref()).await?;

    Ok(is_shown.then_some((mailing.subject, mailing.body)))
}

/// Updates leave the page together with their incident.
async fn is_public(update_id: Uuid) -> laravel::Result<bool> {
    let Some(update) = IncidentMessage::find(update_id).await? else {
        return Ok(false);
    };

    Ok(update.is_public && Incident::find_or_fail(update.incident_id).await?.resolved_at.is_none())
}

/// Whether the page still shows everything the mailing names, under those names.
async fn still_named(page: &StatusPage, names: Option<&PageMailNames>) -> laravel::Result<bool> {
    let Some(PageMailNames(names)) = names else {
        return Ok(true);
    };
    let shown = status_pages::shown(page, &maintenance::current().await?).await?;

    Ok(names.iter().all(|name| shown.iter().any(|shown| shown.name == *name)))
}

/// How many people an update about each service reaches when it is emailed, for the services where that is anyone.
pub async fn reach_of_services() -> laravel::Result<HashMap<Uuid, i64>> {
    if !crate::actions::mail_settings::is_configured().await? {
        return Ok(HashMap::new());
    }

    let rows = db::query!(
        "SELECT page_services.service_id, count(DISTINCT page_subscribers.id) AS reach
         FROM page_services
         JOIN status_pages ON status_pages.id = page_services.status_page_id
         JOIN page_subscribers ON page_subscribers.status_page_id = status_pages.id
         WHERE status_pages.published AND status_pages.subscriptions_enabled
           AND page_subscribers.confirmed_at IS NOT NULL
         GROUP BY page_services.service_id"
    )
    .select()
    .await?;

    rows.iter()
        .map(|row| Ok((row.try_get("service_id")?, row.try_get("reach")?)))
        .collect()
}

pub async fn reach_of(service_id: Uuid) -> laravel::Result<i64> {
    Ok(reach_of_services().await?.get(&service_id).copied().unwrap_or_default())
}

/// A mailing with how it went.
#[derive(Serialize)]
pub struct Sending {
    id: Uuid,
    kind: PageMailKind,
    subject: String,
    recipients: i32,
    sent: i64,
    failed: i64,
    waiting: i64,
    created_at: Timestamp,
}

pub async fn latest(page: &StatusPage) -> laravel::Result<Vec<Sending>> {
    let mailings = PageMail::query()
        .filter(PageMail::status_page_id.eq(page.id))
        .order_by(PageMail::created_at.desc())
        .order_by(PageMail::id.desc())
        .limit(20)
        .get()
        .await?;
    let page_id = page.id;
    let rows = db::query!(
        "SELECT page_mail_id,
                count(*) FILTER (WHERE status = 'sent') AS sent,
                count(*) FILTER (WHERE status = 'failed') AS failed,
                count(*) FILTER (WHERE status IN ('waiting', 'queued', 'sending')) AS waiting
         FROM page_mail_deliveries
         JOIN page_mails ON page_mails.id = page_mail_id AND page_mails.status_page_id = {page_id}
         GROUP BY page_mail_id"
    )
    .select()
    .await?;
    let mut counts: HashMap<Uuid, (i64, i64, i64)> = HashMap::new();
    for row in &rows {
        counts.insert(
            row.try_get("page_mail_id")?,
            (row.try_get("sent")?, row.try_get("failed")?, row.try_get("waiting")?),
        );
    }

    Ok(mailings
        .into_iter()
        .map(|mailing| {
            let (sent, failed, waiting) = counts.get(&mailing.id).copied().unwrap_or_default();

            Sending {
                id: mailing.id,
                kind: mailing.kind,
                subject: mailing.subject,
                recipients: mailing.recipients,
                sent,
                failed,
                waiting,
                created_at: mailing.created_at,
            }
        })
        .collect())
}

/// Whether email waits that a worker should have sent by now. The usual reason is a worker that was not told about
/// the `subscribers` queue.
pub async fn are_stuck() -> laravel::Result<bool> {
    if !installation::is_active().await? {
        return Ok(false);
    }

    let since = ago(STUCK_AFTER_MINUTES.minutes());
    let has_waiting = PageMailDelivery::query()
        .filter(PageMailDelivery::status.eq(PageMailStatus::Queued) & PageMailDelivery::queued_at.lt(since))
        .exists()
        .await?;

    Ok(has_waiting
        || PageSubscriber::query()
            .filter(PageSubscriber::confirmed_at.is_null() & PageSubscriber::confirmation_sent_at.is_null())
            .filter(PageSubscriber::created_at.lt(since))
            .exists()
            .await?)
}

pub async fn prune() -> laravel::Result<()> {
    let before = ago(KEPT_DAYS.days());
    PageMail::query()
        .filter(PageMail::created_at.lt(before))
        .delete()
        .await?;

    page_outages::prune(before).await
}

fn ago(span: laravel::time::Span) -> Timestamp {
    laravel::now().minus(span).timestamp()
}
