//! What has to happen to make an installation as a document says. Working that out changes nothing.

use std::collections::{HashMap, HashSet};

use hmac::{Hmac, KeyInit, Mac};
use laravel::str::Uuid;
use serde::Serialize;
use serde_json::json;
use sha2::Sha256;

use super::document::{Adopt, Document, Kind, Prune};
use super::fields::{Problem, Problems};
use super::monitors::{self, MonitorItem, Purpose};
use super::snapshot::{Record, Snapshot};
use crate::actions::monitor_changes::{self, Change, Stored};
use crate::actions::monitor_selections::DELETED_AT_ONCE;
use crate::actions::monitors::MonitorSettings;
use crate::models::{ManagedBy, Monitor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    Update,
    Pause,
    Delete,
    /// No longer named, and left alone.
    Orphaned,
    /// Would be cleared up, but something else uses it.
    Keep,
    PrunedBefore,
    Unchanged,
}

/// What happens to one record.
#[derive(Debug, Serialize)]
pub struct Entry {
    pub kind: Kind,
    pub key: Option<String>,
    pub id: Option<Uuid>,
    pub name: String,
    pub action: Action,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// Whether the worker deletes it, some time after the answer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    pub changes: Vec<Change>,
    pub secrets_not_compared: Vec<String>,
}

/// Something to know that stops nothing.
#[derive(Debug, Serialize)]
pub struct Warning {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub message: String,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub create: usize,
    pub update: usize,
    pub unchanged: usize,
    pub prune: usize,
    pub orphaned: usize,
}

#[derive(Default)]
pub struct Plan {
    pub entries: Vec<Entry>,
    pub warnings: Vec<Warning>,
    pub monitors: MonitorSteps,
    unchanged: usize,
}

/// What to write about monitors.
#[derive(Default)]
pub struct MonitorSteps {
    pub create: Vec<MonitorSettings>,
    pub update: Vec<Update>,
    pub pause: Vec<Monitor>,
    pub delete: Vec<Monitor>,
}

pub struct Update {
    pub monitor: Monitor,
    pub settings: MonitorSettings,
    /// The fields to write; whether it is paused comes apart.
    pub changes: Vec<Change>,
    pub paused: Option<bool>,
}

impl MonitorSteps {
    /// The stored monitors these steps are about.
    pub fn ids(&self) -> HashSet<Uuid> {
        let updated = self.update.iter().map(|update| &update.monitor);

        updated
            .chain(&self.pause)
            .chain(&self.delete)
            .map(|monitor| monitor.id)
            .collect()
    }
}

impl Plan {
    /// Compares the document with what is stored. What makes it impossible comes back in `problems` when the document is
    /// at fault, and in `conflicts` when what is stored is in the way.
    pub fn make(
        document: &Document,
        snapshot: &Snapshot,
        purpose: Purpose,
        problems: &Problems,
        conflicts: &mut Vec<Problem>,
    ) -> laravel::Result<Self> {
        let mut plan = Self::default();
        let mut claimed = HashSet::new();
        let finder = Finder::new(document, snapshot);

        for item in &document.monitors {
            let stored = match finder.find(item) {
                Ok(stored) => stored,
                Err(conflict) => {
                    conflicts.push(conflict);
                    continue;
                }
            };

            if stored.is_some_and(|stored| !claimed.insert(stored.monitor.id)) {
                conflicts.push(conflict(
                    item,
                    "adopt_id",
                    "adopt_conflict",
                    "Another item is about the same record. Change the keys in two runs.",
                ));
                continue;
            }

            if let Some(settings) = settings(item, stored, snapshot, &document.managed_by, purpose, problems) {
                plan.compare(item, stored, settings, snapshot, purpose)?;
            }
        }

        plan.prune(document, snapshot, &claimed, conflicts);
        plan.entries.extend(snapshot.unnamed.iter().map(orphaned));
        plan.entries
            .sort_by(|a, b| (a.kind, &a.key, a.id).cmp(&(b.kind, &b.key, b.id)));

        if plan.entries.iter().any(|entry| !entry.secrets_not_compared.is_empty()) {
            plan.warnings.push(Warning {
                code: "secrets_not_compared",
                kind: None,
                key: None,
                message: "Some secrets were not compared with what is stored, so applying this may change more than it says here.".to_owned(),
            });
        }

        Ok(plan)
    }

