//! Parting with a customer in two steps. The first pauses the monitors of a group and unpublishes its status pages, and
//! remembers what it changed so it can be taken back. The second deletes all that belongs to the group alone.

use laravel::cache;
use laravel::db::{self, col};
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::validation::invalid;

use crate::actions::group_holdings::Holdings;
use crate::actions::logs;
use crate::actions::{identity, monitor_selections, monitors, services, status_pages};
use crate::models::{
    GroupOffboarding, MaintenanceWindow, Monitor, MonitorGroup, NotificationChannel, Service, StatusPage,
};

/// What the first step did this time.
pub struct Started {
    pub monitors: Vec<Monitor>,
    pub pages: Vec<StatusPage>,
    /// The shared status pages that no longer show anything of the group.
    pub left: Vec<StatusPage>,
}

pub async fn of(group: &MonitorGroup) -> laravel::Result<Option<GroupOffboarding>> {
    GroupOffboarding::first_where(GroupOffboarding::group_id.eq(group.id)).await
}

/// Pauses the monitors and unpublishes the status pages that are about this group alone. Doing it again catches what
/// was switched on or added since.
pub async fn start(group: &MonitorGroup, seen: &str, leaves_shared_pages: bool) -> laravel::Result<Started> {
    db::transaction(async |_| {
        let holdings = Box::pin(held(group, seen)).await?;
        let mut left = Vec::new();

        if leaves_shared_pages {
            Box::pin(take_off_shared_pages(&holdings)).await?;
            left = holdings.pages.shared;
        }

        let paused = monitor_selections::pause(holdings.monitors).await?.changed;
        let mut unpublished = Vec::new();
        for mut page in holdings.pages.own {
            if page.published {
                publish(&mut page, false).await?;
                unpublished.push(page);
            }
        }
        remember(group, &paused, &unpublished).await?;

        Ok(Started {
            monitors: paused,
            pages: unpublished,
            left,
        })
    })
    .await
}

async fn remember(group: &MonitorGroup, paused: &[Monitor], unpublished: &[StatusPage]) -> laravel::Result<()> {
    let monitor_ids: Vec<Uuid> = paused.iter().map(|monitor| monitor.id).collect();
    let status_page_ids: Vec<Uuid> = unpublished.iter().map(|page| page.id).collect();

    match of(group).await? {
        Some(mut offboarding) => {
            update!(offboarding {
                monitor_ids: with(&offboarding.monitor_ids, &monitor_ids),
                status_page_ids: with(&offboarding.status_page_ids, &status_page_ids),
            })
            .await?;
        }
        None => {
            create!(GroupOffboarding {
                group_id: group.id,
                monitor_ids,
                status_page_ids,
                started_by: logs::actor_name(),
            })
            .await?;
        }
    }

    Ok(())
}

fn with(known: &[Uuid], more: &[Uuid]) -> Vec<Uuid> {
    let new = more.iter().filter(|id| !known.contains(id));

    known.iter().chain(new).copied().collect()
}

/// Puts back what the first step changed and nothing else. Says how many monitors and status pages that were.
pub async fn take_back(group: &MonitorGroup) -> laravel::Result<(usize, usize)> {
    db::transaction(async |_| {
        let offboarding = of(group).await?.ok_or_else(|| laravel::abort(404))?;
        identity::hold_all::<Monitor>(&offboarding.monitor_ids).await?;

        // Resuming one that is being deleted would keep it, and someone chose to delete it...
        let ids = Monitor::query()
            .filter(Monitor::id.is_in(&*offboarding.monitor_ids))
            .filter(Monitor::paused.eq(true) & Monitor::deleting.eq(false))
            .pluck(Monitor::id)
            .await?;
        monitors::resume(&ids).await?;

        identity::hold_all::<StatusPage>(&offboarding.status_page_ids).await?;
        let pages = StatusPage::query()
            .filter(StatusPage::id.is_in(&*offboarding.status_page_ids) & StatusPage::published.eq(false))
            .get()
            .await?;
        let published = pages.len();
        for mut page in pages {
            publish(&mut page, true).await?;
        }
        offboarding.delete().await?;

        Ok((ids.len(), published))
    })
    .await
}

