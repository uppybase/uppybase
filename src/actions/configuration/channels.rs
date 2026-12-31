//! A notification channel as a document describes it.

use std::collections::{HashMap, HashSet};

use laravel::str::Uuid;
use laravel::validation::InvalidInput;
use serde_json::Value;

use super::document::Kind;
use super::fields::{Fields, Place};
use super::item::{Head, Item, Purpose, Reference, SecretProblem, Sent, read_secret};
use super::plan::{Comparison, Planner, switching};
use super::references::Target;
use crate::actions::changes::Change;
use crate::actions::identity::Identity;
use crate::actions::notification_channels::{
    self, ChannelSettings, Destination, STANDARD_ATTEMPTS, STANDARD_LIMIT, Wanted, parts, without_credentials,
};
use crate::models::{ChannelKind, ManagedBy, NotificationChannel, RateLimit};

const KINDS: &[&str] = &[
    "email",
    "slack",
    "discord",
    "telegram",
    "teams",
    "ntfy",
    "pagerduty",
    "webhook",
    "gotify",
    "mattermost",
    "google_chat",
    "pushover",
    "matrix",
    "apprise",
];

const DESTINATION: &[&str] = &[
    "to",
    "webhook_url",
    "url",
    "bot_token",
    "chat_id",
    "topic",
    "access_token",
    "routing_key",
    "user_key",
    "device",
    "emergency",
    "homeserver",
    "room_id",
    "config_key",
    "tags",
    "username",
    "password",
];

pub struct ChannelItem {
    head: Head,
    kind: ChannelKind,
    open: Open,
    secrets: Vec<Secret>,
    rate_limit: Option<RateLimit>,
    retry_attempts: i16,
    backup: Option<Reference>,
    enabled: Option<bool>,
}

struct Secret {
    field: &'static str,
    value: Option<String>,
    sent: Sent,
}

/// The fields of a destination that anyone may read back.
#[derive(Clone, Default)]
struct Open {
    to: Option<String>,
    url: Option<String>,
    homeserver: Option<String>,
    chat_id: Option<String>,
    topic: Option<String>,
    device: Option<String>,
    emergency: Option<bool>,
    room_id: Option<String>,
    tags: Option<String>,
    /// `Some(None)` says there is none, where `None` says nothing about it.
    username: Option<Option<String>>,
}

impl Item for ChannelItem {
    const KIND: Kind = Kind::NotificationChannel;
    const FIELDS: &'static [&'static str] = &[
        "key",
        "adopt_id",
        "name",
        "kind",
        "enabled",
        "rate_limit",
        "retry_attempts",
        "backup_channel",
        "to",
        "webhook_url",
        "url",
        "bot_token",
        "chat_id",
        "topic",
        "access_token",
        "routing_key",
        "user_key",
        "device",
        "emergency",
        "homeserver",
        "room_id",
        "config_key",
        "tags",
        "username",
        "password",
    ];
    const WITHOUT_DEFAULT: &'static [&'static str] = &["key", "adopt_id", "name"];

    fn read(place: &Place<'_>, fields: &Fields<'_>) -> Option<Self> {
        let head = Head::read(Self::KIND, place, fields, "name", 255);
        let kind: Option<ChannelKind> = fields.required("kind", |place| place.choice(KINDS));
        let rest = Shared::read(fields);
        let kind = kind?;
        let (open, secrets) = read_destination(fields, kind);

        for name in DESTINATION.iter().filter(|name| !counts(kind, name)) {
            // The defaults may be meant for channels of another kind...
            if fields.names(name) {
                fields.refuse::<()>(name, "Channels of this kind have no such field.");
            }
        }

        Some(Self {
            head: head?,
            kind,
            open,
            secrets,
            rate_limit: rest.rate_limit,
            retry_attempts: rest.retry_attempts,
            backup: rest.backup,
            enabled: rest.enabled,
        })
    }

    fn check_defaults(fields: &Fields<'_>) {
        Shared::read(fields);
        let _: Option<ChannelKind> = fields.optional("kind", |place| place.choice(KINDS));
    }

    fn head(&self) -> &Head {
        &self.head
    }
}

struct Shared {
    rate_limit: Option<RateLimit>,
    retry_attempts: i16,
    backup: Option<Reference>,
    enabled: Option<bool>,
}

impl Shared {
    fn read(fields: &Fields<'_>) -> Self {
        let limit = |place: &Place<'_>| {
            let fields = place.object(&["count", "window_seconds"])?;
            let count = fields.required("count", |place| place.integer(1..=10_000));
            let window_seconds = fields.required("window_seconds", |place| place.integer(60..=86_400));

            Some(RateLimit {
                count: count?,
                window_seconds: window_seconds?,
            })
        };