    fn compare(
        &mut self,
        item: &MonitorItem,
        stored: Option<&Stored>,
        settings: MonitorSettings,
        snapshot: &Snapshot,
        purpose: Purpose,
    ) -> laravel::Result<()> {
        let not_compared = item.not_compared(purpose);
        let is_told = |change: &Change| {
            !(change.is_secret() && (purpose == Purpose::PreviewBlind || not_compared.contains(&change.field)))
        };
        let entry = |action, id, changes| Entry {
            kind: Kind::Monitor,
            key: Some(item.key.clone()),
            id,
            name: item.name.clone(),
            action,
            reason: None,
            queued: false,
            changes,
            secrets_not_compared: not_compared.clone(),
        };

        let Some(stored) = stored else {
            let mut changes = monitors::describe(&settings, &snapshot.known)?;
            changes.retain(is_told);
            self.entries.push(entry(Action::Create, None, changes));
            self.monitors.create.push(settings);

            return Ok(());
        };

        let monitor = &stored.monitor;
        let mut changes = monitor_changes::compare(stored, &settings, &snapshot.known)?;
        changes.retain(is_told);
        let (paused, change) = pausing(monitor, settings.paused);

        if changes.is_empty() && change.is_none() {
            self.unchanged += 1;

            if !not_compared.is_empty() {
                self.entries
                    .push(entry(Action::Unchanged, Some(monitor.id), Vec::new()));
            }

            return Ok(());
        }

        let told = changes.iter().cloned().chain(change).collect();
        self.entries.push(entry(Action::Update, Some(monitor.id), told));
        self.monitors.update.push(Update {
            monitor: monitor.clone(),
            settings,
            changes,
            paused,
        });

        Ok(())
    }

    /// Clears up the monitors of this configuration that it no longer names, as far as it asks for that.
    fn prune(
        &mut self,
        document: &Document,
        snapshot: &Snapshot,
        claimed: &HashSet<Uuid>,
        conflicts: &mut Vec<Problem>,
    ) {
        if !document.manages(Kind::Monitor) {
            return;
        }

        let options = &document.options;
        let is_kept = |stored: &&Stored| stored.monitor.managed_by.as_ref() == Some(&document.managed_by);
        let kept: Vec<&Stored> = snapshot.monitors.iter().filter(is_kept).collect();
        let is_emptied = options.prune != Prune::None && !document.has_items(Kind::Monitor) && !kept.is_empty();

        if is_emptied && !options.allow_empty.contains(&Kind::Monitor) {
            conflicts.push(Problem {
                path: Kind::Monitor.list().to_owned(),
                kind: Some(Kind::Monitor.name()),
                key: None,
                code: Some("empty_kind"),
                message: format!(
                    "The document has no monitors, while this configuration keeps {}. Add \"monitors\" to options.allow_empty when that is meant.",
                    kept.len()
                ),
            });
        }

        for stored in kept.into_iter().filter(|stored| !claimed.contains(&stored.monitor.id)) {
            let monitor = &stored.monitor;
            let users = snapshot.users.get(&monitor.id);
            let action = match options.prune {
                Prune::None => Action::Orphaned,
                Prune::Pause if monitor.paused && monitor.pruned_at.is_some() => Action::PrunedBefore,
                // Someone else switched it off, and it stays theirs to switch on...
                Prune::Pause if monitor.paused => Action::Orphaned,
                Prune::Pause => Action::Pause,
                Prune::Delete if users.is_some() => Action::Keep,
                Prune::Delete => Action::Delete,
            };

            match action {
                Action::Pause => self.monitors.pause.push(monitor.clone()),
                Action::Delete => self.monitors.delete.push(monitor.clone()),
                Action::Keep => self
                    .warnings
                    .push(still_used(monitor, users.map_or(&[], Vec::as_slice))),
                _ => {}
            }

            self.entries.push(Entry {
                kind: Kind::Monitor,
                key: monitor.key.clone(),
                id: Some(monitor.id),
                name: monitor.name.clone(),
                action,
                reason: (action == Action::Keep).then_some("still_used"),
                queued: false,
                changes: Vec::new(),
                secrets_not_compared: Vec::new(),
            });
        }

        let is_queued = self.monitors.delete.len() > DELETED_AT_ONCE;
        for entry in self.entries.iter_mut().filter(|entry| entry.action == Action::Delete) {
            entry.queued = is_queued;
        }

        let count = self.monitors.pause.len() + self.monitors.delete.len();
        if count > options.max_prunes {
            conflicts.push(Problem {
                path: "options.max_prunes".to_owned(),
                kind: None,
                key: None,
                code: Some("too_many_prunes"),
                message: format!(
                    "This would clear up {count} records, and options.max_prunes allows {}. Raise it when that is meant.",
                    options.max_prunes
                ),
            });
        }
    }

