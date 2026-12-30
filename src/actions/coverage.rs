//! Which monitors a maintenance window covers: all of them, those chosen one by one, and those its selector matches.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::db::{self, Condition, col};
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::names;
use crate::models::{Label, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, Selector, Service, Tag};

/// The most names one field of a selector takes.
const MOST: usize = 100;

/// The monitors a window covers right now.
#[derive(Clone, Debug)]
pub enum Coverage {
    All,
    Only(HashSet<Uuid>),
}

impl Coverage {
    pub fn covers(&self, monitor_id: Uuid) -> bool {
        match self {
            Coverage::All => true,
            Coverage::Only(ids) => ids.contains(&monitor_id),
        }
    }

    pub async fn count(&self) -> laravel::Result<usize> {
        Ok(match self {
            Coverage::All => usize::try_from(Monitor::query().count().await?)?,
            Coverage::Only(ids) => ids.len(),
        })
    }
}

/// What a person or API client wants covered. Apart from `all_monitors`, the parts add up.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub all_monitors: bool,
    pub monitor_ids: Vec<Uuid>,
    pub selector: Option<Selector>,
}

impl Selection {
    /// How many monitors this covers now.
    pub async fn count(&self) -> laravel::Result<usize> {
        if self.all_monitors {
            return Coverage::All.count().await;
        }

        let mut ids: HashSet<Uuid> = Monitor::query()
            .filter(Monitor::id.is_in(&self.monitor_ids))
            .pluck(Monitor::id)
            .await?
            .into_iter()
            .collect();

        if let Some(selector) = &self.selector {
            ids.extend(matched(selector, &labels(None).await?));
        }

        Ok(ids.len())
    }

    /// Refuses work that starts now over a selector that matches nothing: whoever starts it believes their monitors are
    /// quiet, and hears otherwise from the alerts.
    pub async fn ensure_not_empty(&self) -> laravel::Result<()> {
        if self.selector.is_some() && self.count().await? == 0 {
            invalid!(selector => "No monitor matches the selector now, so there is nothing to start maintenance on.");
        }

        Ok(())
    }
}

/// What a selector goes by of one monitor.
struct Labels {
    group_id: Option<Uuid>,
    environment_id: Option<Uuid>,
    tag_ids: Vec<Uuid>,
    service_ids: Vec<Uuid>,
}

fn matches(selector: &Selector, monitor: &Labels) -> bool {
    let has = |wanted: &Option<Vec<Label>>, ids: &[Uuid]| {
        wanted
            .as_ref()
            .is_none_or(|wanted| wanted.iter().any(|label| ids.contains(&label.id)))
    };

    !selector.is_blank()
        && has(&selector.tags, &monitor.tag_ids)
        && has(&selector.groups, monitor.group_id.as_slice())
        && has(&selector.environments, monitor.environment_id.as_slice())
        && has(&selector.services, &monitor.service_ids)
}

fn matched(selector: &Selector, monitors: &HashMap<Uuid, Labels>) -> impl Iterator<Item = Uuid> {
    monitors
        .iter()
        .filter(|(_, labels)| matches(selector, labels))
        .map(|(id, _)| *id)
}

/// The labels of these monitors, or of every one.
async fn labels(among: Option<&[Uuid]>) -> laravel::Result<HashMap<Uuid, Labels>> {
    let among = |column: &str| -> Option<Condition> { among.map(|ids| col(column).is_in(ids)) };

    let mut labels: HashMap<Uuid, Labels> = db::table("monitors")
        .filter(among("id"))
        .select(["id", "group_id", "environment_id"])
        .get::<(Uuid, Option<Uuid>, Option<Uuid>)>()
        .await?
        .into_iter()
        .map(|(id, group_id, environment_id)| {
            let labels = Labels {
                group_id,
                environment_id,
                tag_ids: Vec::new(),
                service_ids: Vec::new(),
            };

            (id, labels)
        })
        .collect();

    let tags = db::table("monitor_tag")
        .filter(among("monitor_id"))
        .select(["monitor_id", "tag_id"])
        .get::<(Uuid, Uuid)>()
        .await?;
    let services = db::table("service_role_members as member")
        .join(
            "service_roles as role",
            col("role.id").eq(col("member.service_role_id")),
        )
        .filter(among("member.monitor_id"))
        .select(["member.monitor_id", "role.service_id"])
        .get::<(Uuid, Uuid)>()
        .await?;

    for (monitor_id, tag_id) in tags {
        if let Some(labels) = labels.get_mut(&monitor_id) {
            labels.tag_ids.push(tag_id);
        }
    }

    for (monitor_id, service_id) in services {
        if let Some(labels) = labels.get_mut(&monitor_id) {
            labels.service_ids.push(service_id);
        }
    }

    Ok(labels)
}

