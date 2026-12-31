//! Parting with a customer in two steps. The first pauses the monitors of a group and unpublishes its status pages, and
//! remembers what it changed so it can be taken back. The second deletes all that belongs to the group alone.

use std::collections::HashSet;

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
        lock(group.id).await?;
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
    let known: Vec<Uuid> = of(group).await?.iter().map(|offboarding| offboarding.id).collect();
    identity::hold_all::<GroupOffboarding>(&known).await?;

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

/// For whoever switches monitors on again: they are no longer off because of an offboarding, so what happens to them
/// next is not for one to undo.
pub async fn forget_monitors(ids: &[Uuid]) -> laravel::Result<()> {
    forget(ids, &[]).await
}

/// The same for status pages that are published again.
pub async fn forget_pages(ids: &[Uuid]) -> laravel::Result<()> {
    forget(&[], ids).await
}

async fn forget(monitor_ids: &[Uuid], page_ids: &[Uuid]) -> laravel::Result<()> {
    let monitor_ids: HashSet<&Uuid> = monitor_ids.iter().collect();
    let page_ids: HashSet<&Uuid> = page_ids.iter().collect();
    let has_any = |offboarding: &GroupOffboarding| {
        offboarding.monitor_ids.iter().any(|id| monitor_ids.contains(id))
            || offboarding.status_page_ids.iter().any(|id| page_ids.contains(id))
    };
    let touched: Vec<Uuid> = GroupOffboarding::query()
        .get()
        .await?
        .iter()
        .filter(|offboarding| has_any(offboarding))
        .map(|offboarding| offboarding.id)
        .collect();

    if touched.is_empty() {
        return Ok(());
    }

    db::transaction(async |_| {
        identity::hold_all::<GroupOffboarding>(&touched).await?;

        for mut offboarding in GroupOffboarding::find_many(touched).await? {
            update!(offboarding {
                monitor_ids: without(&offboarding.monitor_ids, &monitor_ids),
                status_page_ids: without(&offboarding.status_page_ids, &page_ids),
            })
            .await?;
            let off = SwitchedOff::by(&offboarding).await?;

            // With nothing left to take back the offboarding is over...
            if off.monitors.is_empty() && off.pages.is_empty() {
                offboarding.delete().await?;
            }
        }

        Ok(())
    })
    .await
}

fn without(known: &[Uuid], gone: &HashSet<&Uuid>) -> Vec<Uuid> {
    known.iter().filter(|id| !gone.contains(id)).copied().collect()
}

/// What is still off because of this offboarding.
pub struct SwitchedOff {
    pub monitors: Vec<Monitor>,
    pub pages: Vec<StatusPage>,
}

impl SwitchedOff {
    pub async fn by(offboarding: &GroupOffboarding) -> laravel::Result<Self> {
        Ok(Self {
            // Resuming one that is being deleted would keep it, and someone chose to delete it...
            monitors: Monitor::query()
                .filter(Monitor::id.is_in(&*offboarding.monitor_ids))
                .filter(Monitor::paused.eq(true) & Monitor::deleting.eq(false))
                .order_by(Monitor::name.asc())
                .get()
                .await?,
            pages: StatusPage::query()
                .filter(StatusPage::id.is_in(&*offboarding.status_page_ids) & StatusPage::published.eq(false))
                .order_by(StatusPage::name.asc())
                .get()
                .await?,
        })
    }

    /// Only what is no longer of the group alone, such as a monitor that moved to another group.
    pub fn outside(mut self, holdings: &Holdings) -> Self {
        let monitors: HashSet<Uuid> = holdings.monitor_ids().into_iter().collect();
        let pages: HashSet<Uuid> = holdings.pages.own.iter().map(|page| page.id).collect();
        self.monitors.retain(|monitor| !monitors.contains(&monitor.id));
        self.pages.retain(|page| !pages.contains(&page.id));

        self
    }