    pub fn summary(&self) -> Summary {
        let count = |actions: &[Action]| {
            let of_these = self.entries.iter().filter(|entry| actions.contains(&entry.action));

            of_these.count()
        };

        Summary {
            create: count(&[Action::Create]),
            update: count(&[Action::Update]),
            unchanged: self.unchanged,
            prune: count(&[Action::Pause, Action::Delete]),
            orphaned: count(&[Action::Orphaned]),
        }
    }

    pub fn has_work(&self) -> bool {
        let summary = self.summary();

        summary.create + summary.update + summary.prune > 0
    }

    /// Stands for this plan and no other. A difference in a secret is left out: a key that may only read is not told of
    /// it, and has to come to the same.
    pub fn fingerprint(&self) -> laravel::Result<String> {
        let shown = |entry: &Entry| -> Vec<Change> {
            let changes = entry.changes.iter().filter(|change| !change.is_secret());

            changes.cloned().collect()
        };
        let parts: Vec<_> = self
            .entries
            .iter()
            .map(|entry| (entry, shown(entry)))
            .filter(|(entry, changes)| match entry.action {
                Action::Unchanged => false,
                Action::Update => !changes.is_empty(),
                _ => true,
            })
            .map(|(entry, changes)| json!([entry.kind, entry.key, entry.id, entry.action, changes]))
            .collect();
        let Some(key) = &laravel::config().app.key else {
            laravel::abort!(500, "The application has no key.");
        };
        // A key of its own, so a fingerprint says nothing about what else the application key signs...
        let own_key = mac(key.as_bytes(), b"uppybase configuration plan")?;

        Ok(format!(
            "v1:{}",
            hex::encode(mac(&own_key, &serde_json::to_vec(&parts)?)?)
        ))
    }
}

fn mac(key: &[u8], message: &[u8]) -> laravel::Result<Vec<u8>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key)?;
    mac.update(message);

    Ok(mac.finalize().into_bytes().to_vec())
}

/// Finds the stored record an item is about.
struct Finder<'a> {
    document: &'a Document,
    by_key: HashMap<&'a str, &'a Stored>,
    by_id: HashMap<Uuid, &'a Stored>,
}

impl<'a> Finder<'a> {
    fn new(document: &'a Document, snapshot: &'a Snapshot) -> Self {
        let stored = snapshot.monitors.iter();

        Self {
            document,
            by_key: stored
                .clone()
                .filter_map(|stored| Some((stored.monitor.key.as_deref()?, stored)))
                .collect(),
            by_id: stored.map(|stored| (stored.monitor.id, stored)).collect(),
        }
    }

    fn find(&self, item: &MonitorItem) -> Result<Option<&'a Stored>, Problem> {
        let with_key = self.by_key.get(item.key.as_str()).copied();
        let stored = match item.adopt_id {
            None => with_key,
            Some(id) => {
                let Some(adopted) = self.by_id.get(&id).copied() else {
                    return Err(conflict(item, "adopt_id", "adopt_conflict", "Nothing has this id."));
                };

                if with_key.is_some_and(|with_key| with_key.monitor.id != id) {
                    return Err(conflict(
                        item,
                        "adopt_id",
                        "adopt_conflict",
                        "Another record has the key of this item already.",
                    ));
                }

                Some(adopted)
            }
        };
        let Some(stored) = stored else {
            return Ok(None);
        };

        let keeper = stored.monitor.managed_by.as_ref();
        let is_allowed = match (keeper, self.document.options.adopt) {
            (Some(keeper), _) if *keeper == self.document.managed_by => true,
            (None, Adopt::Unmanaged) | (_, Adopt::Any) => true,
            _ => false,
        };