/// What each of these windows covers now, by the id of the window. Asked about only some monitors it reads no more than
/// theirs, which is what every single check does. However many windows there are, it takes the same few queries.
pub async fn of(windows: &[MaintenanceWindow], among: Option<&[Uuid]>) -> laravel::Result<HashMap<Uuid, Coverage>> {
    let chosen: Vec<Uuid> = windows
        .iter()
        .filter(|window| !window.all_monitors)
        .map(|window| window.id)
        .collect();
    let mut listed: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();

    if !chosen.is_empty() {
        let rows = db::table("maintenance_window_monitor")
            .filter(col("maintenance_window_id").is_in(&chosen))
            .filter(among.map(|ids| col("monitor_id").is_in(ids)))
            .select(["maintenance_window_id", "monitor_id"])
            .get::<(Uuid, Uuid)>()
            .await?;

        for (window_id, monitor_id) in rows {
            listed.entry(window_id).or_default().insert(monitor_id);
        }
    }

    let labels = match windows.iter().any(|window| window.selector.is_some()) {
        true => labels(among).await?,
        false => HashMap::new(),
    };

    Ok(windows
        .iter()
        .map(|window| {
            if window.all_monitors {
                return (window.id, Coverage::All);
            }

            let mut ids = listed.remove(&window.id).unwrap_or_default();
            ids.extend(window.selector.iter().flat_map(|selector| matched(selector, &labels)));

            (window.id, Coverage::Only(ids))
        })
        .collect())
}

pub async fn of_one(window: &MaintenanceWindow) -> laravel::Result<Coverage> {
    let mut coverage = of(std::slice::from_ref(window), None).await?;

    Ok(coverage
        .remove(&window.id)
        .unwrap_or_else(|| Coverage::Only(HashSet::new())))
}

/// A selector as a person or API client writes it: by field, the names to match.
pub type Choices = BTreeMap<String, Option<Vec<String>>>;

/// Looks up what a selector names. Nothing is made for a name that does not exist: it would match no monitor, and the
/// one who mistyped it would find out from the alerts.
pub async fn resolve(choices: &Choices) -> laravel::Result<Option<Selector>> {
    let mut selector = Selector::default();

    for (field, chosen) in choices {
        let Some(chosen) = chosen else {
            continue;
        };
        let refuse = |message: String| -> laravel::Result<()> { invalid!(format!("selector.{field}") => message) };

        // An empty list is a script whose variable was empty. Taken as no condition it would cover too much.
        if chosen.is_empty() {
            refuse(format!("Name at least one, or leave {field} out."))?;
        }

        if chosen.len() > MOST {
            refuse(format!("Name at most {MOST}."))?;
        }

        let known = known(field).await?;
        let mut labels: Vec<Label> = Vec::new();
        let mut missing: Vec<&str> = Vec::new();

        for choice in chosen {
            match find(&known, choice) {
                Some(label) if labels.iter().any(|other| other.id == label.id) => {}
                Some(label) => labels.push(label),
                None => missing.push(choice),
            }
        }

        if !missing.is_empty() {
            refuse(format!("These {field} do not exist: {}.", missing.join(", ")))?;
        }

        match field.as_str() {
            "tags" => selector.tags = Some(labels),
            "groups" => selector.groups = Some(labels),
            "environments" => selector.environments = Some(labels),
            _ => selector.services = Some(labels),
        }
    }

    Ok((!selector.is_blank()).then_some(selector))
}

/// Something a selector can name. Only a service goes by its id or key instead of its name.
struct Known {
    label: Label,
    is_service: bool,
    key: Option<String>,
}

