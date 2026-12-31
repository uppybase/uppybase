//! A service as a document describes it.

use std::collections::{BTreeMap, HashMap, HashSet};

use laravel::str::Uuid;
use serde_json::Value;

use super::document::Kind;
use super::fields::{Fields, Place};
use super::item::{Head, Item, Reference, label};
use super::plan::{Comparison, Planner, switching};
use crate::actions::changes::Change;
use crate::actions::identity::Identity;
use crate::actions::services::{
    self, DependencySettings, MemberSettings, RoleSettings, ServiceSettings, Stored, Wanted,
};
use crate::models::{Impact, ManagedBy, Requirement, RoleKind};

/// The kinds of roles, as a document writes them.
pub const ROLE_KINDS: &[&str] = &[
    "front_door",
    "load_balancer",
    "frontend",
    "app_server",
    "api",
    "database",
    "cache",
    "queue",
    "workers",
    "storage",
    "other",
];
const IMPACTS: &[&str] = &["critical", "supporting"];

pub struct ServiceItem {
    head: Head,
    group: Option<String>,
    roles: Vec<RoleItem>,
    depends_on: Vec<(Reference, Option<Impact>)>,
    muted: Option<bool>,
}

struct RoleItem {
    path: String,
    kind: RoleKind,
    name: Option<String>,
    impact: Option<Impact>,
    requirement: Option<Requirement>,
    min_up: Option<i32>,
    external: bool,
    /// The monitors, and whether each is the primary one.
    monitors: Vec<(Reference, bool)>,
}

impl Item for ServiceItem {
    const KIND: Kind = Kind::Service;
    const FIELDS: &'static [&'static str] = &["key", "adopt_id", "name", "group", "roles", "depends_on", "muted"];
    const WITHOUT_DEFAULT: &'static [&'static str] = &["key", "adopt_id", "name"];

    fn read(place: &Place<'_>, fields: &Fields<'_>) -> Option<Self> {
        let head = Head::read(Self::KIND, place, fields, "name", 64);
        let roles = fields.required("roles", |place| match place.list(50)? {
            roles if roles.is_empty() => place.refuse("A service needs at least one role."),
            roles => Some(roles.iter().filter_map(RoleItem::read).collect()),
        });
        let shared = Shared::read(fields);

        Some(Self {
            head: head?,
            group: shared.group,
            roles: roles?,
            depends_on: shared.depends_on,
            muted: shared.muted,
        })
    }

    fn check_defaults(fields: &Fields<'_>) {
        Shared::read(fields);
    }

    fn head(&self) -> &Head {
        &self.head
    }
}

struct Shared {
    group: Option<String>,
    depends_on: Vec<(Reference, Option<Impact>)>,
    muted: Option<bool>,
}

impl Shared {
    fn read(fields: &Fields<'_>) -> Self {
        let need = |place: Place<'_>| {
            let fields = place.object(&["key", "impact"])?;
            let impact = fields.nullable("impact", |place| place.choice(IMPACTS));

            Some((fields.required("key", Reference::read)?, impact))
        };
        let depends_on = fields.optional("depends_on", |place| {
            Some(place.list(50)?.into_iter().filter_map(need).collect())
        });

        Self {
            group: label(fields, "group", 64),
            depends_on: depends_on.unwrap_or_default(),
            muted: fields.optional("muted", Place::boolean),
        }
    }
}

impl RoleItem {
    fn read(place: &Place<'_>) -> Option<Self> {
        let fields = place.object(&[
            "kind",
            "name",
            "impact",
            "requirement",
            "min_up",
            "external",
            "monitors",
        ])?;
        let kind = fields.required("kind", |place| place.choice(ROLE_KINDS));
        let member = |place: Place<'_>| {
            let fields = place.object(&["key", "primary"])?;
            let is_primary = fields.optional("primary", Place::boolean).unwrap_or(false);

            Some((fields.required("key", Reference::read)?, is_primary))
        };
        let monitors = fields.required("monitors", |place| {
            Some(place.list(200)?.into_iter().filter_map(member).collect())
        });

        Some(Self {
            path: place.path.clone(),
            kind: kind?,
            name: label(&fields, "name", 64),
            impact: fields.nullable("impact", |place| place.choice(IMPACTS)),
            requirement: fields.nullable("requirement", |place| {
                place.choice(&["redundant", "quorum", "custom", "all"])
            }),
            min_up: fields.nullable("min_up", |place| place.integer(1..=1000)),
            external: fields.optional("external", Place::boolean).unwrap_or(false),
            monitors: monitors?,
        })
    }
}

