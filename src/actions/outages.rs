//! What a large outage looks like from above: how far it reaches, and what the monitors in it have in common.

use std::collections::HashMap;

use laravel::db;
use laravel::str::Uuid;
use serde::Serialize;

use crate::actions::maintenance::Maintenance;
use crate::actions::services::Overview;
use crate::actions::status_pages::{self, Overall};
use crate::models::{DisplayStatus, Monitor, MonitorEnvironment, MonitorGroup, StatusPage, Tag};

const MOST_SHARED: usize = 3;
/// How many times as often monitors with a trait must be down as those without it, to be worth a mention.
const OVER_REPRESENTED: usize = 2;

#[derive(Debug, Serialize)]
pub struct Outage {
    pub down: usize,
    /// Groups with a monitor that is down.
    pub groups: usize,
    /// Published status pages that show an outage.
    pub status_pages: usize,
    pub shared: Vec<Shared>,
}

/// Something most of the monitors that are down have in common, and the others mostly do not. Not a cause: it only
/// tells where to look first.
#[derive(Debug, Serialize)]
pub struct Shared {
    pub kind: TraitKind,
    pub id: Uuid,
    pub name: String,
    pub down: usize,
    pub total: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TraitKind {
    Tag,
    Environment,
    Group,
    Service,
}

type Trait = (TraitKind, Uuid);

#[derive(Clone, Copy, Default)]
struct Tally {
    down: usize,
    /// Neither paused nor under maintenance, so it could have been seen going down.
    watched: usize,
    total: usize,
}

/// The outage these monitors are in, each given with how it stands.
pub async fn summary(
    monitors: &[Monitor],
    statuses: &[DisplayStatus],
    services: &Overview,
    maintenance: &Maintenance,
) -> laravel::Result<Outage> {
    let mut traits: HashMap<Uuid, Vec<Trait>> = HashMap::new();
    for (monitor_id, tag_id) in worn_tags().await? {
        traits.entry(monitor_id).or_default().push((TraitKind::Tag, tag_id));
    }
    for service in &services.services {
        for member in service.roles.iter().flat_map(|role| role.members.iter()) {
            let traits = traits.entry(member.monitor_id).or_default();

            // A monitor can play several roles in its service...
            if !traits.contains(&(TraitKind::Service, service.id)) {
                traits.push((TraitKind::Service, service.id));
            }
        }
    }

    let mut all = Tally::default();
    let mut tallies: HashMap<Trait, Tally> = HashMap::new();

    for (monitor, status) in monitors.iter().zip(statuses) {
        let group = monitor.group_id.map(|id| (TraitKind::Group, id));
        let environment = monitor.environment_id.map(|id| (TraitKind::Environment, id));
        let worn = traits.remove(&monitor.id).unwrap_or_default();

        all.count(*status);
        for key in worn.into_iter().chain(group).chain(environment) {
            tallies.entry(key).or_default().count(*status);
        }
    }

    let groups = tallies
        .iter()
        .filter(|((kind, _), tally)| *kind == TraitKind::Group && tally.down > 0)
        .count();
    let mut shared = Vec::new();

    for ((kind, id), tally) in most_telling(tallies, all) {
        if let Some(name) = name_of(kind, id, services).await? {
            shared.push(Shared {
                kind,
                id,
                name,
                down: tally.down,
                total: tally.total,
            });
        }
    }

    Ok(Outage {
        down: all.down,
        groups,
        status_pages: affected_pages(services, maintenance).await?.len(),
        shared,
    })
}

impl Tally {
    fn count(&mut self, status: DisplayStatus) {
        self.total += 1;
        self.watched += usize::from(!matches!(status, DisplayStatus::Paused | DisplayStatus::Maintenance));
        self.down += usize::from(status == DisplayStatus::Down);
    }

    /// How much more of the monitors with this trait is down than of the others, or `None` when that says little:
    /// fewer than half of all that is down has the trait, or the others are down nearly as often.
    fn excess(&self, all: &Tally) -> Option<f64> {
        let others = Tally {
            down: all.down - self.down,
            watched: all.watched - self.watched,
            total: all.total - self.total,
        };
        let is_over_represented =
            others.watched > 0 && self.down * others.watched >= OVER_REPRESENTED * others.down * self.watched;

        (self.down * 2 >= all.down && is_over_represented).then(|| self.share_down() - others.share_down())
    }

    fn share_down(&self) -> f64 {
        self.down as f64 / self.watched as f64
    }
}

fn most_telling(tallies: HashMap<Trait, Tally>, all: Tally) -> Vec<(Trait, Tally)> {
    let mut telling: Vec<(f64, Trait, Tally)> = tallies
        .into_iter()
        .filter(|(_, tally)| tally.down > 0)
        .filter_map(|(key, tally)| Some((tally.excess(&all)?, key, tally)))
        .collect();
    telling.sort_by(|(a, a_key, _), (b, b_key, _)| b.total_cmp(a).then(a_key.cmp(b_key)));
    telling.truncate(MOST_SHARED);

    telling.into_iter().map(|(_, key, tally)| (key, tally)).collect()
}

#[derive(db::FromRow)]
struct WornTag {
    monitor_id: Uuid,
    tag_id: Uuid,
}

async fn worn_tags() -> laravel::Result<Vec<(Uuid, Uuid)>> {
    let rows = db::query!("SELECT monitor_id, tag_id FROM monitor_tag")
        .select_as::<WornTag>()
        .await?;

    Ok(rows.into_iter().map(|row| (row.monitor_id, row.tag_id)).collect())
}

async fn name_of(kind: TraitKind, id: Uuid, services: &Overview) -> laravel::Result<Option<String>> {
    Ok(match kind {
        TraitKind::Tag => Tag::find(id).await?.map(|tag| tag.name),
        TraitKind::Environment => MonitorEnvironment::find(id).await?.map(|environment| environment.name),
        TraitKind::Group => MonitorGroup::find(id).await?.map(|group| group.name),
        TraitKind::Service => services.service(id).map(|service| service.name.clone()),
    })
}

/// The published status pages that show an outage.
pub async fn affected_pages(services: &Overview, maintenance: &Maintenance) -> laravel::Result<Vec<StatusPage>> {
    let pages = StatusPage::query()
        .with((StatusPage::monitors, StatusPage::services))
        .filter(StatusPage::published.eq(true))
        .get()
        .await?;
    let overalls = status_pages::overalls(&pages, &services.services, &services.links, maintenance);

    Ok(pages
        .into_iter()
        .zip(overalls)
        .filter(|(_, overall)| matches!(overall, Overall::PartialOutage | Overall::MajorOutage))
        .map(|(page, _)| page)
        .collect())
}
