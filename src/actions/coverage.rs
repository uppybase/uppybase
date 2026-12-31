//! Which monitors a maintenance window covers: all of them, those chosen one by one, and those its selector matches.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::db::{self, col};
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::names;
use crate::models::{Label, MaintenanceWindow, Monitor, MonitorEnvironment, MonitorGroup, Selector, Service, Tag};

/// The most names one field of a selector takes.
pub const MOST: usize = 100;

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
            ids.extend(matching(selector).await?);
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

/// The monitors this selector matches now.
pub async fn matching(selector: &Selector) -> laravel::Result<HashSet<Uuid>> {
    Ok(matched(selector, &carriers([selector], None).await?))
}

/// Which monitors carry a label, by the id of the label.
pub type Carriers = HashMap<Uuid, HashSet<Uuid>>;

pub fn matched(selector: &Selector, carriers: &Carriers) -> HashSet<Uuid> {
    selector
        .fields()
        .into_iter()
        .flatten()
        .map(|labels| -> HashSet<Uuid> {
            labels
                .iter()
                .filter_map(|label| carriers.get(&label.id))
                .flatten()
                .copied()
                .collect()
        })
        .reduce(|matched, others| &matched & &others)
        .unwrap_or_default()
}

/// The ids of the labels in these selectors: of tags, groups, environments and services.
fn label_ids<'a>(selectors: impl IntoIterator<Item = &'a Selector>) -> [Vec<Uuid>; 4] {
    let mut wanted: [Vec<Uuid>; 4] = Default::default();

    for selector in selectors {
        for (ids, field) in wanted.iter_mut().zip(selector.fields()) {
            ids.extend(field.iter().flatten().map(|label| label.id));
        }
    }

    wanted
}

