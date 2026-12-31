//! A maintenance window as a document describes it.

use std::collections::{HashMap, HashSet};

use laravel::str::Uuid;
use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, civil};
use laravel::validation::InvalidInput;
use serde_json::Value;

use super::document::Kind;
use super::fields::{Fields, Place};
use super::item::{Head, Item, Reference, optional_text};
use super::plan::{Action, Comparison, Planner};
use crate::actions::changes::Change;
use crate::actions::coverage::{self, Carriers, Selection};
use crate::actions::identity::Identity;
use crate::actions::maintenance::{self, Author, MaintenanceSettings, Schedule, Wanted};
use crate::models::{DayOfWeek, Frequency, FrequencyKind, Label, Recurrence, Selector};

const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

pub struct WindowItem {
    head: Head,
    description: Option<String>,
    schedule: Schedule,
    all_monitors: bool,
    monitors: Vec<Reference>,
    selector: Option<SelectorItem>,
}

#[derive(Default)]
struct SelectorItem {
    path: String,
    tags: Option<Vec<Name>>,
    groups: Option<Vec<Name>>,
    environments: Option<Vec<Name>>,
    services: Option<Vec<Reference>>,
}

/// The name of a label, and where the document says it.
struct Name {
    path: String,
    name: String,
}

impl Item for WindowItem {
    const KIND: Kind = Kind::MaintenanceWindow;
    const FIELDS: &'static [&'static str] = &[
        "key",
        "adopt_id",
        "title",
        "description",
        "starts_at",
        "ends_at",
        "recurrence",
        "all_monitors",
        "monitors",
        "selector",
        "duration_minutes",
    ];
    const WITHOUT_DEFAULT: &'static [&'static str] = &["key", "adopt_id", "title", "duration_minutes"];

    fn read(place: &Place<'_>, fields: &Fields<'_>) -> Option<Self> {
        let head = Head::read(Self::KIND, place, fields, "title", 255);
        let shared = Shared::read(fields);

        if fields.names("duration_minutes") {
            fields.refuse::<()>(
                "duration_minutes",
                "Work that starts now is no part of a configuration, which would start it again each time. Give a start and an end.",
            );
        }

        let schedule = match shared.recurrence {
            Some(recurrence) => {
                // Those in the defaults may be meant for the windows that happen once...
                for name in ["starts_at", "ends_at"].into_iter().filter(|name| fields.names(name)) {
                    fields.refuse::<()>(name, "A window that repeats has a recurrence instead.");
                }

                Some(Schedule::Repeating(recurrence?))
            }
            None => {
                let starts_at = fields.required("starts_at", time);
                let ends_at = fields.required("ends_at", time);
                let schedule = Schedule::once(starts_at?, ends_at?);

                match schedule.parts() {
                    (starts_at, ends_at, _) if ends_at > starts_at => Some(schedule),
                    _ => fields.refuse("ends_at", "Must be after the start."),
                }
            }
        };

        if shared.all_monitors {
            let others = ["monitors", "selector"].into_iter();

            for name in others.filter(|name| fields.names(name) && !is_blank(fields, name)) {
                fields.refuse::<()>(name, "Leave this out of a window that covers all monitors.");
            }
        } else if shared.monitors.is_empty() && shared.selector.is_none() && is_blank(fields, "monitors") {
            fields.refuse::<()>("monitors", "Choose at least one monitor, or cover all of them.");
        }

        Some(Self {
            head: head?,
            description: shared.description,
            schedule: schedule?,
            all_monitors: shared.all_monitors,
            monitors: shared.monitors,
            selector: shared.selector.filter(|_| !shared.all_monitors),
        })
    }

    fn check_defaults(fields: &Fields<'_>) {
        Shared::read(fields);
        fields.nullable("starts_at", time);
        fields.nullable("ends_at", time);
    }

    fn head(&self) -> &Head {
        &self.head
    }
}

fn is_blank(fields: &Fields<'_>, name: &str) -> bool {
    fields.get(name).is_none_or(|place| match place.value {
        Value::Null => true,
        Value::Array(items) => items.is_empty(),
        _ => false,
    })
}

struct Shared {
    description: Option<String>,
    /// `Some(None)` is one that something is wrong with.
    recurrence: Option<Option<Recurrence>>,
    all_monitors: bool,
    monitors: Vec<Reference>,
    selector: Option<SelectorItem>,
}