async fn known(field: &str) -> laravel::Result<Vec<Known>> {
    let named = |id: Uuid, name: String| Known {
        label: Label { id, name },
        is_service: false,
        key: None,
    };

    Ok(match field {
        "tags" => {
            let tags = Tag::query().order_by(Tag::id.asc()).get().await?;
            tags.into_iter().map(|tag| named(tag.id, tag.name)).collect()
        }
        "groups" => {
            let groups = MonitorGroup::query().order_by(MonitorGroup::id.asc()).get().await?;
            groups.into_iter().map(|group| named(group.id, group.name)).collect()
        }
        "environments" => {
            let environments = MonitorEnvironment::query()
                .order_by(MonitorEnvironment::id.asc())
                .get()
                .await?;
            environments
                .into_iter()
                .map(|environment| named(environment.id, environment.name))
                .collect()
        }
        _ => {
            let services = Service::query().order_by(Service::name.asc()).get().await?;
            services
                .into_iter()
                .map(|service| Known {
                    label: Label {
                        id: service.id,
                        name: service.name,
                    },
                    is_service: true,
                    key: service.key,
                })
                .collect()
        }
    })
}

fn find(known: &[Known], choice: &str) -> Option<Label> {
    let id: Option<Uuid> = choice.parse().ok();
    let service = known.iter().filter(|known| known.is_service);
    let by_id = service.clone().find(|known| Some(known.label.id) == id);
    let by_key = service.clone().find(|known| known.key.as_deref() == Some(choice));
    let by_name = || {
        let named = known.iter().filter(|known| !known.is_service).collect();

        names::find(named, choice, |known: &&Known| &known.label.name)
    };

    by_id.or(by_key).or_else(by_name).map(|known| known.label.clone())
}

/// The ids of the monitors with these keys.
pub async fn monitors_with(keys: &[String]) -> laravel::Result<Vec<Uuid>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }

    let ids: HashMap<Option<String>, Uuid> = Monitor::query()
        .filter(Monitor::key.is_in(keys))
        .get()
        .await?
        .into_iter()
        .map(|monitor| (monitor.key, monitor.id))
        .collect();
    let missing: Vec<&str> = keys
        .iter()
        .filter(|key| !ids.contains_key(&Some((*key).clone())))
        .map(String::as_str)
        .collect();

    if !missing.is_empty() {
        invalid!(monitor_keys => format!("No monitors have these keys: {}.", missing.join(", ")));
    }

    Ok(ids.into_values().collect())
}

/// A label as it is called now, or as it was called when someone chose it if it is gone.
#[derive(Clone, Debug, Serialize)]
pub struct Named {
    pub id: Uuid,
    pub name: String,
    pub is_deleted: bool,
}

/// A selector with the present names of what it goes by.
#[derive(Clone, Debug, Serialize)]
pub struct Described {
    pub tags: Option<Vec<Named>>,
    pub groups: Option<Vec<Named>>,
    pub environments: Option<Vec<Named>>,
    pub services: Option<Vec<Named>>,
}

/// The selectors of these windows, by the id of the window.
pub async fn describe(windows: &[MaintenanceWindow]) -> laravel::Result<HashMap<Uuid, Described>> {
    let mut names: HashMap<Uuid, String> = HashMap::new();

    // Ids are unique over all tables, so what they are called fits in one map.
    for table in ["tags", "monitor_groups", "monitor_environments", "services"] {
        let ids: Vec<Uuid> = windows
            .iter()
            .filter_map(|window| window.selector.as_ref())
            .flat_map(|selector| match table {
                "tags" => &selector.tags,
                "monitor_groups" => &selector.groups,
                "monitor_environments" => &selector.environments,
                _ => &selector.services,
            })
            .flatten()
            .map(|label| label.id)
            .collect();

        if !ids.is_empty() {
            let rows = db::table(table)
                .filter(col("id").is_in(&ids))
                .select(["id", "name"])
                .get::<(Uuid, String)>()
                .await?;
            names.extend(rows);
        }
    }

    let now = |labels: &Option<Vec<Label>>| -> Option<Vec<Named>> {
        let named = labels.as_ref()?.iter().map(|label| Named {
            id: label.id,
            name: names.get(&label.id).unwrap_or(&label.name).clone(),
            is_deleted: !names.contains_key(&label.id),
        });

        Some(named.collect())
    };

    Ok(windows
        .iter()
        .filter_map(|window| {
            let selector = window.selector.as_ref()?;
            let described = Described {
                tags: now(&selector.tags),
                groups: now(&selector.groups),
                environments: now(&selector.environments),
                services: now(&selector.services),
            };

            Some((window.id, described))
        })
        .collect())
}