/// Works out what becomes of the services.
pub fn plan(planner: &mut Planner<'_>) {
    let (document, snapshot) = (planner.document, planner.snapshot);
    let targets = planner.targets.of(Kind::Service).to_vec();
    let mut taken = Taken::by(snapshot.services.values());
    let mut needs: HashMap<Uuid, BTreeMap<Uuid, Impact>> = snapshot
        .services
        .iter()
        .map(|(id, stored)| (*id, stored.needs.clone()))
        .collect();

    for (item, target) in document.services.iter().zip(targets) {
        let stored = target.stored().and_then(|id| snapshot.services.get(&id));
        let Some(id) = target.id() else {
            continue;
        };
        taken.check(planner, item, id);

        let Some(settings) = settings(planner, item, id) else {
            continue;
        };
        let group = item.group.as_ref();
        let group_id = group.map(|name| planner.plan.labels.plan_group(&snapshot.known, name));
        let muted = settings.muted;
        let wanted = settings.wanted(stored, group_id);
        let name_of = |id| planner.name(id);
        let changes = match stored {
            Some(stored) => services::compare(stored, &wanted, &name_of),
            None => describe(&wanted, &name_of),
        };
        needs.insert(id, wanted.needs.clone());
        planner.service_names.insert(id, wanted.name.clone());
        planner.roles.insert(
            id,
            wanted
                .roles
                .iter()
                .map(|(id, role)| (*id, role.kind, role.name.clone()))
                .collect(),
        );
        let monitors = wanted.roles.iter().flat_map(|(_, role)| role.members.keys());
        planner
            .uses
            .extend(monitors.chain(wanted.needs.keys()).map(|used| (id, *used)));
        planner.settle(
            |plan| &mut plan.services,
            Comparison {
                head: &item.head,
                target,
                stored,
                switched: stored
                    .and_then(|stored| switching("muted", stored.service.muted_at.is_some(), true, false, muted)),
                wanted,
                changes,
                not_compared: Vec::new(),
            },
        );
    }

    refuse_circles(planner, needs);
}

/// The names and monitors that services have.
struct Taken<'a> {
    names: HashMap<String, Vec<&'a Stored>>,
    monitors: HashMap<Uuid, Vec<&'a Stored>>,
    /// The same for the items that came by.
    named: HashSet<String>,
    placed: HashMap<Uuid, Uuid>,
}

impl<'a> Taken<'a> {
    fn by(services: impl Iterator<Item = &'a Stored>) -> Self {
        let mut taken = Self {
            names: HashMap::new(),
            monitors: HashMap::new(),
            named: HashSet::new(),
            placed: HashMap::new(),
        };

        for stored in services {
            let name = stored.service.name.trim().to_lowercase();
            taken.names.entry(name).or_default().push(stored);

            for member in stored.roles.iter().flat_map(|role| role.members.iter()) {
                taken.monitors.entry(member.monitor_id).or_default().push(stored);
            }
        }

        taken
    }

    /// Two services cannot share a name or a monitor. One that another gives up in the same run counts as taken: what
    /// becomes of it would depend on which of them is written first.
    fn check(&mut self, planner: &mut Planner<'_>, item: &ServiceItem, id: Uuid) {
        let head = &item.head;
        let name = head.name.trim().to_lowercase();
        let holder = |stored: Option<&Vec<&'a Stored>>| {
            let others = stored.into_iter().flatten();

            others.copied().find(|other| other.service.id != id)
        };

        if let Some(other) = holder(self.names.get(&name)) {
            let message = format!(
                "The service \"{}\" has this name already. To swap names, do it in two runs.",
                other.service.name
            );
            planner.conflicts.push(head.problem("name", Some("conflict"), message));
        }
        if !self.named.insert(name) {
            planner
                .problems
                .add(head.problem("name", None, "Another item has this name too."));
        }

        for (monitor, _) in item.roles.iter().flat_map(|role| &role.monitors) {
            let Some(monitor_id) = planner.references.known(Kind::Monitor, &monitor.key) else {
                continue;
            };

            if let Some(other) = holder(self.monitors.get(&monitor_id)) {
                let message = format!(
                    "The monitor {} is part of the service \"{}\" already. To move it, take it out in one run and add it in the next.",
                    monitor.key, other.service.name
                );
                planner
                    .conflicts
                    .push(head.problem_at(&monitor.path, Some("conflict"), message));
            }
            if *self.placed.entry(monitor_id).or_insert(id) != id {
                planner.problems.add(head.problem_at(
                    &monitor.path,
                    None,
                    "Another service in this document has this monitor too.",
                ));
            }
        }
    }
}

