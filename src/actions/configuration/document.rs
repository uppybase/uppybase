//! What someone wants an installation to look like, as version 1 of the document says it. These types are its own: what
//! the rest of the API leaves to chance, such as an unknown field, is an error here.

use laravel::str::Uuid;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::fields::{Fields, Item, Place, Problem, Problems};
use super::monitors::{self, MonitorItem};
use crate::actions::identity;
use crate::models::ManagedBy;

pub const VERSION: i64 = 1;

/// The most items in all lists of a document together.
pub const MOST_ITEMS: usize = 5000;

/// What a document can hold, in the order it does. Later kinds refer to earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    NotificationChannel,
    Monitor,
    Service,
    StatusPage,
    MaintenanceWindow,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::NotificationChannel,
        Kind::Monitor,
        Kind::Service,
        Kind::StatusPage,
        Kind::MaintenanceWindow,
    ];

    /// How an answer names one.
    pub fn name(self) -> &'static str {
        match self {
            Kind::NotificationChannel => "notification_channel",
            Kind::Monitor => "monitor",
            Kind::Service => "service",
            Kind::StatusPage => "status_page",
            Kind::MaintenanceWindow => "maintenance_window",
        }
    }

    /// The list of a document that holds them.
    pub fn list(self) -> &'static str {
        match self {
            Kind::NotificationChannel => "notification_channels",
            Kind::Monitor => "monitors",
            Kind::Service => "services",
            Kind::StatusPage => "status_pages",
            Kind::MaintenanceWindow => "maintenance_windows",
        }
    }
}

pub struct Document {
    pub managed_by: ManagedBy,
    pub options: Options,
    /// The kinds the document has a list of, which may be empty. Others are left alone.
    pub kinds: Vec<Kind>,
    pub monitors: Vec<MonitorItem>,
}

pub struct Options {
    pub prune: Prune,
    pub max_prunes: usize,
    pub allow_empty: Vec<Kind>,
    pub adopt: Adopt,
    /// The fingerprint of the plan someone agreed to.
    pub expect: Option<String>,
}

/// What happens to records of this configuration that it no longer names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Prune {
    #[default]
    None,
    Pause,
    Delete,
}

/// Which records that something else keeps may be taken over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Adopt {
    #[default]
    None,
    /// Those that nothing keeps.
    Unmanaged,
    Any,
}

/// Why a document cannot be read any further.
pub enum Unreadable {
    Version,
    TooLarge(usize),
    /// Too much is wrong to look into the rest.
    Invalid,
}

const FIELDS: &[&str] = &[
    "version",
    "managed_by",
    "options",
    "defaults",
    "notification_channels",
    "monitors",
    "services",
    "status_pages",
    "maintenance_windows",
];

impl Document {
    /// Reads all of it and notes everything that is wrong. An item with a problem is left out of what it returns.
    pub fn read(sent: &Value, problems: &Problems) -> Result<Self, Unreadable> {
        let document = Place::new("", sent, problems)
            .object(FIELDS)
            .ok_or(Unreadable::Invalid)?;

        let version: Option<i64> = document.required("version", |place| place.integer(1..=i64::from(i32::MAX)));
        if version.is_some_and(|version| version != VERSION) {
            return Err(Unreadable::Version);
        }

        let count = Kind::ALL
            .iter()
            .filter_map(|kind| sent[kind.list()].as_array())
            .map(Vec::len)
            .sum();
        if count > MOST_ITEMS {
            return Err(Unreadable::TooLarge(count));
        }

        let managed_by = document.required("managed_by", managed_by);
        let options = match document.optional("options", |place| place.object(OPTIONS)) {
            Some(options) => Options::read(&options),
            None => Options::default(),
        };
        let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|kind| document.has(kind.list())).collect();
        for kind in kinds.iter().filter(|kind| **kind != Kind::Monitor) {
            document.refuse::<()>(kind.list(), NOT_YET);
        }
        let monitors = read_monitors(&document, problems);

        Ok(Self {
            managed_by: managed_by.ok_or(Unreadable::Invalid)?,
            options,
            kinds,
            monitors,
        })
    }

    pub fn manages(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }

    pub fn has_items(&self, kind: Kind) -> bool {
        match kind {
            Kind::Monitor => !self.monitors.is_empty(),
            _ => false,
        }
    }
}

const NOT_YET: &str = "This version of uppybase cannot apply these yet, only monitors.";