impl Shared {
    fn read(fields: &Fields<'_>) -> Self {
        Self {
            description: optional_text(fields, "description", 2000),
            recurrence: fields.nullable("recurrence", |place| Some(recurrence(place))),
            all_monitors: fields.optional("all_monitors", Place::boolean).unwrap_or(false),
            monitors: fields
                .optional("monitors", |place| Reference::list(place, 5000))
                .unwrap_or_default(),
            selector: fields.nullable("selector", SelectorItem::read),
        }
    }
}

fn time(place: &Place<'_>) -> Option<Timestamp> {
    const MESSAGE: &str = "Must be a time such as 2030-01-31T22:00:00Z.";
    let time: Option<Timestamp> = place.word(MESSAGE)?.parse().ok();
    // From 1970 up to and including the year 9999...
    let time = time.filter(|time| (0..253_402_300_800).contains(&time.as_second()));

    time.or_else(|| place.refuse(MESSAGE))
}

fn recurrence(place: &Place<'_>) -> Option<Recurrence> {
    let fields = place.object(&[
        "frequency",
        "weekdays",
        "day_of_month",
        "start_time",
        "duration_minutes",
        "timezone",
        "until",
    ])?;
    let kind = fields.required("frequency", |place| place.choice(&["daily", "weekly", "monthly"]));
    let start_time = fields.required("start_time", |place| {
        const MESSAGE: &str = "Must be a time of day as HH:MM, such as 02:30.";
        let text = place.word(MESSAGE)?;
        let is_whole = text.len() == 5 && text.as_bytes()[2] == b':';
        let time: Option<civil::Time> = text.parse().ok().filter(|_| is_whole);

        time.or_else(|| place.refuse(MESSAGE))
    });
    let duration_minutes = fields.required("duration_minutes", |place| {
        place.integer(1..=i64::from(Recurrence::MAX_DURATION_MINUTES))
    });
    let timezone = fields.nullable("timezone", |place| {
        const MESSAGE: &str = "Must be the name of a time zone, such as Europe/London.";
        let name = place.word(MESSAGE)?;

        match TimeZone::get(name) {
            Ok(_) => Some(name.to_owned()),
            Err(_) => place.refuse(MESSAGE),
        }
    });
    let until = fields.nullable("until", |place| {
        const MESSAGE: &str = "Must be a date such as 2030-01-31.";
        let date: Option<civil::Date> = place.word(MESSAGE)?.parse().ok();

        date.or_else(|| place.refuse(MESSAGE))
    });
    let kind = kind?;

    for (name, its) in [
        ("weekdays", FrequencyKind::Weekly),
        ("day_of_month", FrequencyKind::Monthly),
    ] {
        if kind != its && fields.names(name) {
            fields.refuse::<()>(name, "Windows of this frequency have no such field.");
        }
    }

    let frequency = match kind {
        FrequencyKind::Daily => Some(Frequency::Daily),
        FrequencyKind::Weekly => {
            let weekdays = fields.required("weekdays", |place| match place.list(7)? {
                days if days.is_empty() => place.refuse("Name at least one."),
                days => {
                    let mut weekdays: Vec<DayOfWeek> = Vec::new();

                    for place in days {
                        let day = place.choice(WEEKDAYS)?;
                        if weekdays.contains(&day) {
                            return place.refuse("This day is listed twice.");
                        }
                        weekdays.push(day);
                    }

                    Some(weekdays)
                }
            });

            weekdays.map(|weekdays| Frequency::Weekly { weekdays })
        }
        FrequencyKind::Monthly => fields
            .required("day_of_month", |place| place.integer(1..=31))
            .map(|day_of_month| Frequency::Monthly { day_of_month }),
    };

    Some(Recurrence {
        frequency: frequency?,
        start_time: start_time?,
        duration_minutes: duration_minutes?,
        timezone: timezone.unwrap_or_else(|| "UTC".to_owned()),
        until,
    })
}

