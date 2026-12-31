//! Outages as the subscribers of a status page hear of them. An automation says that something may be told; what is
//! told comes from what the page shows, so a hidden cause stays hidden. Recoveries are found by comparing, like
//! service incidents (ADR 0015), so an event that got lost leaves no outage open.

use std::collections::HashSet;

use laravel::db::{self, Builder, col};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::actions::maintenance::{self, Maintenance};
use crate::actions::page_mails::{self, News};
use crate::actions::status_pages::{self, Shown};
use crate::actions::{installation, page_subscribers};
use crate::automations::events::joined;
use crate::models::{PageMailKind, PageMailNames, PageOutage, PageOutageItem, Service, ServiceStatus, StatusPage};

/// How long the first thing that goes down waits for others, so they share an email.
const GATHER_MINUTES: i64 = 2;
/// How long everything has to work before subscribers hear that it does.
const STEADY_MINUTES: i64 = 5;
/// Longer lists of names do not fit in a subject.
const LONGEST_SUBJECT: usize = 100;

/// The pages that email outages by themselves.
pub async fn automatic_pages() -> laravel::Result<Vec<StatusPage>> {
    welcoming(StatusPage::query()).await
}

/// Those among these pages that email outages by themselves.
async fn welcoming(pages: Builder<StatusPage>) -> laravel::Result<Vec<StatusPage>> {
    let mut pages = pages
        .filter(StatusPage::outage_mails_enabled.eq(true))
        .order_by(StatusPage::id.asc())
        .get()
        .await?;

    let mut welcoming = Vec::new();
    for page in pages.drain(..) {
        if page_subscribers::are_welcome(&page).await? {
            welcoming.push(page);
        }
    }

    Ok(welcoming)
}

/// Notes on every page that emails outages which of these monitors and services it shows as down. Returns those pages.
/// Noting something twice changes nothing.
pub async fn open(subjects: &[Uuid]) -> laravel::Result<Vec<StatusPage>> {
    let mut noted = Vec::new();

    for page in covering(subjects).await? {
        let down: Vec<Shown> = status_pages::shown_among(&page, subjects)
            .await?
            .into_iter()
            .filter(|shown| shown.status == ServiceStatus::Down)
            .collect();

        if !down.is_empty() {
            note(&page, &down).await?;
            noted.push(page);
        }
    }

    Ok(noted)
}

/// The pages that would email about these, whether they are down or not.
pub async fn covering(subjects: &[Uuid]) -> laravel::Result<Vec<StatusPage>> {
    let mut ids: Vec<Uuid> = Vec::new();

    for (table, column) in [("monitor_status_page", "monitor_id"), ("page_services", "service_id")] {
        ids.extend(
            db::table(table)
                .filter(col(column).is_in(subjects))
                .pluck::<Uuid>("status_page_id")
                .await?,
        );
    }

    welcoming(StatusPage::query().filter(StatusPage::id.is_in(ids))).await
}

async fn note(page: &StatusPage, down: &[Shown]) -> laravel::Result<()> {
    db::transaction(async |_| {
        lock(page).await?;

        let outage = match open_outage(page).await? {
            Some(outage) => outage,
            None => {
                create!(PageOutage {
                    status_page_id: page.id,
                    started_at: laravel::now(),
                    resolved_at: None,
                })
                .await?
            }
        };
        let known: HashSet<Uuid> = outage
            .items()
            .get()
            .await?
            .iter()
            .filter_map(PageOutageItem::subject_id)
            .collect();

        for shown in down.iter().filter(|shown| !known.contains(&shown.id())) {
            create!(PageOutageItem {
                page_outage_id: outage.id,
                monitor_id: shown.monitor_id,
                service_id: shown.service_id,
                created_at: laravel::now(),
                told_at: None,
                resolved_at: None,
            })
            .await?;
        }

        Ok(())
    })
    .await
}

/// Compares every open outage with what its page shows by now, and writes the emails that are due. It runs every
/// minute.
pub async fn settle() -> laravel::Result<()> {
    if !installation::is_active().await? {
        return Ok(());
    }

    let open = PageOutage::query()
        .filter(PageOutage::resolved_at.is_null())
        .order_by(PageOutage::started_at.asc())
        .pluck(PageOutage::status_page_id)
        .await?;
    if open.is_empty() {
        return Ok(());
    }

    let maintenance = maintenance::current().await?;
    for page_id in open {
        // One page that fails does not keep the others waiting.
        if let Err(error) = db::transaction(async |_| settle_page(page_id, &maintenance).await).await {
            laravel::report(error);
        }
    }

    page_mails::dispatch_due().await
}

