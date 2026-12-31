//! What has to happen to make an installation as a document says. Working that out changes nothing.

use std::collections::HashMap;

use hmac::{Hmac, KeyInit, Mac};
use laravel::str::{Uuid, uuid7};
use serde::Serialize;
use serde_json::json;
use sha2::Sha256;

use super::document::{Document, Kind};
use super::fields::{Problem, Problems};
use super::item::{Head, Purpose};
use super::references::{References, Target, Targets};
use super::snapshot::{Record, Snapshot};
use super::{channels, monitors, pages, prune, services as service_items, windows};
use crate::actions::changes::Change;
use crate::actions::monitor_changes::Known;
use crate::actions::monitors::{Links, MonitorSettings};
use crate::actions::names::{self, Directory};
use crate::actions::{maintenance, notification_channels, services, status_pages};
use crate::models::{Monitor, NotificationChannel, RoleKind, Selector};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    Update,
    Pause,
    Unpublish,
    Disable,
    Delete,
    /// No longer named, and left alone.
    Orphaned,
    /// Would be cleared up, but something is in the way.
    Keep,
    PrunedBefore,
    Unchanged,
}

impl Action {
    pub fn clears_up(self) -> bool {
        matches!(
            self,
            Action::Pause | Action::Unpublish | Action::Disable | Action::Delete
        )
    }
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
    /// The id a new record gets, which is only told once it has it.
    #[serde(skip)]
    pub new_id: Option<Uuid>,
}

impl Entry {
    /// What happens to a record that the document does not name.
    pub fn unnamed(record: &Record, action: Action, reason: Option<&'static str>) -> Self {
        Self {
            kind: record.kind,
            key: record.key.clone(),
            id: Some(record.id),
            name: record.name.clone(),
            action,
            reason,
            queued: false,
            changes: Vec::new(),
            secrets_not_compared: Vec::new(),
            new_id: None,
        }
    }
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
    pub labels: Labels,
    pub channels: Steps<NotificationChannel, notification_channels::Wanted>,
    pub monitors: Steps<Monitor, (MonitorSettings, Links)>,
    pub services: Steps<services::Stored, services::Wanted>,
    pub pages: Steps<status_pages::Stored, status_pages::Wanted>,
    pub windows: Steps<maintenance::Stored, maintenance::Wanted>,
    unchanged: usize,
}

/// What to write for the items of one kind.
pub struct Steps<M, W> {
    pub create: Vec<(Uuid, W)>,
    pub update: Vec<Update<M, W>>,
}

pub struct Update<M, W> {
    pub stored: M,
    pub wanted: W,
    /// The fields to write; whether it is switched on comes apart.
    pub changes: Vec<Change>,
    pub switched: Option<bool>,
}

impl<M, W> Default for Steps<M, W> {
    fn default() -> Self {
        Self {
            create: Vec::new(),
            update: Vec::new(),
        }
    }
}

impl<M, W> Steps<M, W> {
    pub fn is_empty(&self) -> bool {
        self.create.is_empty() && self.update.is_empty()
    }
}

/// Labels that do not exist yet, with the id each will have.
#[derive(Default)]
pub struct Labels {
    pub tags: Vec<(Uuid, String)>,
    pub groups: Vec<(Uuid, String)>,
    pub environments: Vec<(Uuid, String)>,
}

impl Labels {
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.groups.is_empty() && self.environments.is_empty()
    }

    fn name(&self, id: Uuid) -> Option<&String> {
        let mut new = self.tags.iter().chain(&self.groups).chain(&self.environments);

        new.find(|(new, _)| *new == id).map(|(_, name)| name)
    }

    /// The id of what goes by this name now or once this plan is carried out.
    fn find<T>(known: &Directory<T>, id_of: impl Fn(&T) -> Uuid, new: &[(Uuid, String)], name: &str) -> Option<Uuid> {
        let planned = || new.iter().find(|(_, planned)| names::is_same(planned, name));

        known.find(name).map(id_of).or_else(|| Some(planned()?.0))
    }

    fn plan<T>(known: &Directory<T>, id_of: impl Fn(&T) -> Uuid, new: &mut Vec<(Uuid, String)>, name: &str) -> Uuid {
        Self::find(known, id_of, new, name).unwrap_or_else(|| {
            let id = uuid7();
            new.push((id, name.to_owned()));

            id
        })
    }

    pub fn tag(&self, known: &Known, name: &str) -> Option<Uuid> {
        Self::find(&known.tags, |tag| tag.id, &self.tags, name)
    }

    pub fn group(&self, known: &Known, name: &str) -> Option<Uuid> {
        Self::find(&known.groups, |group| group.id, &self.groups, name)
    }

    pub fn environment(&self, known: &Known, name: &str) -> Option<Uuid> {
        Self::find(&known.environments, |it| it.id, &self.environments, name)
    }

    pub fn plan_tag(&mut self, known: &Known, name: &str) -> Uuid {
        Self::plan(&known.tags, |tag| tag.id, &mut self.tags, name)
    }

    pub fn plan_group(&mut self, known: &Known, name: &str) -> Uuid {
        Self::plan(&known.groups, |group| group.id, &mut self.groups, name)
    }

    pub fn plan_environment(&mut self, known: &Known, name: &str) -> Uuid {
        Self::plan(&known.environments, |it| it.id, &mut self.environments, name)
    }
}

