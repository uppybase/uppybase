use std::collections::HashMap;

use laravel::db::{self, col};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::{Value, json};

use crate::actions::group_holdings::{self, Holdings, Split};
use crate::actions::logs::{self, Event};
use crate::actions::monitor_selections;
use crate::actions::offboarding::{self, SwitchedOff};
use crate::http::toast;
use crate::models::{MaintenanceWindow, MonitorGroup, NotificationChannel, Service, StatusPage};

#[laravel::input]
#[validate(authenticated)]
pub struct OffboardingForm {
    /// The fingerprint of what the group had when whoever asks for this looked.
    #[validate(required, max_length(64))]
    seen: String,
    /// Whether to take the monitors of the group off the status pages it shares with others.
    #[serde(default)]
    leave_shared_pages: bool,
}

/// What offboarding the group will do, before it does anything.
pub async fn show(monitor_group: MonitorGroup) -> laravel::Result<Page> {
    let group = monitor_group;
    let holdings = Box::pin(Holdings::of(&group)).await?;
    let shares = group_holdings::shares(&group).await?;
    let subscribers = subscribers(&holdings.pages.own).await?;
    let service = |service: &Service| {
        json!({
            "id": service.id,
            "name": service.name,
            "managed_by": service.managed_by,
            "monitors": shares.get(&service.id).copied().unwrap_or(0),
        })
    };
    let page = |page: &StatusPage| {
        json!({
            "id": page.id,
            "name": page.name,
            "managed_by": page.managed_by,
            "published": page.published,
            "subscribers": subscribers.get(&page.id).copied().unwrap_or(0),
        })
    };
    let window =
        |window: &MaintenanceWindow| json!({ "id": window.id, "name": window.title, "managed_by": window.managed_by });
    let channel = |channel: &NotificationChannel| json!({ "id": channel.id, "name": channel.name, "managed_by": channel.managed_by, "kind": channel.kind });

    let begun = match offboarding::of(&group).await? {
        Some(offboarding) => {
            let off = SwitchedOff::by(&offboarding).await?;
            let (monitors, pages) = (off.monitors.len(), off.pages.len());
            let outside = off.outside(&holdings);

            Some(json!({
                "started_by": offboarding.started_by,
                "created_at": offboarding.created_at,
                "monitors": monitors,
                "status_pages": pages,
                "outside": {
                    "monitors": outside.monitors.iter().map(|it| json!({ "id": it.id, "name": it.name })).collect::<Vec<_>>(),
                    "status_pages": outside.pages.iter().map(|it| json!({ "id": it.id, "name": it.name })).collect::<Vec<_>>(),
                },
            }))
        }
        None => None,
    };

    Ok(inertia::render(
        "groups/Offboarding",
        props! {
            seen => holdings.fingerprint(),
            monitors => json!({
                "total": holdings.monitors.len(),
                "running": holdings.monitors.iter().filter(|monitor| !monitor.paused).count(),
            }),
            services => listed(&holdings.services, service),
            statusPages => listed(&holdings.pages, page),
            maintenance => listed(&holdings.windows, window),
            channels => listed(&holdings.channels, channel),
            automations => holdings
                .automations
                .iter()
                .map(|flow| json!({ "id": flow.id, "name": flow.name }))
                .collect::<Vec<_>>(),
            kept => holdings.kept(),
            offboarding => begun,
            group,
        },
    ))
}

fn listed<T>(split: &Split<T>, describe: impl Fn(&T) -> Value) -> Value {
    json!({
        "own": split.own.iter().map(&describe).collect::<Vec<_>>(),
        "shared": split.shared.iter().map(&describe).collect::<Vec<_>>(),
    })
}

/// How many people hear from each of these pages.
async fn subscribers(pages: &[StatusPage]) -> laravel::Result<HashMap<Uuid, i64>> {
    let ids: Vec<Uuid> = pages.iter().map(|page| page.id).collect();

    let counts = db::table("page_subscribers")
        .filter(col("status_page_id").is_in(ids) & col("confirmed_at").is_not_null())
        .group_by(["status_page_id"])
        .select(("status_page_id", col("id").count()))
        .get::<(Uuid, i64)>()
        .await?;

    Ok(counts.into_iter().collect())
}

pub async fn store(monitor_group: MonitorGroup, Valid(form): Valid<OffboardingForm>) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        let started = Box::pin(offboarding::start(&monitor_group, &form.seen, form.leave_shared_pages)).await?;

        logs::record(Event::GroupOffboardingStarted)
            .on(&monitor_group)
            .with("count", started.monitors.len())
            .with("names", monitor_selections::names(&started.monitors))
            .with("status_pages", page_names(&started.pages))
            .with("shared_pages", page_names(&started.left))
            .await
    })
    .await?;
    toast::warning("group_offboarding_started", &monitor_group.name)?;

    Ok(Redirect::back())
}

pub async fn destroy(monitor_group: MonitorGroup) -> laravel::Result<Redirect> {
    db::transaction(async |_| {
        let (monitors, pages) = Box::pin(offboarding::take_back(&monitor_group)).await?;

        logs::record(Event::GroupOffboardingTakenBack)
            .on(&monitor_group)
            .with("count", monitors)
            .with("status_pages", pages)
            .await
    })
    .await?;
    toast::success("group_offboarding_taken_back", &monitor_group.name)?;

    Ok(Redirect::back())
}

fn page_names(pages: &[StatusPage]) -> Vec<&str> {
    pages.iter().take(20).map(|page| page.name.as_str()).collect()
}