    async fn restore(self) -> laravel::Result<(usize, usize)> {
        let counts = (self.monitors.len(), self.pages.len());
        let ids: Vec<Uuid> = self.monitors.iter().map(|monitor| monitor.id).collect();
        Box::pin(monitors::resume(&ids)).await?;

        for mut page in self.pages {
            publish(&mut page, true).await?;
        }

        Ok(counts)
    }
}

/// Lets one person at a time offboard the group, take that back or delete the group. It is not the row of the group:
/// saving a page or monitor waits for whoever changes a name, who may be waiting for that row. So this comes first, then
/// the monitors, services, status pages, channels and maintenance, then the group, and what was changed last.
pub async fn lock(group_id: Uuid) -> laravel::Result<()> {
    let name = format!("offboarding:{group_id}");
    db::query!("SELECT pg_advisory_xact_lock(hashtextextended({name}, 0))::text")
        .select()
        .await?;

    Ok(())
}

/// Puts back what the first step changed and nothing else. Says how many monitors and status pages that were.
pub async fn take_back(group: &MonitorGroup) -> laravel::Result<(usize, usize)> {
    db::transaction(async |_| {
        lock(group.id).await?;
        let known = of(group).await?.ok_or_else(|| laravel::abort(404))?;
        identity::hold_all::<Monitor>(&known.monitor_ids).await?;
        identity::hold_all::<StatusPage>(&known.status_page_ids).await?;

        // Someone may have switched one on before it was held...
        let offboarding = of(group).await?.ok_or_else(|| laravel::abort(404))?;
        let restored = Box::pin(SwitchedOff::by(&offboarding).await?.restore()).await?;
        GroupOffboarding::query()
            .filter(GroupOffboarding::group_id.eq(group.id))
            .delete()
            .await?;

        Ok(restored)
    })
    .await
}

/// Deletes the group and all that is about it alone. Says whether the monitors are gone already; many are deleted by the
/// worker. What is shared only loses the monitors of this group, and what left the group since the first step is
/// switched on again: nobody could take that back once the group is gone.
pub async fn finish(group: MonitorGroup, seen: &str) -> laravel::Result<(Holdings, bool)> {
    db::transaction(async |_| {
        lock(group.id).await?;
        let holdings = Box::pin(held(&group, seen)).await?;
        let Some(offboarding) = of(&group).await? else {
            invalid!(offboarding => "Pause the monitors of this group first.");
        };

        if holdings.is_running() {
            invalid!(offboarding => "Something of this group was switched on again. Pause it first.");
        }

        let left = SwitchedOff::by(&offboarding).await?.outside(&holdings);
        Box::pin(left.restore()).await?;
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
    // Also what left the group since the first step, as that may be switched on again...
    let (monitors, pages) = match of(group).await? {
        Some(offboarding) => (offboarding.monitor_ids.to_vec(), offboarding.status_page_ids.to_vec()),
        None => Default::default(),
    };
    identity::hold_all::<Monitor>(&[before.monitor_ids(), monitors].concat()).await?;
    let services: Vec<Uuid> = before.services.own.iter().map(|service| service.id).collect();
    identity::hold_all::<Service>(&services).await?;
    let here = before.pages.own.iter().chain(&before.pages.shared).map(|page| page.id);
    identity::hold_all::<StatusPage>(&here.chain(pages).collect::<Vec<_>>()).await?;
    // Nobody else may start to use these, or they would lose them without a word...
    let channels: Vec<Uuid> = before.channels.own.iter().map(|channel| channel.id).collect();
    identity::hold_all_alone::<NotificationChannel>(&channels).await?;
    let windows: Vec<Uuid> = before.windows.own.iter().map(|window| window.id).collect();
    identity::hold_all_alone::<MaintenanceWindow>(&windows).await?;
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
    update!(page {
        published,
        pruned_at: None
    })
    .await?;
    cache::forget(&page.cache_key()).await?;

    Ok(())
}