fn read_monitors(document: &Fields<'_>, problems: &Problems) -> Vec<MonitorItem> {
    let lists: &'static [&'static str] = &[
        "notification_channels",
        "monitors",
        "services",
        "status_pages",
        "maintenance_windows",
    ];
    let defaults = document.optional("defaults", |place| place.object(lists));
    let none = Map::new();
    let mut path = String::new();
    let mut of_monitors = &none;

    if let Some(defaults) = &defaults {
        for kind in Kind::ALL.into_iter().filter(|kind| *kind != Kind::Monitor) {
            if defaults.has(kind.list()) {
                defaults.refuse::<()>(kind.list(), NOT_YET);
            }
        }

        if let Some(place) = defaults.get(Kind::Monitor.list()) {
            monitors::check_defaults(&place);
            path.clone_from(&place.path);
            of_monitors = place.value.as_object().unwrap_or(&none);
        }
    }

    let items = document.optional(Kind::Monitor.list(), |place| place.list(MOST_ITEMS));
    let items: Vec<MonitorItem> = items
        .unwrap_or_default()
        .into_iter()
        .filter_map(|place| {
            let key = place.value["key"].as_str().filter(|key| identity::is_key(key));
            let place = place.of(Item {
                kind: Kind::Monitor.name(),
                key,
            });

            problems.none_in(|| MonitorItem::read(&place, &path, of_monitors))
        })
        .collect();

    refuse_doubles(&items, problems);

    items
}

/// Two items cannot be one record.
fn refuse_doubles(items: &[MonitorItem], problems: &Problems) {
    let mut keys = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    let refuse = |item: &MonitorItem, field: &str, message: &str| {
        problems.add(Problem {
            path: format!("{}.{field}", item.path),
            kind: Some(Kind::Monitor.name()),
            key: Some(item.key.clone()),
            code: None,
            message: message.to_owned(),
        });
    };

    for item in items {
        if !keys.insert(&item.key) {
            refuse(item, "key", "Another item has this key too.");
        }

        if item.adopt_id.is_some_and(|id| !ids.insert(id)) {
            refuse(item, "adopt_id", "Another item adopts this record too.");
        }
    }
}

pub fn key(place: &Place<'_>) -> Option<String> {
    let key = place.word(identity::PROBLEM)?;

    match identity::is_key(key) {
        true => Some(key.to_owned()),
        false => place.refuse(identity::PROBLEM),
    }
}

pub fn adopt_id(fields: &Fields<'_>) -> Option<Uuid> {
    fields.optional("adopt_id", Place::id)
}

fn managed_by(place: &Place<'_>) -> Option<ManagedBy> {
    let fields = place.object(&["tool", "scope"])?;
    let is_name = |tool: &String| {
        tool.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    let tool = fields.required("tool", |place| {
        let tool = place.filled(32)?;

        match is_name(&tool) {
            true => Some(tool),
            false => place.refuse("A tool's name holds letters, digits, dots, dashes and underscores."),
        }
    });
    let scope = fields.nullable("scope", |place| place.text(128));

    Some(ManagedBy {
        tool: tool?,
        scope: scope.filter(|scope| !scope.is_empty()),
    })
}

const OPTIONS: &[&str] = &["prune", "max_prunes", "allow_empty", "adopt", "expect"];

impl Default for Options {
    fn default() -> Self {
        Self {
            prune: Prune::default(),
            max_prunes: 20,
            allow_empty: Vec::new(),
            adopt: Adopt::default(),
            expect: None,
        }
    }
}

impl Options {
    fn read(fields: &Fields<'_>) -> Self {
        let kind = |place: &Place<'_>| {
            let message = format!("Must be one of {}.", Kind::ALL.map(Kind::list).join(", "));
            let name = place.word(&message)?;
            let kind = Kind::ALL.into_iter().find(|kind| name == kind.list());

            kind.or_else(|| place.refuse(message))
        };
        let allow_empty = fields.optional("allow_empty", |place| {
            Some(place.list(Kind::ALL.len())?.iter().filter_map(kind).collect())
        });
        let most = i64::try_from(MOST_ITEMS).unwrap_or(i64::MAX);

        Self {
            prune: fields
                .optional("prune", |place| place.choice(&["none", "pause", "delete"]))
                .unwrap_or_default(),
            max_prunes: fields
                .optional("max_prunes", |place| place.integer(0..=most))
                .unwrap_or(20),
            allow_empty: allow_empty.unwrap_or_default(),
            adopt: fields
                .optional("adopt", |place| place.choice(&["none", "unmanaged", "any"]))
                .unwrap_or_default(),
            expect: fields.nullable("expect", |place| place.text(200)),
        }
    }
}
