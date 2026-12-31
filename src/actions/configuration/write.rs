//! Carries out a plan.

use std::collections::{HashMap, HashSet};

use laravel::db;
use laravel::model::row;
use laravel::str::Uuid;

use super::plan::{Action, MonitorSteps, Plan, Update};
use super::snapshot;
use crate::actions::logs::{self, Event};
use crate::actions::monitor_changes::{self, Known};
use crate::actions::monitors::{self, Links, MonitorSettings};
use crate::actions::names::{self, Directory};
use crate::actions::{environments, monitor_selections};
use crate::models::{Monitor, MonitorEnvironment, MonitorGroup, Tag, TagColor};

/// Writes the monitors, which nobody else can change by now, and fills in the ids of new ones.
pub async fn monitors(plan: &mut Plan) -> laravel::Result<()> {
    let steps = std::mem::take(&mut plan.monitors);
    let known = Box::pin(with_new_labels(&steps)).await?;
    let mut created: HashMap<Option<String>, Uuid> = HashMap::new();

    for settings in steps.create {
        let links = links(&settings, &known);
        let monitor = Box::pin(monitors::add(settings, links)).await?;
        logs::record(Event::MonitorCreated).on(&monitor).await?;
        created.insert(monitor.key, monitor.id);
    }

    Box::pin(update(steps.update, &known)).await?;
    Box::pin(prune(&steps.pause, &steps.delete)).await?;

    for entry in plan.entries.iter_mut().filter(|entry| entry.action == Action::Create) {
        entry.id = created.get(&entry.key).copied();
    }

    Ok(())
}

async fn update(updates: Vec<Update>, known: &Known) -> laravel::Result<()> {
    let (mut paused, mut resumed) = (Vec::new(), Vec::new());

    for update in updates {
        let Update {
            mut monitor,
            settings,
            changes,
            paused: is_paused,
        } = update;
        let was_paused = monitor.paused;

        if !changes.is_empty() {
            let links = links(&settings, known);
            Box::pin(monitors::write(&mut monitor, settings, links)).await?;
            logs::record(Event::MonitorUpdated)
                .on(&monitor)
                .with("fields", monitor_changes::logged(&changes))
                .await?;
        }

        match is_paused {
            Some(true) => {
                paused.push(monitor.id);
                if !was_paused {
                    logs::record(Event::MonitorPaused).on(&monitor).await?;
                }
            }
            Some(false) => {
                resumed.push(monitor.id);
                logs::record(Event::MonitorResumed).on(&monitor).await?;
            }
            None => {}
        }
    }

    monitors::pause(&paused).await?;
    monitors::resume(&resumed).await?;

    Ok(())
}

async fn prune(paused: &[Monitor], deleted: &[Monitor]) -> laravel::Result<()> {
    let ids = |monitors: &[Monitor]| monitors.iter().map(|monitor| monitor.id).collect::<Vec<Uuid>>();

    monitors::prune(&ids(paused)).await?;

    // Nobody can wait for the results of hundreds of them. The run after this one does not see them anymore...
    if !monitor_selections::delete(deleted).await? {
        monitor_selections::take_out(deleted).await?;
    }

    for monitor in paused {
        logs::record(Event::MonitorPaused).on(monitor).await?;
    }
    for monitor in deleted {
        logs::record(Event::MonitorDeleted).on(monitor).await?;
    }

    Ok(())
}

/// What the names in the settings stand for, now that all of them exist.
fn links(settings: &MonitorSettings, known: &Known) -> Links {
    let tags = settings.tags.iter().flatten();
    let tag_ids: HashSet<Uuid> = tags
        .filter_map(|tag| known.tags.find(&tag.name))
        .map(|tag| tag.id)
        .collect();
    let group = settings.group.iter().flatten().find_map(|name| known.groups.find(name));
    let environment = settings
        .environment
        .iter()
        .flatten()
        .find_map(|name| known.environments.find(name));

    Links {
        group_id: group.map(|group| group.id),
        environment_id: environment.map(|environment| environment.id),
        tag_ids: Some(tag_ids.into_iter().collect()),
        channel_ids: settings.notification_channel_ids.clone(),
    }
}

/// All labels there are, after making those that the settings name and nothing goes by yet. This comes after holding the
/// monitors and before writing them, as in `Links::resolve`.
async fn with_new_labels(steps: &MonitorSteps) -> laravel::Result<Known> {
    let updated = steps.update.iter().map(|update| &update.settings);
    let settings: Vec<&MonitorSettings> = steps.create.iter().chain(updated).collect();
    let known = Box::pin(snapshot::labels()).await?;

    if New::among(&settings, &known).is_none() {
        return Ok(known);
    }

    names::lock().await?;
    let known = Box::pin(snapshot::labels()).await?;
    let Some(new) = New::among(&settings, &known) else {
        return Ok(known);
    };

    new.make().await?;

    Box::pin(snapshot::labels()).await
}

/// The names of labels to make.
struct New<'a> {
    tags: Vec<&'a str>,
    groups: Vec<&'a str>,
    environments: Vec<&'a str>,
}

impl<'a> New<'a> {
    fn among(settings: &[&'a MonitorSettings], known: &Known) -> Option<Self> {
        let tags = settings.iter().flat_map(|settings| settings.tags.iter().flatten());
        let groups = settings
            .iter()
            .filter_map(|settings| settings.group.as_ref()?.as_deref());
        let environments = settings
            .iter()
            .filter_map(|settings| settings.environment.as_ref()?.as_deref());
        let new = Self {
            tags: unknown(tags.map(|tag| tag.name.as_str()), &known.tags),
            groups: unknown(groups, &known.groups),
            environments: unknown(environments, &known.environments),
        };
        let is_empty = new.tags.is_empty() && new.groups.is_empty() && new.environments.is_empty();

        (!is_empty).then_some(new)
    }

    async fn make(&self) -> laravel::Result<()> {
        db::transaction(async |_| {
            if !self.tags.is_empty() {
                let tag = |name: &&str| {
                    row!(Tag {
                        name: *name,
                        color: TagColor::for_name(name)
                    })
                };
                Tag::insert(self.tags.iter().map(tag)).await?;
            }
            if !self.groups.is_empty() {
                MonitorGroup::insert(self.groups.iter().map(|name| row!(MonitorGroup { name: *name }))).await?;
            }
            if !self.environments.is_empty() {
                let environment = |name: &&str| {
                    row!(MonitorEnvironment {
                        name: *name,
                        color: environments::default_color(name)
                    })
                };
                MonitorEnvironment::insert(self.environments.iter().map(environment)).await?;
            }

            Ok(())
        })
        .await
    }
}

/// The names nothing goes by, each once however it is written.
fn unknown<'a, T>(names: impl Iterator<Item = &'a str>, known: &Directory<T>) -> Vec<&'a str> {
    let mut seen = HashSet::new();

    names
        .filter(|name| known.find(name).is_none() && seen.insert(name.trim().to_lowercase()))
        .collect()
}
