//! What happens to the records of a configuration that it no longer names.

use std::collections::{HashMap, HashSet};

use laravel::str::Uuid;

use super::document::{Kind, Prune};
use super::fields::Problem;
use super::plan::{Action, Entry, Planner, Warning};
use super::snapshot::{Phase, Record};
use crate::actions::monitor_selections::DELETED_AT_ONCE;

/// Works out what to clear up, as far as the document asks for that. This comes after the items, as something they still
/// use has to stay.
pub fn plan(planner: &mut Planner<'_>) {
    let (document, snapshot) = (planner.document, planner.snapshot);
    let options = &document.options;
    let named = planner.targets.stored();
    let mut unnamed: Vec<(&Record, Action)> = Vec::new();

    for kind in Kind::ALL {
        let own: Vec<&Record> = snapshot
            .records(kind)
            .iter()
            .filter(|record| record.managed_by.as_ref() == Some(&document.managed_by) && record.phase != Phase::Over)
            .collect();

        if document.manages(kind) {
            planner.conflicts.extend(emptied(planner, kind, own.len()));
        }

        let prune = match document.manages(kind) {
            true => options.prune,
            false => Prune::None,
        };
        let left = own.into_iter().filter(|record| !named.contains(&record.id));
        unnamed.extend(left.map(|record| (record, action(record, prune))));
    }

    let used = still_used(planner, &unnamed);
    let is_queued = {
        let deleted = unnamed.iter().filter(|(record, action)| {
            record.kind == Kind::Monitor && *action == Action::Delete && !used.contains_key(&record.id)
        });

        deleted.count() > DELETED_AT_ONCE
    };
    let plan = &mut planner.plan;

    for (record, action) in unnamed {
        if let Some(users) = used.get(&record.id) {
            plan.warnings.push(used_by(record, action, users));
            plan.entries
                .push(Entry::unnamed(record, Action::Keep, Some("still_used")));
            continue;
        }

        let is_running = action == Action::Keep;
        if is_running {
            plan.warnings.push(Warning {
                code: "in_progress",
                kind: Some(record.kind),
                key: record.key.clone(),
                message: format!("{} was not deleted, as the work is in progress.", record.name),
            });
        }

        let subscribers = snapshot.subscribers.get(&record.id);
        if let Some(count) = subscribers.filter(|_| action == Action::Delete) {
            let people = match count {
                1 => "1 subscriber".to_owned(),
                count => format!("{count} subscribers"),
            };
            plan.warnings.push(Warning {
                code: "subscribers_removed",
                kind: Some(record.kind),
                key: record.key.clone(),
                message: format!(
                    "Deleting {} also removes its {people}, who have to subscribe again.",
                    record.name
                ),
            });
        }

        plan.entries.push(Entry {
            queued: is_queued && record.kind == Kind::Monitor && action == Action::Delete,
            ..Entry::unnamed(record, action, is_running.then_some("in_progress"))
        });
    }

    let count = plan.summary().prune;
    if count > options.max_prunes {
        planner.conflicts.push(Problem {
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

/// An empty list is what a script sends whose source was empty, so clearing up everything has to be asked for.
fn emptied(planner: &Planner<'_>, kind: Kind, count: usize) -> Option<Problem> {
    let (document, list) = (planner.document, kind.list());
    let is_emptied = document.options.prune != Prune::None && document.heads(kind).is_empty() && count > 0;

    (is_emptied && !document.options.allow_empty.contains(&kind)).then(|| Problem {
        path: list.to_owned(),
        kind: Some(kind.name()),
        key: None,
        code: Some("empty_kind"),
        message: format!(
            "The document has no {}, while this configuration keeps {count}. Add \"{list}\" to options.allow_empty when that is meant.",
            list.replace('_', " "),
        ),
    })
}

fn action(record: &Record, prune: Prune) -> Action {
    match (prune, record.kind) {
        (Prune::None, _) => Action::Orphaned,
        (_, Kind::MaintenanceWindow) if record.phase == Phase::InProgress => Action::Keep,
        (_, Kind::MaintenanceWindow) | (Prune::Delete, _) => Action::Delete,
        // Nothing about a service can be switched off without a trace...
        (Prune::Pause, Kind::Service) => Action::Orphaned,
        (Prune::Pause, _) if record.is_off && record.was_pruned => Action::PrunedBefore,
        // Someone else switched it off, and it stays theirs to switch on...
        (Prune::Pause, _) if record.is_off => Action::Orphaned,
        (Prune::Pause, Kind::Monitor) => Action::Pause,
        (Prune::Pause, Kind::StatusPage) => Action::Unpublish,
        (Prune::Pause, Kind::NotificationChannel) => Action::Disable,
    }
}

/// What cannot go because something that stays would miss it, with the names of what would. What is kept needs others in
/// turn, so this goes on until nothing more turns up.
fn still_used(planner: &Planner<'_>, unnamed: &[(&Record, Action)]) -> HashMap<Uuid, Vec<String>> {
    let (snapshot, named) = (planner.snapshot, planner.targets.stored());
    let is_missed = |action: Action| matches!(action, Action::Delete | Action::Disable);
    let mut used: HashMap<Uuid, Vec<String>> = HashMap::new();

    if !unnamed.iter().any(|(_, action)| is_missed(*action)) {
        return used;
    }

    let mut going: HashSet<Uuid> = unnamed
        .iter()
        .filter(|(record, action)| {
            action.clears_up() || record.is_off && planner.document.manages(record.kind) && *action != Action::Keep
        })
        .map(|(record, _)| record.id)
        .collect();
    // What the document says an item uses counts, and not what it uses now...
    let stored = snapshot.uses.pairs.iter().filter(|(by, _)| !named.contains(by));
    let mut users: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (by, of) in stored.chain(&planner.uses) {
        users.entry(*of).or_default().push(*by);
    }
    let alerting_all: Vec<Uuid> = snapshot
        .uses
        .alerting_all
        .iter()
        .copied()
        .filter(|id| !named.contains(id))
        .collect();
    let names = names(planner);

    loop {
        let before = used.len();

        for (record, _) in unnamed.iter().filter(|(_, action)| is_missed(*action)) {
            if used.contains_key(&record.id) {
                continue;
            }

            let everyone: &[Uuid] = match record.kind {
                Kind::NotificationChannel => &alerting_all,
                _ => &[],
            };
            let missing: HashSet<&Uuid> = users
                .get(&record.id)
                .into_iter()
                .flatten()
                .chain(everyone)
                .filter(|by| !going.contains(by))
                .collect();

            if !missing.is_empty() {
                let missing = missing.into_iter().filter_map(|id| names.get(id).cloned());
                used.insert(record.id, missing.collect());
                going.remove(&record.id);
            }
        }

        if used.len() == before {
            return used;
        }
    }
}

/// How a sentence names each thing that can use another.
fn names(planner: &Planner<'_>) -> HashMap<Uuid, String> {
    let snapshot = planner.snapshot;
    let mut names: HashMap<Uuid, String> = HashMap::new();

    for kind in Kind::ALL {
        let called = kind.called();
        let stored = snapshot.records(kind).iter();
        names.extend(stored.map(|record| (record.id, format!("the {called} \"{}\"", record.name))));

        let heads = planner.document.heads(kind);
        names.extend(
            heads
                .iter()
                .zip(planner.targets.of(kind))
                .filter_map(|(head, target)| Some((target.id()?, format!("the {called} \"{}\"", head.name)))),
        );
    }
    let automations = snapshot.uses.automations.iter();
    names.extend(automations.map(|(id, name)| (*id, format!("the automation \"{name}\""))));

    names
}

fn used_by(record: &Record, action: Action, users: &[String]) -> Warning {
    let mut names = users.to_vec();
    names.sort();
    let more = names.len().saturating_sub(3);
    names.truncate(3);
    let and_more = match more {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    let done = match action {
        Action::Disable => "disabled",
        _ => "deleted",
    };

    Warning {
        code: "still_used",
        kind: Some(record.kind),
        key: record.key.clone(),
        message: format!(
            "{} was not {done}, as it is still used by {}{and_more}.",
            record.name,
            names.join(", ")
        ),
    }
}
