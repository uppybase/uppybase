use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::group_holdings;
use crate::actions::groups;
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::{self, Ahead};
use crate::actions::names;
use crate::actions::offboarding;
use crate::actions::services;
use crate::http::handlers::incidents::{self, Filters};
use crate::http::handlers::logs::is_about_group;
use crate::http::handlers::monitors::{recent_day, rows, statuses};
use crate::http::toast;
use crate::models::{DisplayStatus, GroupOffboarding, Incident, LogEntry, Monitor, MonitorGroup, User};

/// How much of each kind the page of a group shows, next to a link to all of it.
const SHOWN: usize = 8;

#[laravel::input]
#[validate(authenticated)]
pub struct GroupForm {
    #[validate(required, max_length(64))]
    name: String,
}

pub async fn index() -> laravel::Result<Page> {
    let groups = MonitorGroup::query()
        .with_count(MonitorGroup::monitors)
        .order_by(MonitorGroup::name.asc())
        .order_by(MonitorGroup::id.asc())
        .get()
        .await?;

    let paused = Monitor::query().filter(Monitor::paused.eq(true)).get().await?;
    let offboarding = GroupOffboarding::query().pluck(GroupOffboarding::group_id).await?;

    let groups: Vec<Value> = groups
        .iter()
        .map(|group| {
            json!({
                "id": group.id,
                "name": group.name,
                "monitors_count": group.monitors.count(),
                "paused_count": paused.iter().filter(|monitor| monitor.group_id == Some(group.id)).count(),
                "is_offboarding": offboarding.contains(&group.id),
            })
        })
        .collect();

    Ok(inertia::render("settings/Groups", props! { groups }))
}

/// All there is about one customer, project or product, for whoever has them on the phone.
pub async fn show(Authenticated(user): Authenticated<User>, monitor_group: MonitorGroup) -> laravel::Result<Page> {
    let group = monitor_group;
    let is_admin = user.is_admin();
    let monitors = Monitor::query()
        .with(Monitor::group)
        .filter(Monitor::group_id.eq(group.id))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;
    let maintenance = maintenance::current().await?;
    let statuses = statuses(&monitors, &maintenance);
    let status = |monitor: &Monitor| monitor.display_status(maintenance.covers(monitor.id));
    let down: Vec<Monitor> = monitors
        .iter()
        .filter(|monitor| status(monitor) == DisplayStatus::Down)
        .cloned()
        .collect();
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let created = monitors
        .iter()
        .map(|monitor| (monitor.id, monitor.created_at))
        .collect();

    Ok(inertia::render(
        "groups/Show",
        props! {
            group => &group,
            status => groups::status(monitors.iter().map(status)),
            statuses,
            down => what_is_down(down).await?,
            services => inertia::lazy({
                let (group_id, ids) = (group.id, ids.clone());
                async move || services_with(group_id, ids).await
            }),
            incidents => incidents(&group).await?,
            maintenance => inertia::lazy(async move || maintenance_over(ids).await),
            statusPages => inertia::lazy({
                let group = group.clone();
                async move || match is_admin {
                    true => status_pages(&group).await.map(Some),
                    false => Ok(None),
                }
            }),
            channels => inertia::lazy({
                let group = group.clone();
                let alert_all = monitors.iter().filter(|monitor| monitor.alert_all_channels).count();
                async move || channels(&group, alert_all).await
            }),
            activity => inertia::lazy({
                let group_id = group.id;
                async move || match is_admin {
                    true => activity(group_id).await.map(Some),
                    false => Ok(None),
                }
            }),
            offboarding => match is_admin {
                true => offboarding::of(&group).await?.map(|offboarding| json!({
                    "started_by": offboarding.started_by,
                    "created_at": offboarding.created_at,
                })),
                false => None,
            },
            monitors => inertia::lazy(async move || rows(monitors).await),
            history => inertia::defer(async move || recent_day(created).await),
        },
    ))
}

/// The monitors that are down, the latest first: that is most likely what someone calls about.
async fn what_is_down(mut monitors: Vec<Monitor>) -> laravel::Result<Value> {
    let total = monitors.len();
    monitors.sort_by_key(|monitor| std::cmp::Reverse(monitor.status_changed_at));
    monitors.truncate(SHOWN);
    let ids: Vec<Uuid> = monitors.iter().map(|monitor| monitor.id).collect();
    let open = Incident::query()
        .filter(Incident::monitor_id.is_in(ids) & Incident::resolved_at.is_null())
        .get()
        .await?;

    let monitors: Vec<Value> = monitors
        .iter()
        .map(|monitor| {
            let incident = open.iter().find(|incident| incident.monitor_id == Some(monitor.id));

            json!({
                "id": monitor.id,
                "name": monitor.name,
                "since": monitor.status_changed_at,
                "cause": incident.and_then(|incident| incident.cause.as_ref()),
                "incident_id": incident.map(|incident| incident.id),
            })
        })
        .collect();

    Ok(json!({ "total": total, "monitors": monitors }))
}