        Self {
            rate_limit: match fields.has("rate_limit") {
                true => fields.nullable("rate_limit", limit),
                false => Some(STANDARD_LIMIT),
            },
            retry_attempts: fields
                .optional("retry_attempts", |place| place.integer(1..=5))
                .unwrap_or(STANDARD_ATTEMPTS),
            backup: fields.nullable("backup_channel", Reference::read),
            enabled: fields.optional("enabled", Place::boolean),
        }
    }
}

/// Whether channels of this kind have the field.
fn counts(kind: ChannelKind, field: &str) -> bool {
    let fields: &[&str] = match kind {
        ChannelKind::Email => &["to"],
        ChannelKind::Slack
        | ChannelKind::Discord
        | ChannelKind::Teams
        | ChannelKind::Mattermost
        | ChannelKind::GoogleChat => &["webhook_url"],
        ChannelKind::Telegram => &["bot_token", "chat_id"],
        ChannelKind::Ntfy => &["url", "topic", "access_token"],
        ChannelKind::Pagerduty => &["routing_key"],
        ChannelKind::Webhook => &["url"],
        ChannelKind::Gotify => &["url", "access_token"],
        ChannelKind::Pushover => &["access_token", "user_key", "device", "emergency"],
        ChannelKind::Matrix => &["homeserver", "room_id", "access_token"],
        ChannelKind::Apprise => &["url", "config_key", "tags", "username", "password"],
    };

    fields.contains(&field)
}

/// The fields that nobody can read back, and whether there may be none.
fn secrets_of(kind: ChannelKind) -> &'static [(&'static str, bool)] {
    match kind {
        ChannelKind::Email => &[],
        ChannelKind::Slack
        | ChannelKind::Discord
        | ChannelKind::Teams
        | ChannelKind::Mattermost
        | ChannelKind::GoogleChat => &[("webhook_url", false)],
        ChannelKind::Telegram => &[("bot_token", false)],
        ChannelKind::Ntfy => &[("access_token", true)],
        ChannelKind::Pagerduty => &[("routing_key", false)],
        ChannelKind::Webhook => &[("url", false)],
        ChannelKind::Gotify | ChannelKind::Matrix => &[("access_token", false)],
        ChannelKind::Pushover => &[("access_token", false), ("user_key", false)],
        ChannelKind::Apprise => &[("config_key", false), ("password", true)],
    }
}

fn read_destination(fields: &Fields<'_>, kind: ChannelKind) -> (Open, Vec<Secret>) {
    let mut open = Open::default();
    let mut secrets = Vec::new();

    for (name, is_optional) in secrets_of(kind) {
        let most = match *name {
            "webhook_url" | "url" => 2048,
            "config_key" => 128,
            _ => 255,
        };
        let (value, sent) = read_secret(fields, name, *is_optional, most);
        if let Some(place) = fields.get(name).filter(|_| value.is_some()) {
            check_secret(&place, name);
        }
        secrets.push(Secret {
            field: name,
            value,
            sent,
        });
    }

    for name in DESTINATION.iter().filter(|name| counts(kind, name)) {
        if secrets.iter().any(|secret| secret.field == *name) {
            continue;
        }

        let server = |place: &Place<'_>| place.url(&["http", "https"]);
        let word = |char: char| char.is_ascii_alphanumeric() || "_-".contains(char);

        match *name {
            "to" => {
                open.to = fields.required(name, |place| {
                    let address = place.filled(255)?;

                    match address.parse::<lettre::Address>().is_ok() {
                        true => Some(address),
                        false => place.refuse("Must be an email address."),
                    }
                });
            }
            "url" if kind == ChannelKind::Ntfy => open.url = fields.nullable(name, server),
            "url" => open.url = fields.required(name, server),
            "homeserver" => open.homeserver = fields.required(name, server),
            "chat_id" => open.chat_id = fields.required(name, |place| place.filled(255)),
            "room_id" => open.room_id = fields.required(name, |place| place.filled(255)),
            "topic" => {
                open.topic = fields.required(name, |place| {
                    place.text_of(64, word, "A topic holds letters, digits, dashes and underscores.")
                });
            }
            "device" => {
                open.device = fields.nullable(name, |place| {
                    place.text_of(25, word, "A device name holds letters, digits, dashes and underscores.")
                });
            }
            "emergency" => open.emergency = fields.optional(name, Place::boolean),
            "tags" => {
                let is_allowed = |char: char| char.is_ascii_alphanumeric() || " ,_:+&|-".contains(char);

                open.tags = fields.nullable(name, |place| {
                    place.text_of(
                        255,
                        is_allowed,
                        "Tags hold letters, digits, dashes and underscores, with a comma or space between them.",
                    )
                });
            }
            "username" => {
                open.username = fields.has(name).then(|| {
                    fields.nullable(name, |place| {
                        place.text_of(255, |char| char != ':', "A username cannot hold a colon.")
                    })
                });
            }
            _ => {}
        }
    }

    (open, secrets)
}