impl SelectorItem {
    fn read(place: &Place<'_>) -> Option<Self> {
        let fields = place.object(&["tags", "groups", "environments", "services"])?;
        // An empty list is a script whose variable was empty. Taken as no condition it would cover too much...
        let filled = |place: &Place<'_>| place.refuse::<()>("Name at least one, or leave this out.");
        let names = |name: &str| {
            let read = |place: Place<'_>| {
                Some(Name {
                    path: place.path.clone(),
                    name: place.name(255)?,
                })
            };

            fields.nullable(name, |place| {
                let names = place.list(coverage::MOST)?;
                if names.is_empty() {
                    filled(place);
                }

                Some(names.into_iter().filter_map(read).collect::<Vec<Name>>())
            })
        };
        let selector = Self {
            path: place.path.clone(),
            tags: names("tags"),
            groups: names("groups"),
            environments: names("environments"),
            services: fields.nullable("services", |place| {
                let services = Reference::list(place, coverage::MOST)?;
                if place.value.as_array().is_some_and(Vec::is_empty) {
                    filled(place);
                }

                Some(services)
            }),
        };
        let named = ["tags", "groups", "environments", "services"].into_iter();

        match named.filter(|name| fields.names(name)).count() {
            0 => place.refuse("Name tags, groups, environments or services to select by."),
            _ => Some(selector),
        }
    }
}

impl WindowItem {
    /// Whether it has to be known what the selector matches, as the work goes on right now.
    pub fn asks_who_matches(&self) -> bool {
        self.selector.is_some() && self.schedule.is_in_progress()
    }
}

/// Works out what becomes of the maintenance windows. This comes last, as they can cover anything else.
pub fn plan(planner: &mut Planner<'_>) -> laravel::Result<()> {
    let (document, snapshot) = (planner.document, planner.snapshot);
    let targets = planner.targets.of(Kind::MaintenanceWindow).to_vec();

    for (item, target) in document.windows.iter().zip(targets) {
        let stored = target.stored().and_then(|id| snapshot.windows.get(&id));
        let (Some(id), Some(settings)) = (target.id(), settings(planner, item)) else {
            continue;
        };
        let wanted = settings.wanted_of(stored);

        if !stored.is_some_and(|stored| wanted.schedule.is_plan_of(&stored.window))
            && let Err(error) = wanted.schedule.first_occurrence()
        {
            let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
                return Err(error);
            };
            for (field, messages) in invalid.errors() {
                for message in messages {
                    planner.problems.add(item.head.problem(field, None, message));
                }
            }
            continue;
        }

        let changes = {
            let name_of = |id| name(planner, stored.and_then(|stored| stored.window.selector.as_ref()), id);

            match stored {
                Some(stored) => maintenance::compare(stored, &wanted, &name_of),
                None => describe(&wanted, &name_of),
            }
        };
        let services = wanted
            .covers
            .selector
            .iter()
            .flat_map(|it| it.services.iter().flatten());
        let services = services.map(|service| (id, service.id));
        planner.uses.extend(services);
        planner
            .uses
            .extend(wanted.covers.monitor_ids.iter().map(|monitor_id| (id, *monitor_id)));

        if wanted.has_to_find_something(stored)
            && let (Some(selector), Some(selected)) = (&wanted.covers.selector, &item.selector)
            && wanted.covers.monitor_ids.is_empty()
        {
            planner
                .has_to_match
                .push((selector.clone(), item.head.clone(), selected.path.clone()));
        }
        planner.settle(
            |plan| &mut plan.windows,
            Comparison {
                head: &item.head,
                target,
                stored,
                wanted,
                changes,
                switched: None,
                not_compared: Vec::new(),
            },
        );
    }

    Ok(())
}

/// What to call something a window covers. A label that is gone goes by its last name.
fn name(planner: &Planner<'_>, selector: Option<&Selector>, id: Uuid) -> String {
    let last_name = || {
        let mut labels = selector?.fields().into_iter().flatten().flatten();

        labels.find(|label| label.id == id).map(|label| label.name.clone())
    };

    planner
        .name_if_known(id)
        .cloned()
        .or_else(last_name)
        .unwrap_or_else(|| id.to_string())
}

/// The settings an item asks for, or `None` when it names something that does not exist.
fn settings(planner: &Planner<'_>, item: &WindowItem) -> Option<MaintenanceSettings> {
    let head = &item.head;

    planner.problems.none_in(|| {
        let find = |monitor| planner.references.find(Kind::Monitor, monitor, head, planner.problems);

        Some(MaintenanceSettings {
            title: head.name.clone(),
            description: item.description.clone(),
            schedule: item.schedule.clone(),
            covers: Selection {
                all_monitors: item.all_monitors,
                monitor_ids: item.monitors.iter().filter_map(find).collect(),
                selector: item.selector.as_ref().map(|selector| selector.find(planner, head)),
            },
            identity: Identity {
                key: Some(Some(head.key.clone())),
                managed_by: Some(Some(planner.document.managed_by.clone())),
            },
            author: Author::default(),
        })
    })
}