async fn settle_page(page_id: Uuid, maintenance: &Maintenance) -> laravel::Result<()> {
    let Some(page) = StatusPage::query()
        .filter(StatusPage::id.eq(page_id))
        .lock_for_update()
        .first()
        .await?
    else {
        return Ok(());
    };
    let Some(outage) = open_outage(&page).await? else {
        return Ok(());
    };

    // Nobody is emailed any more, so nobody is waiting to hear how it ends.
    if !page.outage_mails_enabled || !page_subscribers::are_welcome(&page).await? {
        return close(outage).await;
    }

    let shown = status_pages::shown(&page, maintenance).await?;
    let items = compare(&outage, &shown).await?;
    if items.is_empty() {
        return close(outage).await;
    }

    let now = laravel::now();
    let gathered = now.minus(GATHER_MINUTES.minutes()).timestamp();
    let steady = now.minus(STEADY_MINUTES.minutes()).timestamp();
    let untold: Vec<&(PageOutageItem, &Shown)> = items
        .iter()
        .filter(|(item, shown)| item.told_at.is_none() && shown.status == ServiceStatus::Down)
        .collect();

    if untold.iter().any(|(item, _)| item.created_at <= gathered) {
        let ids: Vec<Uuid> = untold.iter().map(|(item, _)| item.id).collect();
        update!(PageOutageItem::query().filter(PageOutageItem::id.is_in(ids)) {
            told_at: Some(now.timestamp()),
        })
        .await?;
        let names = names(untold.iter().map(|(_, shown)| *shown));

        return tell(&page, PageMailKind::Outage, names, None).await;
    }

    let is_over = items
        .iter()
        .all(|(item, _)| item.told_at.is_some() && item.resolved_at.is_some_and(|at| at <= steady));
    if is_over {
        let names = names(items.iter().map(|(_, shown)| *shown));
        let lasted = match names.as_slice() {
            [name] => lasted(&page, &outage, name).await?,
            _ => None,
        };
        close(outage).await?;

        return tell(&page, PageMailKind::Recovery, names, lasted).await;
    }

    Ok(())
}

/// Brings the items of an outage up to date with the page, and returns those that still matter. What was not told of
/// yet and is not down any more never has to be.
async fn compare<'a>(outage: &PageOutage, shown: &'a [Shown]) -> laravel::Result<Vec<(PageOutageItem, &'a Shown)>> {
    let mut items = Vec::new();

    for mut item in outage.items().order_by(PageOutageItem::created_at.asc()).get().await? {
        let shown = shown.iter().find(|shown| Some(shown.id()) == item.subject_id());
        let Some(shown) = shown else {
            // It left the page, and visitors with it.
            item.delete().await?;
            continue;
        };
        let is_told = item.told_at.is_some();

        match shown.status {
            // Left alone, which says nothing about whether it works.
            ServiceStatus::Paused | ServiceStatus::Maintenance | ServiceStatus::Pending => {}
            ServiceStatus::Down if !is_told && is_muted(&item).await? => {
                item.delete().await?;
                continue;
            }
            ServiceStatus::Down | ServiceStatus::Degraded if is_told => {
                update!(item {
                    resolved_at: None::<Timestamp>
                })
                .await?;
            }
            ServiceStatus::Down => {}
            ServiceStatus::Up | ServiceStatus::AtRisk if is_told => {
                if item.resolved_at.is_none() {
                    update!(item {
                        resolved_at: Some(laravel::now().timestamp())
                    })
                    .await?;
                }
            }
            ServiceStatus::Degraded | ServiceStatus::Up | ServiceStatus::AtRisk => {
                item.delete().await?;
                continue;
            }
        }

        items.push((item, shown));
    }

    Ok(items)
}

async fn is_muted(item: &PageOutageItem) -> laravel::Result<bool> {
    let Some(id) = item.service_id else {
        return Ok(false);
    };

    Ok(Service::find(id)
        .await?
        .is_some_and(|service| service.muted_at.is_some()))
}