fn check_secret(place: &Place<'_>, name: &str) {
    match name {
        "webhook_url" | "url" => {
            place.url(&["http", "https"]);
        }
        "config_key" => {
            let is_allowed = |char: char| char.is_ascii_alphanumeric() || "_-".contains(char);

            place.text_of(
                128,
                is_allowed,
                "A configuration key holds letters, digits, dashes and underscores.",
            );
        }
        _ => {}
    }
}

/// Something to put where a secret goes that nobody told, and that passes for one.
fn placeholder(kind: ChannelKind, field: &str) -> String {
    match (kind, field) {
        (ChannelKind::GoogleChat, _) => "https://chat.googleapis.com/unknown".to_owned(),
        (_, "webhook_url" | "url") => "https://unknown.invalid".to_owned(),
        (ChannelKind::Pushover, _) => "0".repeat(30),
        _ => "unknown".to_owned(),
    }
}

/// The address without a login, for whoever may not find out which one is stored.
fn shown(url: String, purpose: Purpose) -> String {
    match purpose {
        Purpose::PreviewBlind => without_credentials(&url),
        _ => url,
    }
}

impl ChannelItem {
    /// The destination this asks for, with the secrets it leaves out taken from the stored one as far as they still go to
    /// the same place.
    fn destination(
        &self,
        stored: Option<&NotificationChannel>,
        purpose: Purpose,
    ) -> Result<Destination, SecretProblem> {
        let known = stored
            .filter(|stored| stored.kind == self.kind)
            .map(|stored| parts(&stored.config))
            .unwrap_or_default();
        let known = |field: &str| known.iter().find(|part| part.field == field);
        let open = self.open.clone();
        let mut destination = Destination {
            to: open.to,
            url: open.url.map(|url| shown(url, purpose)),
            homeserver: open.homeserver.map(|url| shown(url, purpose)),
            chat_id: open.chat_id,
            topic: open.topic,
            device: open.device,
            emergency: open.emergency,
            room_id: open.room_id,
            tags: open.tags,
            username: open.username.unwrap_or_else(|| {
                known("username")
                    .and_then(|part| part.shown.as_str())
                    .map(str::to_owned)
            }),
            ..Destination::default()
        };

        for Secret { field, value, sent } in &self.secrets {
            let stored = || known(field).and_then(|part| part.secret.clone());
            let value = match sent {
                Sent::Value => value.clone(),
                Sent::Null => None,
                Sent::Unknown if purpose == Purpose::Apply => return Err(SecretProblem::unknown(*field)),
                Sent::Unknown => Some(stored().unwrap_or_else(|| placeholder(self.kind, field))),
                // The rest is up to what keeps secrets for everyone...
                Sent::Nothing if matches!(*field, "webhook_url" | "url" | "routing_key") => stored(),
                Sent::Nothing => continue,
            };

            match *field {
                "webhook_url" => destination.webhook_url = value,
                "url" => destination.url = value,
                "bot_token" => destination.bot_token = value,
                "routing_key" => destination.routing_key = value,
                "user_key" => destination.user_key = value,
                "config_key" => destination.config_key = value,
                "access_token" => destination.access_token = Some(value),
                _ => destination.password = Some(value),
            }
        }

        Ok(destination)
    }

    fn not_compared(&self, purpose: Purpose) -> Vec<String> {
        let secrets = self
            .secrets
            .iter()
            .filter(|secret| purpose.leaves_out(secret.sent))
            .map(|secret| secret.field);
        let servers = [("url", &self.open.url), ("homeserver", &self.open.homeserver)];
        let logins = servers.into_iter().filter(|(_, url)| {
            let hides_something = url.as_ref().is_some_and(|url| without_credentials(url) != **url);

            purpose == Purpose::PreviewBlind && hides_something
        });

        secrets
            .chain(logins.map(|(field, _)| field))
            .map(str::to_owned)
            .collect()
    }

    fn settings(&self, managed_by: &ManagedBy, destination: Destination, backup_id: Option<Uuid>) -> ChannelSettings {
        ChannelSettings {
            name: self.head.name.clone(),
            kind: self.kind,
            enabled: self.enabled,
            destination: Some(destination),
            rate_limit: Some(self.rate_limit),
            retry_attempts: Some(self.retry_attempts),
            backup_channel_id: Some(backup_id),
            keeps_secrets: true,
            identity: Identity {
                key: Some(Some(self.head.key.clone())),
                managed_by: Some(Some(managed_by.clone())),
            },
        }
    }
}