/// Who carries the labels these selectors go by, asking only about some monitors if any are given. It reads nothing of
/// other labels, so what it costs depends on what the selectors match and not on how many monitors there are.
async fn carriers<'a>(
    selectors: impl IntoIterator<Item = &'a Selector>,
    among: Option<&[Uuid]>,
) -> laravel::Result<Carriers> {
    let [tags, groups, environments, services] = label_ids(selectors);
    let members = db::table("service_role_members").join(
        "service_roles",
        col("service_roles.id").eq(col("service_role_members.service_role_id")),
    );
    let sources = [
        (tags, db::table("monitor_tag"), "tag_id", "monitor_id"),
        (groups, db::table("monitors"), "group_id", "id"),
        (environments, db::table("monitors"), "environment_id", "id"),
        (services, members, "service_id", "monitor_id"),
    ];
    let mut carriers = Carriers::new();

    for (labels, source, label, monitor) in sources {
        if labels.is_empty() {
            continue;
        }

        let rows = source
            .filter(col(label).is_in(&labels))
            .filter(among.map(|ids| col(monitor).is_in(ids)))
            .select([label, monitor])
            .get::<(Uuid, Uuid)>()
            .await?;

        for (label_id, monitor_id) in rows {
            carriers.entry(label_id).or_default().insert(monitor_id);
        }
    }

    Ok(carriers)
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

    let carriers = carriers(windows.iter().filter_map(|window| window.selector.as_ref()), among).await?;

    Ok(windows
        .iter()
        .map(|window| {
            if window.all_monitors {
                return (window.id, Coverage::All);
            }

            let mut ids = listed.remove(&window.id).unwrap_or_default();
            ids.extend(window.selector.iter().flat_map(|selector| matched(selector, &carriers)));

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

/// A selector for the tags, groups and environments with these ids, leaving out any that does not exist.
pub async fn selecting(
    tags: Vec<Uuid>,
    groups: Vec<Uuid>,
    environments: Vec<Uuid>,
) -> laravel::Result<Option<Selector>> {
    let some = |labels: Vec<Label>| (!labels.is_empty()).then_some(labels);
    let tags = Tag::find_many(tags).await?;
    let groups = MonitorGroup::find_many(groups).await?;
    let environments = MonitorEnvironment::find_many(environments).await?;
    let selector = Selector {
        tags: some(
            tags.into_iter()
                .map(|it| Label {
                    id: it.id,
                    name: it.name,
                })
                .collect(),
        ),
        groups: some(
            groups
                .into_iter()
                .map(|it| Label {
                    id: it.id,
                    name: it.name,
                })
                .collect(),
        ),
        environments: some(
            environments
                .into_iter()
                .map(|it| Label {
                    id: it.id,
                    name: it.name,
                })
                .collect(),
        ),
        services: None,
    };

    Ok((!selector.is_blank()).then_some(selector))
}

/// The selectors of these windows, by the id of the window.
pub async fn describe(windows: &[MaintenanceWindow]) -> laravel::Result<HashMap<Uuid, Described>> {
    let selectors: HashMap<Uuid, &Selector> = windows
        .iter()
        .filter_map(|window| Some((window.id, window.selector.as_ref()?)))
        .collect();
    let names = present_names(selectors.values().copied()).await?;

    Ok(selectors
        .into_iter()
        .map(|(id, selector)| (id, described(selector, &names)))
        .collect())
}

pub async fn describe_selector(selector: &Selector) -> laravel::Result<Described> {
    Ok(described(selector, &present_names([selector]).await?))
}

/// What the labels in these selectors are called now, without those that are gone. Ids are unique over all tables, so
/// they fit in one map.
async fn present_names<'a>(
    selectors: impl IntoIterator<Item = &'a Selector>,
) -> laravel::Result<HashMap<Uuid, String>> {
    let mut names = HashMap::new();

    for (table, ids) in ["tags", "monitor_groups", "monitor_environments", "services"]
        .into_iter()
        .zip(label_ids(selectors))
    {
        if !ids.is_empty() {
            let rows = db::table(table)
                .filter(col("id").is_in(&ids))
                .select(["id", "name"])
                .get::<(Uuid, String)>()
                .await?;
            names.extend(rows);
        }
    }

    Ok(names)
}

fn described(selector: &Selector, names: &HashMap<Uuid, String>) -> Described {
    let now = |labels: &Option<Vec<Label>>| -> Option<Vec<Named>> {
        let named = labels.as_ref()?.iter().map(|label| Named {
            id: label.id,
            name: names.get(&label.id).unwrap_or(&label.name).clone(),
            is_deleted: !names.contains_key(&label.id),
        });

        Some(named.collect())
    };

    Described {
        tags: now(&selector.tags),
        groups: now(&selector.groups),
        environments: now(&selector.environments),
        services: now(&selector.services),
    }
}

/// The windows this could be a search for: by their title, by a label they follow, or by a monitor they cover, which is
/// found by its own name and that of its group. What an ended window covered through a selector is not known.
pub async fn search(term: &str) -> laravel::Result<Vec<Uuid>> {
    let mut found: Vec<Uuid> = db::query!(
        "WITH meant AS (
             SELECT monitors.id FROM monitors
             LEFT JOIN monitor_groups ON monitor_groups.id = monitors.group_id
             WHERE position(lower({term}) IN lower(monitors.name)) > 0
                OR position(lower({term}) IN lower(monitor_groups.name)) > 0
         ), labels AS (
             SELECT id, name FROM tags
             UNION ALL SELECT id, name FROM monitor_groups
             UNION ALL SELECT id, name FROM monitor_environments
             UNION ALL SELECT id, name FROM services
         )
         SELECT id FROM maintenance_windows
         WHERE position(lower({term}) IN lower(title)) > 0
            OR (all_monitors AND EXISTS (SELECT 1 FROM meant))
            OR id IN (
                SELECT maintenance_window_id FROM maintenance_window_monitor
                WHERE monitor_id IN (SELECT id FROM meant)
            )
            OR EXISTS (
                SELECT 1 FROM jsonb_path_query(selector, '$.*[*]') AS chosen
                LEFT JOIN labels ON labels.id::text = chosen->>'id'
                WHERE position(lower({term}) IN lower(coalesce(labels.name, chosen->>'name'))) > 0
            )"
    )
    .select_as::<Uuid>()
    .await?;

    let mut selecting = MaintenanceWindow::query()
        .filter(MaintenanceWindow::selector.is_not_null())
        .get()
        .await?;
    selecting.retain(|window| !window.is_past() && !found.contains(&window.id));

    if !selecting.is_empty() {
        let groups = MonitorGroup::query()
            .filter(MonitorGroup::name.contains(term))
            .pluck(MonitorGroup::id)
            .await?;
        let meant = Monitor::query()
            .filter(Monitor::name.contains(term) | Monitor::group_id.is_in(groups))
            .pluck(Monitor::id)
            .await?;
        let covered = of(&selecting, Some(&meant)).await?;
        found.extend(
            covered
                .into_iter()
                .filter(|(_, coverage)| matches!(coverage, Coverage::Only(ids) if !ids.is_empty()))
                .map(|(id, _)| id),
        );
    }

    Ok(found)
}