/// How long this was down, from the incident the page lists. Left out when there is not exactly one: several short
/// ones do not add up to a time that visitors would recognise.
async fn lasted(page: &StatusPage, outage: &PageOutage, name: &str) -> laravel::Result<Option<String>> {
    let incidents = status_pages::incidents(page).await?;
    let mut ended = incidents
        .iter()
        .filter(|incident| incident.name == name)
        .filter_map(|incident| Some((incident.started_at, incident.resolved_at?)))
        .filter(|(_, resolved_at)| *resolved_at >= outage.started_at);

    Ok(match (ended.next(), ended.next()) {
        (Some((started_at, resolved_at)), None) => Some(in_words(resolved_at.as_second() - started_at.as_second())),
        _ => None,
    })
}

fn in_words(seconds: i64) -> String {
    let count = |number: i64, unit: &str| match number {
        1 => format!("1 {unit}"),
        _ => format!("{number} {unit}s"),
    };
    let minutes = (seconds / 60).max(1);

    match (minutes / 60, minutes % 60) {
        (0, minutes) => count(minutes, "minute"),
        (hours, 0) => count(hours, "hour"),
        (hours, minutes) => format!("{} and {}", count(hours, "hour"), count(minutes, "minute")),
    }
}

async fn tell(
    page: &StatusPage,
    kind: PageMailKind,
    names: Vec<String>,
    lasted: Option<String>,
) -> laravel::Result<()> {
    let list: Vec<&str> = names.iter().map(String::as_str).collect();
    let list_as_text = list
        .iter()
        .map(|name| format!("- {name}"))
        .collect::<Vec<_>>()
        .join("\n");
    let is_one = names.len() == 1;
    let subject = match (kind, is_one) {
        (PageMailKind::Recovery, true) => format!("{} works again", list[0]),
        (PageMailKind::Recovery, false) => "Everything works again".to_owned(),
        (_, true) => format!("{} is down", list[0]),
        (_, false) => {
            let all = format!("{} are down", joined(&list));

            match all.chars().count() <= LONGEST_SUBJECT {
                true => all,
                false => format!("{} parts are down", names.len()),
            }
        }
    };
    let body = match (kind, is_one) {
        (PageMailKind::Recovery, true) => lasted.map(|lasted| format!("It was down for {lasted}.")),
        (PageMailKind::Recovery, false) => Some(format!("These were down and work again:\n{list_as_text}")),
        (_, true) => Some("You get another email once it works again.".to_owned()),
        (_, false) => Some(format!(
            "These are down:\n{list_as_text}\n\nYou get another email once everything works again."
        )),
    };

    page_mails::record(
        page,
        News {
            kind,
            subject,
            body,
            names: Some(PageMailNames(names)),
            announcement_id: None,
            incident_message_id: None,
        },
    )
    .await?;

    Ok(())
}

/// A monitor and a service may go by the same name, which is one thing to a visitor.
fn names<'a>(shown: impl Iterator<Item = &'a Shown>) -> Vec<String> {
    let mut seen = HashSet::new();

    shown
        .filter(|shown| seen.insert(shown.name.as_str()))
        .map(|shown| shown.name.clone())
        .collect()
}

async fn open_outage(page: &StatusPage) -> laravel::Result<Option<PageOutage>> {
    PageOutage::query()
        .filter(PageOutage::status_page_id.eq(page.id) & PageOutage::resolved_at.is_null())
        .first()
        .await
}

async fn close(mut outage: PageOutage) -> laravel::Result<()> {
    update!(outage {
        resolved_at: Some(laravel::now().timestamp())
    })
    .await
}

/// Whoever holds it is the only one writing to the page's outage.
async fn lock(page: &StatusPage) -> laravel::Result<()> {
    StatusPage::query()
        .filter(StatusPage::id.eq(page.id))
        .lock_for_update()
        .first()
        .await?;

    Ok(())
}

/// Outages that are over are only kept as long as the emails about them.
pub async fn prune(before: Timestamp) -> laravel::Result<()> {
    PageOutage::query()
        .filter(PageOutage::resolved_at.lt(before))
        .delete()
        .await?;

    Ok(())
}
