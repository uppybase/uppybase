//! What someone wants an installation to look like, as version 1 of the document says it. These types are its own: what
//! the rest of the API leaves to chance, such as an unknown field, is an error here.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::channels::ChannelItem;
use super::fields::{self as about, Fields, Place, Problems};
use super::item::{Head, Item};
use super::monitors::MonitorItem;
use super::pages::PageItem;
use super::services::ServiceItem;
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

    /// How a sentence names one.
    pub fn called(self) -> String {
        self.name().replace('_', " ")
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
    pub channels: Vec<ChannelItem>,
    pub monitors: Vec<MonitorItem>,
    pub services: Vec<ServiceItem>,
    pub pages: Vec<PageItem>,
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
        for kind in kinds.iter().filter(|kind| !KNOWN.contains(kind)) {
            document.refuse::<()>(kind.list(), NOT_YET);
        }
        let defaults = document.optional("defaults", |place| place.object(LISTS));
        for kind in Kind::ALL.iter().filter(|kind| !KNOWN.contains(kind)) {
            if let Some(defaults) = defaults.as_ref().filter(|defaults| defaults.has(kind.list())) {
                defaults.refuse::<()>(kind.list(), NOT_YET);
            }
        }
        let lists = Lists {
            document: &document,
            defaults: defaults.as_ref(),
            problems,
        };
        let (channels, monitors) = (lists.read(), lists.read());
        let (services, pages) = (lists.read(), lists.read());

        Ok(Self {
            managed_by: managed_by.ok_or(Unreadable::Invalid)?,
            options,
            kinds,
            channels,
            monitors,
            services,
            pages,
        })
    }

    pub fn manages(&self, kind: Kind) -> bool {
        self.kinds.contains(&kind)
    }

    /// What the items of this kind are about, in the order of the document.
    pub fn heads(&self, kind: Kind) -> Vec<&Head> {
        fn all<I: Item>(items: &[I]) -> Vec<&Head> {
            items.iter().map(Item::head).collect()
        }

        match kind {
            Kind::NotificationChannel => all(&self.channels),
            Kind::Monitor => all(&self.monitors),
            Kind::Service => all(&self.services),
            Kind::StatusPage => all(&self.pages),
            _ => Vec::new(),
        }
    }
}

const KNOWN: &[Kind] = &[
    Kind::NotificationChannel,
    Kind::Monitor,
    Kind::Service,
    Kind::StatusPage,
];

const NOT_YET: &str = "This version of uppybase cannot apply these yet.";

const LISTS: &[&str] = &[
    "notification_channels",
    "monitors",
    "services",
    "status_pages",
    "maintenance_windows",
];

struct Lists<'a> {
    document: &'a Fields<'a>,
    defaults: Option<&'a Fields<'a>>,
    problems: &'a Problems,
}

impl Lists<'_> {
    fn read<I: Item>(&self) -> Vec<I> {
        let list = I::KIND.list();
        let none = Map::new();
        let place = self.defaults.and_then(|defaults| defaults.get(list));
        let (mut path, mut defaults) = ("", &none);

        if let Some(place) = &place {
            path = &place.path;
            defaults = place.value.as_object().unwrap_or(&none);

            if let Some(fields) = place.object(I::FIELDS) {
                for name in I::WITHOUT_DEFAULT.iter().filter(|name| fields.has(name)) {
                    fields.refuse::<()>(name, "This field cannot have a default.");
                }
                I::check_defaults(&fields);
            }
        }

        let items = self.document.optional(list, |place| place.list(MOST_ITEMS));
        let items: Vec<I> = items
            .unwrap_or_default()
            .into_iter()
            .filter_map(|place| {
                let key = place.value["key"].as_str().filter(|key| identity::is_key(key));
                let place = place.of(about::Item {
                    kind: I::KIND.name(),
                    key,
                });

                self.problems.none_in(|| {
                    let fields = place.object(I::FIELDS)?.or(path, defaults);

                    I::read(&place, &fields)
                })
            })
            .collect();

        self.refuse_doubles(&items);

        items
    }

    /// Two items cannot be one record.
    fn refuse_doubles<I: Item>(&self, items: &[I]) {
        let mut keys = HashSet::new();
        let mut ids = HashSet::new();

        for head in items.iter().map(Item::head) {
            if !keys.insert(&head.key) {
                self.problems
                    .add(head.problem("key", None, "Another item has this key too."));
            }

            if head.adopt_id.is_some_and(|id| !ids.insert(id)) {
                self.problems
                    .add(head.problem("adopt_id", None, "Another item adopts this record too."));
            }
        }
    }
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
