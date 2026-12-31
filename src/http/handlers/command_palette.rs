use std::cmp::Reverse;

use laravel::prelude::*;
use laravel::str::Uuid;
use serde::Serialize;

use crate::actions::maintenance::{self, Maintenance};
use crate::actions::services;
use crate::models::{
    DisplayStatus, Monitor, MonitorEnvironment, MonitorGroup, ProbeKind, ServiceStatus, StatusPage, Tag, User,
};

const MONITORS: usize = 8;
/// Of each other kind, so the monitors stay in sight.
const OTHERS: usize = 5;

#[laravel::query]
pub struct PaletteQuery {
    #[default]
    search: String,
}

#[derive(Default, Serialize)]
pub struct Results {
    monitors: Vec<PaletteMonitor>,
    /// How many monitors match, listed or not.
    monitors_total: usize,
    services: Vec<PaletteService>,
    /// Only admins can open these.
    status_pages: Vec<PaletteStatusPage>,
    groups: Vec<MonitorGroup>,
    environments: Vec<String>,
    tags: Vec<String>,
}

#[derive(Serialize)]
struct PaletteMonitor {
    id: Uuid,
    name: String,
    kind: ProbeKind,
    target: Option<String>,
    status: DisplayStatus,
    tags: Vec<String>,
    group: Option<String>,
    environment: Option<String>,
}

#[derive(Serialize)]
struct PaletteService {
    id: Uuid,
    name: String,
    status: ServiceStatus,
    group: Option<String>,
}

#[derive(Serialize)]
struct PaletteStatusPage {
    id: Uuid,
    name: String,
    slug: String,
    custom_domain: Option<String>,
    published: bool,
}

/// What the command palette finds for the words typed so far. Without any it lists the monitors that need attention
/// first.
pub async fn show(
    Authenticated(user): Authenticated<User>,
    Query(query): Query<PaletteQuery>,
) -> laravel::Result<Json<Results>> {
    let term = Term::new(&query.search);
    let maintenance = maintenance::current().await?;
    let mut monitors = monitors(&term, &maintenance).await?;
    let monitors_total = monitors.len();
    monitors.truncate(MONITORS);

    if term.words.is_empty() {
        return Ok(Json(Results {
            monitors,
            monitors_total,
            ..Results::default()
        }));
    }

    let groups = MonitorGroup::query().has(MonitorGroup::monitors).get().await?;
    let environments = MonitorEnvironment::query()
        .has(MonitorEnvironment::monitors)
        .pluck(MonitorEnvironment::name)
        .await?;
    let tags = Tag::query().has(Tag::monitors).pluck(Tag::name).await?;

    Ok(Json(Results {
        monitors,
        monitors_total,
        services: services(&term, &maintenance).await?,
        status_pages: match user.is_admin() {
            true => status_pages(&term).await?,
            false => Vec::new(),
        },
        groups: term.best(groups, |group| &group.name),
        environments: term.best(environments, |name| name),
        tags: term.best(tags, |name| name),
    }))
}

/// What someone typed. Something matches when every word is somewhere in it, in any order.
struct Term {
    text: String,
    words: Vec<String>,
}

impl Term {
    fn new(search: &str) -> Self {
        let text = search.trim().to_lowercase();
        let words = text.split_whitespace().map(str::to_owned).collect();

        Self { text, words }
    }

    fn matches<'a>(&self, texts: impl IntoIterator<Item = &'a str>) -> bool {
        let all = texts.into_iter().collect::<Vec<_>>().join(" ").to_lowercase();

        self.words.iter().all(|word| all.contains(word))
    }

    /// Sorts a name that starts with the term before one that has it further on, and that before a match elsewhere.
    fn rank(&self, name: &str) -> (u8, String) {
        let name = name.to_lowercase();
        let rank = match name.find(&self.text) {
            Some(0) => 0,
            Some(_) => 1,
            None => 2,
        };

        (rank, name)
    }

    fn best<T>(&self, items: Vec<T>, name_of: impl Fn(&T) -> &String) -> Vec<T> {
        let mut items: Vec<T> = items
            .into_iter()
            .filter(|item| self.matches([name_of(item).as_str()]))
            .collect();
        items.sort_by_cached_key(|item| self.rank(name_of(item)));
        items.truncate(OTHERS);

        items
    }
}

// Addresses are encrypted at rest, so the database cannot search them...
async fn monitors(term: &Term, maintenance: &Maintenance) -> laravel::Result<Vec<PaletteMonitor>> {
    let mut monitors: Vec<PaletteMonitor> = Monitor::query()
        .with((Monitor::tags, Monitor::group, Monitor::environment))
        .order_by(Monitor::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|monitor| PaletteMonitor {
            id: monitor.id,
            target: monitor.probe.target(),
            kind: monitor.probe.kind(),
            status: monitor.display_status(maintenance.covers(monitor.id)),
            tags: monitor.tags.iter().map(|tag| tag.name.clone()).collect(),
            group: monitor.group.as_ref().map(|group| group.name.clone()),
            environment: monitor.environment.as_ref().map(|environment| environment.name.clone()),
            name: monitor.name,
        })
        .filter(|monitor| term.matches(monitor.texts()))
        .collect();

    if term.words.is_empty() {
        monitors.sort_by_cached_key(|monitor| (Reverse(monitor.status), monitor.name.to_lowercase()));
    } else {
        monitors.sort_by_cached_key(|monitor| term.rank(&monitor.name));
    }

    Ok(monitors)
}

impl PaletteMonitor {
    fn texts(&self) -> impl Iterator<Item = &str> {
        [
            Some(&self.name),
            self.target.as_ref(),
            self.group.as_ref(),
            self.environment.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(&self.tags)
        .map(String::as_str)
    }
}

async fn services(term: &Term, maintenance: &Maintenance) -> laravel::Result<Vec<PaletteService>> {
    let overview = services::overview(maintenance).await?;
    let mut services: Vec<PaletteService> = overview
        .services
        .iter()
        .map(|service| PaletteService {
            id: service.id,
            name: service.name.clone(),
            status: overview.reading(service.id).status,
            group: service.group.as_ref().map(|group| group.name.clone()),
        })
        .filter(|service| term.matches([service.name.as_str(), service.group.as_deref().unwrap_or_default()]))
        .collect();
    services.sort_by_cached_key(|service| term.rank(&service.name));
    services.truncate(OTHERS);

    Ok(services)
}

async fn status_pages(term: &Term) -> laravel::Result<Vec<PaletteStatusPage>> {
    let mut pages: Vec<PaletteStatusPage> = StatusPage::query()
        .get()
        .await?
        .into_iter()
        .map(|page| PaletteStatusPage {
            id: page.id,
            name: page.name,
            slug: page.slug,
            custom_domain: page.custom_domain,
            published: page.published,
        })
        .filter(|page| {
            term.matches([
                page.name.as_str(),
                page.slug.as_str(),
                page.custom_domain.as_deref().unwrap_or_default(),
            ])
        })
        .collect();
    pages.sort_by_cached_key(|page| term.rank(&page.name));
    pages.truncate(OTHERS);

    Ok(pages)
}