/// Works out what becomes of the channels.
pub fn plan(planner: &mut Planner<'_>) -> laravel::Result<()> {
    let document = planner.document;
    let targets = planner.targets.of(Kind::NotificationChannel).to_vec();
    let mut backups: HashMap<Uuid, Uuid> = planner
        .snapshot
        .channels
        .values()
        .filter_map(|channel| Some((channel.id, channel.backup_channel_id?)))
        .collect();

    for (item, target) in document.channels.iter().zip(&targets) {
        let Some(id) = target.id() else {
            continue;
        };
        let backup_id = item.backup.as_ref().map(|backup| {
            planner
                .references
                .find(Kind::NotificationChannel, backup, &item.head, planner.problems)
        });

        match backup_id.flatten() {
            Some(backup_id) => backups.insert(id, backup_id),
            None => backups.remove(&id),
        };
    }

    for (item, target) in document.channels.iter().zip(targets) {
        if let Some(id) = target.id() {
            if leads_back(&backups, id) {
                let message = match backups.get(&id) == Some(&id) {
                    true => "A channel cannot be its own backup.",
                    false => "The backups of this channel lead back to it.",
                };
                planner.problems.add(item.head.problem("backup_channel", None, message));
            }

            plan_one(planner, item, target, backups.get(&id).copied())?;
        }
    }

    Ok(())
}

fn leads_back(backups: &HashMap<Uuid, Uuid>, id: Uuid) -> bool {
    let mut seen = HashSet::new();
    let mut next = backups.get(&id);

    while let Some(backup) = next.filter(|backup| seen.insert(**backup)) {
        if *backup == id {
            return true;
        }
        next = backups.get(backup);
    }

    false
}

fn plan_one(
    planner: &mut Planner<'_>,
    item: &ChannelItem,
    target: Target,
    backup_id: Option<Uuid>,
) -> laravel::Result<()> {
    let snapshot = planner.snapshot;
    let stored = target.stored().and_then(|id| snapshot.channels.get(&id));
    let destination = match item.destination(stored, planner.purpose) {
        Ok(destination) => destination,
        Err(wrong) => {
            planner
                .problems
                .add(item.head.problem(&wrong.field, wrong.code, wrong.message));

            return Ok(());
        }
    };
    let settings = item.settings(&planner.document.managed_by, destination, backup_id);
    let wanted = match settings.wanted(stored) {
        Ok(wanted) => wanted,
        Err(error) => {
            let Some(invalid) = error.downcast_ref::<InvalidInput>() else {
                return Err(error);
            };
            for (field, messages) in invalid.errors() {
                for message in messages {
                    planner.problems.add(item.head.problem(field, None, message));
                }
            }

            return Ok(());
        }
    };

    let name_of = |id| planner.references.name(id);
    let changes = match stored {
        Some(stored) => notification_channels::compare(stored, &wanted, &name_of),
        None => describe(&wanted, &name_of),
    };
    planner.uses.extend(target.id().zip(backup_id));
    planner.settle(
        |plan| &mut plan.channels,
        Comparison {
            head: &item.head,
            target,
            stored,
            wanted,
            changes,
            switched: stored.and_then(|stored| {
                switching(
                    "enabled",
                    stored.enabled,
                    false,
                    stored.pruned_at.is_some(),
                    item.enabled,
                )
            }),
            not_compared: item.not_compared(planner.purpose),
        },
    );

    Ok(())
}

/// In what a new channel differs from one that says as little as it can.
fn describe(wanted: &Wanted, name_of: &dyn Fn(Uuid) -> String) -> Vec<Change> {
    let mut changes = vec![
        Change::new("name", Value::Null, &wanted.name),
        Change::new("kind", Value::Null, wanted.kind),
    ];

    if wanted.rate_limit != Some(STANDARD_LIMIT) {
        changes.push(Change::new("rate_limit", Value::Null, wanted.rate_limit));
    }
    if wanted.retry_attempts != STANDARD_ATTEMPTS {
        changes.push(Change::new("retry_attempts", Value::Null, wanted.retry_attempts));
    }
    if let Some(id) = wanted.backup_channel_id {
        changes.push(Change::new("backup_channel", Value::Null, name_of(id)));
    }
    if !wanted.enabled {
        changes.push(Change::new("enabled", Value::Null, false));
    }

    let parts = parts(&wanted.config);
    let is_default = |field: &str, shown: &Value| match field {
        "emergency" => *shown == Value::Bool(false),
        "url" => wanted.kind == ChannelKind::Ntfy && *shown == notification_channels::NTFY,
        _ => false,
    };
    let own: Vec<_> = parts
        .into_iter()
        .filter(|part| part.secret.is_some() || !is_default(part.field, &part.shown))
        .collect();
    changes.extend(notification_channels::compare_parts(&[], &own));

    changes
}