/// The services in the group and those one of its monitors plays a role in, most alarming first.
async fn services_with(group_id: Uuid, monitor_ids: Vec<Uuid>) -> laravel::Result<Vec<Value>> {
    let overview = services::overview(&maintenance::current().await?).await?;
    let mut services: Vec<_> = overview
        .services
        .iter()
        .filter(|service| {
            service.group_id == Some(group_id)
                || service
                    .roles
                    .iter()
                    .flat_map(|role| role.members.iter())
                    .any(|member| monitor_ids.contains(&member.monitor_id))
        })
        .map(|service| (overview.reading(service.id).status, service))
        .collect();
    services.sort_by_key(|(status, _)| std::cmp::Reverse(*status));

    Ok(services
        .into_iter()
        .map(|(status, service)| json!({ "id": service.id, "name": service.name, "status": status }))
        .collect())
}

/// What is open, and after that what was, both newest first.
async fn incidents(group: &MonitorGroup) -> laravel::Result<Value> {
    let open = Filters::of_group(group.clone(), true).listed().await?;
    let total_open = open.clone().count().await?;
    let mut listed = open.limit(SHOWN as u64).get().await?;
    let recent = Filters::of_group(group.clone(), false)
        .listed()
        .await?
        .filter(Incident::resolved_at.is_not_null())
        .limit((SHOWN - listed.len()) as u64)
        .get()
        .await?;
    listed.extend(recent);

    Ok(json!({
        "open": total_open,
        "latest": listed.iter().map(incidents::summary).collect::<Vec<_>>(),
    }))
}

async fn maintenance_over(monitor_ids: Vec<Uuid>) -> laravel::Result<Vec<Value>> {
    let now = laravel::now().timestamp();

    Ok(maintenance::ahead(None)
        .await?
        .iter()
        .filter_map(|Ahead { window, next, coverage }| {
            let covered = monitor_ids.iter().filter(|id| coverage.covers(**id)).count();

            (covered > 0).then(|| {
                json!({
                    "id": window.id,
                    "title": window.title,
                    "starts_at": next.starts_at,
                    "ends_at": next.ends_at,
                    "recurrence": window.recurrence,
                    "active": next.starts_at <= now,
                    "covered": covered,
                })
            })
        })
        .collect())
}

async fn status_pages(group: &MonitorGroup) -> laravel::Result<Vec<Value>> {
    let services = group_holdings::services_of(group).await?;
    let pages = group_holdings::pages_with(group, &services).await?;
    let mut pages: Vec<Value> = pages
        .own
        .iter()
        .map(|page| (page, false))
        .chain(pages.shared.iter().map(|page| (page, true)))
        .map(|(page, is_shared)| {
            json!({
                "id": page.id,
                "name": page.name,
                "address": page.address(),
                "published": page.published,
                "shared": is_shared,
            })
        })
        .collect();
    pages.sort_by_key(|page| page["name"].as_str().map(str::to_lowercase));

    Ok(pages)
}

async fn channels(group: &MonitorGroup, alert_all: usize) -> laravel::Result<Value> {
    let channels = group_holdings::channels_of(group).await?;
    let mut channels: Vec<_> = channels.own.into_iter().chain(channels.shared).collect();
    channels.sort_by_cached_key(|channel| channel.name.to_lowercase());

    Ok(json!({
        // Monitors that alert every channel, whatever is chosen for the others.
        "alert_all": alert_all,
        "chosen": channels
            .iter()
            .map(|channel| {
                json!({ "id": channel.id, "name": channel.name, "kind": channel.kind, "enabled": channel.enabled })
            })
            .collect::<Vec<_>>(),
    }))
}

async fn activity(group_id: Uuid) -> laravel::Result<Vec<LogEntry>> {
    LogEntry::query()
        .filter(is_about_group(group_id))
        .order_by(LogEntry::created_at.desc())
        .order_by(LogEntry::id.desc())
        .limit(SHOWN as u64)
        .get()
        .await
}

pub async fn store(Valid(form): Valid<GroupForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, None).await?;

        let group = create!(MonitorGroup { name }).await?;
        logs::record(Event::GroupCreated).on(&group).await?;

        toast::success("group_created", name)?;

        Ok(redirect!(index))
    })
    .await
}

pub async fn update(mut monitor_group: MonitorGroup, Valid(form): Valid<GroupForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        names::lock().await?;

        let name = form.name.trim();
        ensure_name_is_free(name, Some(monitor_group.id)).await?;

        update!(monitor_group { name }).await?;

        logs::record(Event::GroupUpdated).on(&monitor_group).await?;
        toast::success("group_updated", &monitor_group.name)?;

        Ok(redirect!(index))
    })
    .await
}

/// Its monitors keep running untouched; they only leave the group.
pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    let name = monitor_group.name.clone();

    if !groups::delete(monitor_group).await? {
        invalid!(group => groups::OFFBOARDING);
    }
    toast::success("group_deleted", &name)?;

    Ok(redirect!(index))
}

async fn ensure_name_is_free(name: &str, except: Option<Uuid>) -> laravel::Result<()> {
    if groups::named(name).await?.is_some_and(|group| Some(group.id) != except) {
        invalid!(name => "Another group already has this name.");
    }

    Ok(())
}