        match is_allowed {
            true => Ok(Some(stored)),
            false => Err(conflict(item, "key", "owned_by_other", &owned_by(keeper))),
        }
    }
}

fn owned_by(keeper: Option<&ManagedBy>) -> String {
    match keeper {
        Some(ManagedBy {
            tool,
            scope: Some(scope),
        }) => format!("This record is kept by {tool}/{scope}. Set options.adopt to \"any\" to take it over."),
        Some(ManagedBy { tool, scope: None }) => {
            format!("This record is kept by {tool}. Set options.adopt to \"any\" to take it over.")
        }
        None => "This record exists and no configuration keeps it. Set options.adopt to \"unmanaged\" to take it over."
            .to_owned(),
    }
}

fn conflict(item: &MonitorItem, field: &str, code: &'static str, message: &str) -> Problem {
    Problem {
        path: format!("{}.{field}", item.path),
        kind: Some(Kind::Monitor.name()),
        key: Some(item.key.clone()),
        code: Some(code),
        message: message.to_owned(),
    }
}

/// The settings an item asks for, or `None` when something is wrong with it that only shows next to what is stored.
fn settings(
    item: &MonitorItem,
    stored: Option<&Stored>,
    snapshot: &Snapshot,
    managed_by: &ManagedBy,
    purpose: Purpose,
    problems: &Problems,
) -> Option<MonitorSettings> {
    let problem = |field: String, code, message: &str| {
        problems.add(Problem {
            path: format!("{}.{field}", item.path),
            kind: Some(Kind::Monitor.name()),
            key: Some(item.key.clone()),
            code,
            message: message.to_owned(),
        });
    };

    problems.none_in(|| {
        let channel_ids = item.channels.as_ref().map(|channels| {
            let id = |channel: &monitors::Reference| {
                let id = snapshot.channels.get(&channel.key).copied();

                if id.is_none() {
                    // One in the defaults is wrong once, not for every item...
                    let is_own = channel.path.starts_with(&item.path);
                    problems.add(Problem {
                        path: channel.path.clone(),
                        kind: is_own.then_some(Kind::Monitor.name()),
                        key: is_own.then(|| item.key.clone()),
                        code: None,
                        message: "No notification channel has this key.".to_owned(),
                    });
                }

                id
            };

            channels.iter().filter_map(id).collect()
        });
        let probe = match item.probe(stored.map(|stored| &stored.monitor), purpose) {
            Ok(probe) => probe,
            Err(wrong) => {
                problem(wrong.field, wrong.code, wrong.message);
                return None;
            }
        };
        let settings = item.settings(managed_by, probe, channel_ids);

        if let Some((field, message)) = settings.problem() {
            problem(field.to_owned(), None, message);
        }

        Some(settings)
    })
}

/// Whether to pause or resume the monitor, and how to tell. One that was switched off for being gone from the document
/// comes back with it, and one that someone switched off stays off.
fn pausing(monitor: &Monitor, wanted: Option<bool>) -> (Option<bool>, Option<Change>) {
    let was_pruned = monitor.paused && monitor.pruned_at.is_some();
    let wanted = wanted.unwrap_or(monitor.paused && !was_pruned);

    if wanted != monitor.paused {
        return (Some(wanted), Some(Change::new("paused", monitor.paused, wanted)));
    }

    match was_pruned {
        true => (Some(true), Some(Change::new("pruned", true, false))),
        false => (None, None),
    }
}

fn orphaned(record: &Record) -> Entry {
    Entry {
        kind: record.kind,
        key: record.key.clone(),
        id: Some(record.id),
        name: record.name.clone(),
        action: Action::Orphaned,
        reason: None,
        queued: false,
        changes: Vec::new(),
        secrets_not_compared: Vec::new(),
    }
}

fn still_used(monitor: &Monitor, users: &[Record]) -> Warning {
    let mut names: Vec<String> = users
        .iter()
        .map(|user| format!("the {} \"{}\"", user.kind.name().replace('_', " "), user.name))
        .collect();
    names.sort();
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    let and_more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };

    Warning {
        code: "still_used",
        kind: Some(Kind::Monitor),
        key: monitor.key.clone(),
        message: format!(
            "{} was not deleted, as it is still used by {}{and_more}.",
            monitor.name,
            names.join(", ")
        ),
    }
}