/// Deletes the group and all that is about it alone. Says whether the monitors are gone already; many are deleted by the
/// worker. What is shared only loses the monitors of this group.
pub async fn finish(group: MonitorGroup, seen: &str) -> laravel::Result<(Holdings, bool)> {
    db::transaction(async |_| {
        if of(&group).await?.is_none() {
            invalid!(offboarding => "Pause the monitors of this group first.");
        }

        let holdings = Box::pin(held(&group, seen)).await?;

        if holdings.is_running() {
            invalid!(offboarding => "Something of this group was switched on again. Pause it first.");
        }

        Box::pin(take_off_shared_pages(&holdings)).await?;
        for page in &holdings.pages.own {
            Box::pin(status_pages::delete(page.clone())).await?;
        }
        for service in &holdings.services.own {
            Box::pin(services::delete(service.clone())).await?;
        }
        delete_all(&holdings).await?;
        let is_done = Box::pin(monitor_selections::delete(&holdings.monitors)).await?;
        group.delete().await?;
        status_pages::forget_all().await?;

        Ok((holdings, is_done))
    })
    .await
}

async fn delete_all(holdings: &Holdings) -> laravel::Result<()> {
    let windows: Vec<Uuid> = holdings.windows.own.iter().map(|window| window.id).collect();
    MaintenanceWindow::query()
        .filter(MaintenanceWindow::id.is_in(windows))
        .delete()
        .await?;
    let channels: Vec<Uuid> = holdings.channels.own.iter().map(|channel| channel.id).collect();
    NotificationChannel::query()
        .filter(NotificationChannel::id.is_in(channels))
        .delete()
        .await?;

    Ok(())
}

/// What the group has, which nobody else can change until this transaction ends. Refused when it is not what whoever
/// asks for this saw.
async fn held(group: &MonitorGroup, seen: &str) -> laravel::Result<Holdings> {
    let before = Box::pin(Holdings::of(group)).await?;
    identity::hold_all::<Monitor>(&before.monitor_ids()).await?;
    let services: Vec<Uuid> = before.services.own.iter().map(|service| service.id).collect();
    identity::hold_all::<Service>(&services).await?;
    let pages = before.pages.own.iter().chain(&before.pages.shared);
    identity::hold_all::<StatusPage>(&pages.map(|page| page.id).collect::<Vec<_>>()).await?;
    identity::hold::<MonitorGroup>(group.id).await?;

    let holdings = Box::pin(Holdings::of(group)).await?;

    if holdings.fingerprint() != seen {
        invalid!(offboarding => "Nothing was changed. This group has other things by now. Look them over and try again.");
    }

    Ok(holdings)
}

/// Takes the monitors and services of the group off the status pages that show more than this group.
async fn take_off_shared_pages(holdings: &Holdings) -> laravel::Result<()> {
    let pages: Vec<Uuid> = holdings.pages.shared.iter().map(|page| page.id).collect();
    let services: Vec<Uuid> = holdings.services.own.iter().map(|service| service.id).collect();

    db::table("monitor_status_page")
        .filter(col("status_page_id").is_in(&pages) & col("monitor_id").is_in(holdings.monitor_ids()))
        .delete()
        .await?;
    db::table("page_services")
        .filter(col("status_page_id").is_in(&pages) & col("service_id").is_in(services))
        .delete()
        .await?;

    for page in &holdings.pages.shared {
        cache::forget(&page.cache_key()).await?;
    }

    Ok(())
}

async fn publish(page: &mut StatusPage, published: bool) -> laravel::Result<()> {
    update!(page { published }).await?;
    cache::forget(&page.cache_key()).await?;

    Ok(())
}