/// The id, kind and name of a role.
pub type Role = (Uuid, RoleKind, String);

/// Works out a plan, kind by kind.
pub struct Planner<'a> {
    pub document: &'a Document,
    pub snapshot: &'a Snapshot,
    pub purpose: Purpose,
    /// What the document is at fault for.
    pub problems: &'a Problems,
    /// What is stored and in the way.
    pub conflicts: Vec<Problem>,
    pub targets: Targets,
    pub references: References,
    /// The roles of every service as they will be, by the id of the service.
    pub roles: HashMap<Uuid, Vec<Role>>,
    /// The kind and name of each of them.
    pub roles_by_id: HashMap<Uuid, (RoleKind, String)>,
    /// What each service will be called.
    pub service_names: HashMap<Uuid, String>,
    /// The labels each monitor of the document will have.
    pub labelled: HashMap<Uuid, Vec<Uuid>>,
    /// The selectors that have to match something once this is done, with the item and the place that says so.
    pub has_to_match: Vec<(Selector, Head, String)>,
    /// What the items use, by the id of what each is about.
    pub uses: Vec<(Uuid, Uuid)>,
    pub plan: Plan,
}

/// An item next to the record it is about.
pub struct Comparison<'a, M, W> {
    pub head: &'a Head,
    pub target: Target,
    pub stored: Option<&'a M>,
    pub wanted: W,
    pub changes: Vec<Change>,
    pub switched: Option<Switched>,
    pub not_compared: Vec<String>,
}

/// Whether to switch something on or off, and how to tell.
pub struct Switched {
    pub to: bool,
    change: Change,
}

/// One that was switched off for being gone from the document comes back with it, and one that someone switched off stays
/// off. `off` is what the field says of something that is switched off.
pub fn switching(
    field: &'static str,
    stored: bool,
    off: bool,
    has_mark: bool,
    wanted: Option<bool>,
) -> Option<Switched> {
    let was_pruned = stored == off && has_mark;
    let wanted = wanted.unwrap_or(if was_pruned { !off } else { stored });

    if wanted != stored {
        return Some(Switched {
            to: wanted,
            change: Change::new(field, stored, wanted),
        });
    }

    was_pruned.then(|| Switched {
        to: stored,
        change: Change::new("pruned", true, false),
    })
}

impl Plan {
    /// Compares the document with what is stored. What makes it impossible comes back in `problems` when the document is
    /// at fault, and next to the plan when what is stored is in the way.
    pub fn make(
        document: &Document,
        mut snapshot: Snapshot,
        purpose: Purpose,
        problems: &Problems,
    ) -> laravel::Result<(Self, Vec<Problem>)> {
        let mut conflicts = Vec::new();
        let targets = Targets::find(document, &snapshot, &mut conflicts);
        let references = References::new(document, &snapshot, &targets);
        snapshot.known.channels = references.names(Kind::NotificationChannel);

        let mut planner = Planner {
            document,
            snapshot: &snapshot,
            purpose,
            problems,
            conflicts,
            targets,
            references,
            roles: roles(&snapshot),
            roles_by_id: HashMap::new(),
            service_names: snapshot
                .services
                .iter()
                .map(|(id, stored)| (*id, stored.service.name.clone()))
                .collect(),
            labelled: HashMap::new(),
            has_to_match: Vec::new(),
            uses: Vec::new(),
            plan: Self::default(),
        };

        channels::plan(&mut planner)?;
        monitors::plan(&mut planner)?;
        service_items::plan(&mut planner);
        planner.know_roles();
        pages::plan(&mut planner);
        windows::plan(&mut planner)?;
        prune::plan(&mut planner);
        windows::check_matches(&mut planner);

        let Planner {
            mut plan, conflicts, ..
        } = planner;
        plan.entries
            .sort_by(|a, b| (a.kind, &a.key, a.id).cmp(&(b.kind, &b.key, b.id)));
        plan.warnings
            .sort_by(|a, b| (a.kind, &a.key, &a.message).cmp(&(b.kind, &b.key, &b.message)));

        if plan.entries.iter().any(|entry| !entry.secrets_not_compared.is_empty()) {
            plan.warnings.push(Warning {
                code: "secrets_not_compared",
                kind: None,
                key: None,
                message: "Some secrets were not compared with what is stored, so applying this may change more than it says here.".to_owned(),
            });
        }

        Ok((plan, conflicts))
    }