impl SelectorItem {
    /// What it names, among what is stored and what the document makes.
    fn find(&self, planner: &Planner<'_>, head: &Head) -> Selector {
        let (labels, known) = (&planner.plan.labels, &planner.snapshot.known);
        let named = |names: &Option<Vec<Name>>, what: &str, find: &dyn Fn(&str) -> Option<Uuid>| {
            let mut found: Vec<Label> = Vec::new();

            for Name { path, name } in names.as_ref()? {
                match find(name) {
                    Some(id) if found.iter().any(|label| label.id == id) => {}
                    Some(id) => found.push(Label {
                        id,
                        name: planner.name(id),
                    }),
                    None => {
                        let message = format!("No {what} has this name.");
                        planner.problems.add(head.problem_at(path, None, message));
                    }
                }
            }

            Some(found)
        };

        Selector {
            tags: named(&self.tags, "tag", &|name| labels.tag(known, name)),
            groups: named(&self.groups, "group", &|name| labels.group(known, name)),
            environments: named(&self.environments, "environment", &|name| {
                labels.environment(known, name)
            }),
            services: self.services.as_ref().map(|services| {
                let find = |service| planner.references.find(Kind::Service, service, head, planner.problems);
                let mut ids: Vec<Uuid> = services.iter().filter_map(find).collect();
                let mut seen = HashSet::new();
                ids.retain(|id| seen.insert(*id));

                ids.into_iter()
                    .map(|id| Label {
                        id,
                        name: planner.service_names.get(&id).cloned().unwrap_or_default(),
                    })
                    .collect()
            }),
        }
    }
}

/// Refuses work that goes on right now over a selector that will match nothing: whoever plans it believes their
/// monitors are quiet, and hears otherwise from the alerts. This goes by what the document leaves behind.
pub fn check_matches(planner: &mut Planner<'_>) {
    if planner.has_to_match.is_empty() {
        return;
    }

    let deleted: HashSet<Uuid> = planner.plan.ids(Kind::Monitor, Action::Delete).into_iter().collect();
    let mut carriers = Carriers::new();
    let mut carry = |label_id: Uuid, monitor_id: Uuid| {
        if !deleted.contains(&monitor_id) {
            carriers.entry(label_id).or_default().insert(monitor_id);
        }
    };

    for (label_id, monitor_id) in &planner.snapshot.labelled {
        if !planner.labelled.contains_key(monitor_id) {
            carry(*label_id, *monitor_id);
        }
    }
    for (monitor_id, label_ids) in &planner.labelled {
        for label_id in label_ids {
            carry(*label_id, *monitor_id);
        }
    }
    let members: HashMap<Uuid, Vec<Uuid>> = planner.members();
    for (service_id, monitor_ids) in members {
        for monitor_id in monitor_ids {
            carry(service_id, monitor_id);
        }
    }

    for (selector, head, path) in &planner.has_to_match {
        if coverage::matched(selector, &carriers).is_empty() {
            let message = "No monitor matches the selector, so there is nothing to start maintenance on.";
            planner.problems.add(head.problem_at(path, None, message));
        }
    }
}

/// In what a new window differs from one that says as little as it can.
fn describe(wanted: &Wanted, name_of: &dyn Fn(Uuid) -> String) -> Vec<Change> {
    let covers = &wanted.covers;
    let mut changes = vec![Change::new("title", Value::Null, &wanted.title)];

    if wanted.description.is_some() {
        changes.push(Change::new("description", Value::Null, &wanted.description));
    }
    match wanted.schedule.parts() {
        (_, _, Some(recurrence)) => changes.push(Change::new("recurrence", Value::Null, recurrence)),
        (starts_at, ends_at, None) => {
            changes.push(Change::new("starts_at", Value::Null, starts_at));
            changes.push(Change::new("ends_at", Value::Null, ends_at));
        }
    }
    if covers.all_monitors {
        changes.push(Change::new("all_monitors", Value::Null, true));
    }
    if !covers.monitor_ids.is_empty() {
        let names = maintenance::sorted_names(&covers.monitor_ids, name_of);

        changes.push(Change::new("monitors", Value::Null, names));
    }
    if let Some(selector) = &covers.selector {
        let selector = maintenance::describe_selector(selector, name_of);

        changes.push(Change::new("selector", Value::Null, selector));
    }

    changes
}