/// The settings an item asks for, or `None` when something is wrong with it that only shows next to the others.
fn settings(planner: &Planner<'_>, item: &ServiceItem, id: Uuid) -> Option<ServiceSettings> {
    let (problems, references) = (planner.problems, &planner.references);
    let head = &item.head;

    problems.none_in(|| {
        let roles = item.roles.iter().map(|role| {
            let member = |(monitor, is_primary): &(Reference, bool)| {
                let monitor_id = references.find(Kind::Monitor, monitor, head, problems)?;

                Some(MemberSettings {
                    monitor_id,
                    is_primary: *is_primary,
                })
            };
            let settings = RoleSettings {
                id: None,
                kind: role.kind,
                name: role.name.clone(),
                impact: role.impact,
                requirement: role.requirement,
                min_up: role.min_up,
                external: role.external,
                members: role.monitors.iter().filter_map(member).collect(),
            };
            let is_complete = settings.members.len() == role.monitors.len();

            if let Some((field, message)) = settings.problem().filter(|_| is_complete) {
                problems.add(head.problem_at(&format!("{}.{field}", role.path), None, message));
            }

            settings
        });
        let roles = roles.collect();
        let mut dependencies: Vec<DependencySettings> = Vec::new();

        for (other, impact) in &item.depends_on {
            let Some(service_id) = references.find(Kind::Service, other, head, problems) else {
                continue;
            };

            if service_id == id {
                problems.add(head.problem_at(&other.path, None, "A service cannot depend on itself."));
            } else if dependencies.iter().any(|earlier| earlier.service_id == service_id) {
                problems.add(head.problem_at(&other.path, None, "This service is listed twice."));
            }

            dependencies.push(DependencySettings {
                service_id,
                impact: *impact,
            });
        }

        Some(ServiceSettings {
            name: head.name.clone(),
            group: item.group.clone(),
            roles,
            dependencies,
            muted: item.muted,
            identity: identity(head, &planner.document.managed_by),
        })
    })
}

fn identity(head: &Head, managed_by: &ManagedBy) -> Identity {
    Identity {
        key: Some(Some(head.key.clone())),
        managed_by: Some(Some(managed_by.clone())),
    }
}

/// In what a new service differs from one that says as little as it can.
fn describe(wanted: &Wanted, name_of: &dyn Fn(Uuid) -> String) -> Vec<Change> {
    let mut changes = vec![Change::new("name", Value::Null, &wanted.name)];

    if let Some(id) = wanted.group_id {
        changes.push(Change::new("group", Value::Null, name_of(id)));
    }
    changes.push(Change::new(
        "roles",
        Value::Null,
        services::describe_roles(&wanted.roles, name_of),
    ));
    if !wanted.needs.is_empty() {
        let needs = services::describe_needs(&wanted.needs, name_of);

        changes.push(Change::new("depends_on", Value::Null, needs));
    }
    if wanted.is_muted {
        changes.push(Change::new("muted", Value::Null, true));
    }

    changes
}

/// Refuses services that depend on themselves through others. Only what comes of the document counts, so two services can
/// trade places in one run.
fn refuse_circles(planner: &Planner<'_>, mut needs: HashMap<Uuid, BTreeMap<Uuid, Impact>>) {
    // Whatever needs nothing is in no circle, and neither is what only needed that...
    let mut needed_by: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (id, others) in &needs {
        for other in others.keys() {
            needed_by.entry(*other).or_default().push(*id);
        }
    }
    let mut settled: Vec<Uuid> = needs
        .iter()
        .filter(|(_, others)| others.is_empty())
        .map(|(id, _)| *id)
        .collect();

    while let Some(id) = settled.pop() {
        needs.remove(&id);

        for user in needed_by.remove(&id).unwrap_or_default() {
            if let Some(others) = needs.get_mut(&user) {
                others.remove(&id);

                if others.is_empty() {
                    settled.push(user);
                }
            }
        }
    }

    let targets = planner.targets.of(Kind::Service);
    let document = planner.document;

    for (item, target) in document.services.iter().zip(targets) {
        let Some(id) = target.id().filter(|id| leads_back(&needs, *id)) else {
            continue;
        };

        if !needs[&id].contains_key(&id) {
            let message = "This service depends on itself through the services it depends on.";
            planner.problems.add(item.head.problem("depends_on", None, message));
        }
    }
}

fn leads_back(needs: &HashMap<Uuid, BTreeMap<Uuid, Impact>>, id: Uuid) -> bool {
    let mut seen = HashSet::new();
    let mut open: Vec<Uuid> = needs.get(&id).into_iter().flat_map(BTreeMap::keys).copied().collect();

    while let Some(other) = open.pop() {
        if other == id {
            return true;
        }
        if seen.insert(other) {
            open.extend(needs.get(&other).into_iter().flat_map(BTreeMap::keys));
        }
    }

    false
}