    pub fn summary(&self) -> Summary {
        let count = |is_counted: fn(Action) -> bool| {
            let of_these = self.entries.iter().filter(|entry| is_counted(entry.action));

            of_these.count()
        };

        Summary {
            create: count(|action| action == Action::Create),
            update: count(|action| action == Action::Update),
            unchanged: self.unchanged,
            prune: count(Action::clears_up),
            orphaned: count(|action| action == Action::Orphaned),
        }
    }

    pub fn has_work(&self) -> bool {
        let summary = self.summary();

        summary.create + summary.update + summary.prune > 0
    }

    /// The stored records of this kind to which this happens.
    pub fn ids(&self, kind: Kind, action: Action) -> Vec<Uuid> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == kind && entry.action == action)
            .filter_map(|entry| entry.id)
            .collect()
    }

    /// Tells the ids of what was made.
    pub fn tell_new_ids(&mut self) {
        for entry in &mut self.entries {
            entry.id = entry.id.or(entry.new_id);
        }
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

/// The roles that services have now.
fn roles(snapshot: &Snapshot) -> HashMap<Uuid, Vec<Role>> {
    let mut roles: HashMap<Uuid, Vec<Role>> = HashMap::new();

    for (id, stored) in &snapshot.services {
        let own = stored.roles.iter();

        roles.insert(*id, own.map(|role| (role.id, role.kind, role.name.clone())).collect());
    }

    roles
}

impl Planner<'_> {
    /// What a document calls something: a record by its key and a label by its name. A record without a key goes by its
    /// id.
    pub fn name(&self, id: Uuid) -> String {
        self.name_if_known(id).cloned().unwrap_or_else(|| id.to_string())
    }

    pub fn name_if_known(&self, id: Uuid) -> Option<&String> {
        let label = || self.plan.labels.name(id).or_else(|| self.snapshot.known.label(id));

        self.references.key(id).or_else(label)
    }

    /// The monitors in each service as they will be.
    pub fn members(&self) -> HashMap<Uuid, Vec<Uuid>> {
        let named = self.targets.stored();
        let mut members: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        let stored = self.snapshot.services.iter().filter(|(id, _)| !named.contains(id));

        for (id, stored) in stored {
            let of_roles = stored.roles.iter().flat_map(|role| role.members.iter());

            members.insert(*id, of_roles.map(|member| member.monitor_id).collect());
        }
        for (by, of) in &self.uses {
            members.entry(*by).or_default().push(*of);
        }

        members
    }

    fn know_roles(&mut self) {
        let roles = self.roles.values().flatten();

        self.roles_by_id = roles.map(|(id, kind, name)| (*id, (*kind, name.clone()))).collect();
    }

    /// Puts what becomes of an item in the plan.
    pub fn settle<M: Clone, W>(&mut self, steps: fn(&mut Plan) -> &mut Steps<M, W>, comparison: Comparison<'_, M, W>) {
        let Comparison {
            head,
            target,
            stored,
            wanted,
            mut changes,
            switched,
            not_compared,
        } = comparison;
        changes.retain(|change| {
            !(change.is_secret() && (self.purpose == Purpose::PreviewBlind || not_compared.contains(&change.field)))
        });

        let mut entry = Entry {
            kind: head.kind,
            key: Some(head.key.clone()),
            id: target.stored(),
            name: head.name.clone(),
            action: Action::Unchanged,
            reason: None,
            queued: false,
            changes: Vec::new(),
            secrets_not_compared: not_compared,
            new_id: None,
        };
        let plan = &mut self.plan;

        match (stored, target) {
            (None, Target::New(id)) => {
                entry.action = Action::Create;
                entry.new_id = Some(id);
                entry.changes = changes;
                steps(plan).create.push((id, wanted));
            }
            (Some(stored), _) if !changes.is_empty() || switched.is_some() => {
                let to = switched.as_ref().map(|switched| switched.to);
                entry.action = Action::Update;
                entry.changes.extend(changes.iter().cloned());
                entry.changes.extend(switched.map(|switched| switched.change));
                steps(plan).update.push(Update {
                    stored: stored.clone(),
                    wanted,
                    changes,
                    switched: to,
                });
            }
            // It went while the rest was read, so the next try makes it...
            (None, Target::Stored(_)) => {
                let message = "This record was deleted while it was compared. Try again.";
                self.conflicts.push(head.problem("key", Some("conflict"), message));

                return;
            }
            _ => {
                plan.unchanged += 1;

                if entry.secrets_not_compared.is_empty() {
                    return;
                }
            }
        }

        plan.entries.push(entry);
    }
}

fn mac(key: &[u8], message: &[u8]) -> laravel::Result<Vec<u8>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key)?;
    mac.update(message);

    Ok(mac.finalize().into_bytes().to_vec())
}
