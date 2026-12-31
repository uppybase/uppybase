//! A monitor as a document describes it.

use std::collections::BTreeSet;

use laravel::str::Uuid;
use serde_json::{Map, Value};

use super::document::{adopt_id, key};
use super::fields::{Fields, Place};
use crate::actions::domains;
use crate::actions::heartbeats::{GRACE, LONGEST_INTERVAL, MAX_RUN};
use crate::actions::identity::Identity;
use crate::actions::monitor_changes::{self, Change, Known};
use crate::actions::monitors::MonitorSettings;
use crate::actions::tags::TagChoice;
use crate::models::{
    CronSchedule, HttpAuth, HttpHeader, HttpProbe, JsonAssertion, JsonOperator, ManagedBy, Monitor, Probe, ProbeKind,
    PushProbe, StatusRange, is_same_server,
};

const FIELDS: &[&str] = &[
    "key",
    "adopt_id",
    "name",
    "probe",
    "interval_seconds",
    "timeout_seconds",
    "retries",
    "retry_interval_seconds",
    "reminder_minutes",
    "degraded_after_ms",
    "certificate_warning_days",
    "inverted",
    "tags",
    "group",
    "environment",
    "alert_all_channels",
    "notification_channels",
    "paused",
];

// What version 1 of the document gives a monitor that says nothing about it. These never change.
const INTERVAL: i32 = 60;
const TIMEOUT: i32 = 10;
const RETRIES: i32 = 2;
const RETRY_INTERVAL: i32 = 15;

/// What sets one monitor apart from the others, so it makes no sense for all of them.
const WITHOUT_DEFAULT: &[&str] = &["key", "adopt_id", "name", "probe"];

pub struct MonitorItem {
    pub path: String,
    pub key: String,
    pub adopt_id: Option<Uuid>,
    pub name: String,
    probe: Probe,
    secrets: Vec<(Secret, Sent)>,
    interval_seconds: i32,
    timeout_seconds: i32,
    retries: i32,
    retry_interval_seconds: Option<i32>,
    reminder_minutes: Option<i32>,
    degraded_after_ms: Option<i32>,
    certificate_warning_days: Option<i32>,
    inverted: bool,
    pub tags: Vec<String>,
    pub group: Option<String>,
    pub environment: Option<String>,
    /// `None` alerts every channel.
    pub channels: Option<Vec<Reference>>,
    pub paused: Option<bool>,
}

/// The key of something else, and where the document says it.
pub struct Reference {
    pub path: String,
    pub key: String,
}

/// Where a probe has a secret.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Secret {
    Header(usize),
    Password,
    Token,
}

/// What a document says about a secret.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sent {
    /// The stored one stays.
    Nothing,
    Value,
    /// There should be none.
    Null,
    /// There is one, but whoever sent this does not know it.
    Unknown,
}

/// What a caller may learn, and what it asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// A plan for a key that may only read. It says nothing that depends on a stored secret.
    PreviewBlind,
    Preview,
    Apply,
}

/// Why a secret of an item cannot be used.
pub struct SecretProblem {
    pub field: String,
    pub code: Option<&'static str>,
    pub message: &'static str,
}

impl MonitorItem {
    pub fn read<'a>(place: &Place<'a>, defaults_path: &'a str, defaults: &'a Map<String, Value>) -> Option<Self> {
        let fields = place.object(FIELDS)?.or(defaults_path, defaults);
        let key = fields.required("key", key);
        let adopt_id = adopt_id(&fields);
        let name = fields.required("name", |place| place.name(255));
        let probe = fields.required("probe", read_probe);
        let kind = probe.as_ref().map(|(probe, _)| probe.kind());
        let rest = Shared::read(&fields, kind);
        let (probe, secrets) = probe?;

        Some(Self {
            path: place.path.clone(),
            key: key?,
            adopt_id,
            name: name?,
            probe,
            secrets,
            interval_seconds: rest.interval_seconds,
            timeout_seconds: rest.timeout_seconds,
            retries: rest.retries,
            retry_interval_seconds: rest.retry_interval_seconds,
            reminder_minutes: rest.reminder_minutes,
            degraded_after_ms: rest.degraded_after_ms,
            certificate_warning_days: rest.certificate_warning_days,
            inverted: rest.inverted,
            tags: rest.tags,
            group: rest.group,
            environment: rest.environment,
            channels: rest.channels,
            paused: rest.paused,
        })
    }

    /// The settings this asks for. What it leaves out is the default, except for a few things that are kept as they are:
    /// secrets, which nobody can read back, and whether the monitor is paused.
    pub fn settings(&self, managed_by: &ManagedBy, probe: Probe, channel_ids: Option<Vec<Uuid>>) -> MonitorSettings {
        let tags = self.tags.iter().map(|name| TagChoice {
            name: name.clone(),
            color: None,
        });

        MonitorSettings {
            name: self.name.clone(),
            probe,
            interval_seconds: self.interval_seconds,
            timeout_seconds: self.timeout_seconds,
            retries: self.retries,
            retry_interval_seconds: self.retry_interval_seconds,
            reminder_minutes: self.reminder_minutes,
            degraded_after_ms: self.degraded_after_ms,
            certificate_warning_days: self.certificate_warning_days,
            inverted: self.inverted,
            tags: Some(tags.collect()),
            group: Some(self.group.clone()),
            environment: Some(self.environment.clone()),
            alert_all_channels: Some(channel_ids.is_none()),
            notification_channel_ids: channel_ids,
            paused: self.paused,
            identity: Identity {
                key: Some(Some(self.key.clone())),
                managed_by: Some(Some(managed_by.clone())),
            },
        }
    }

    /// The probe with the secrets it leaves out taken from the stored one, as far as they still go to the same place.
    pub fn probe(&self, stored: Option<&Monitor>, purpose: Purpose) -> Result<Probe, SecretProblem> {
        let Probe::Http(mut http) = self.probe.clone() else {
            return Ok(self.probe.clone());
        };
        let known = match stored.map(|stored| &*stored.probe) {
            Some(Probe::Http(known)) => Some(known),
            _ => None,
        };

        for (secret, sent) in &self.secrets {
            match sent {
                Sent::Value | Sent::Null => {}
                Sent::Unknown if purpose == Purpose::Apply => {
                    return Err(SecretProblem {
                        field: secret.field(),
                        code: Some("secret_unknown"),
                        message: "This secret is not known, so it cannot be stored. Send its value, or leave it out to keep the stored one.",
                    });
                }
                Sent::Unknown => {
                    let value = known.and_then(|known| secret.stored(known, &http));
                    secret.fill(&mut http, Some(value.unwrap_or_else(|| "unknown".to_owned())));
                }
                Sent::Nothing => {
                    let value = secret.kept(known, &http)?;
                    secret.fill(&mut http, value);
                }
            }
        }

        Ok(Probe::Http(http))
    }

    /// The secrets that were not held against the stored ones: all that were sent by a key that may only read, as the
    /// answer would tell it whether it guessed right.
    pub fn not_compared(&self, purpose: Purpose) -> Vec<String> {
        self.secrets
            .iter()
            .filter(|(_, sent)| match purpose {
                Purpose::PreviewBlind => *sent != Sent::Nothing,
                _ => *sent == Sent::Unknown,
            })
            .map(|(secret, _)| secret.field())
            .collect()
    }
}

impl Secret {
    fn field(self) -> String {
        match self {
            Secret::Header(index) => format!("probe.headers[{index}].value"),
            Secret::Password => "probe.auth.password".to_owned(),
            Secret::Token => "probe.auth.token".to_owned(),
        }
    }

    /// The secret that `known` has in this place, wherever it goes.
    fn stored(self, known: &HttpProbe, sent: &HttpProbe) -> Option<String> {
        match (self, &known.auth) {
            (Secret::Header(index), _) => {
                HttpHeader::counterpart(&known.headers, &sent.headers, index).and_then(|header| header.value.clone())
            }
            (Secret::Password, Some(HttpAuth::Basic { password, .. })) => password.clone(),
            (Secret::Token, Some(HttpAuth::Bearer { token })) => token.clone(),
            _ => None,
        }
    }

    /// The stored secret for a probe that names this place and says nothing of its secret. Whether a login has a password
    /// is not for everyone to know, so nothing here depends on that.
    fn kept(self, known: Option<&HttpProbe>, sent: &HttpProbe) -> Result<Option<String>, SecretProblem> {
        let refuse = |message| {
            Err(SecretProblem {
                field: self.field(),
                code: None,
                message,
            })
        };
        let is_same_server = known.is_some_and(|known| is_same_server(&known.url, &sent.url));

        if self == Secret::Password {
            let username = |http: &HttpProbe| match &http.auth {
                Some(HttpAuth::Basic { username, .. }) => Some(username.clone()),
                _ => None,
            };

            return match known.filter(|known| username(known).is_some()) {
                None => Ok(None),
                Some(known) if is_same_server && username(known) == username(sent) => Ok(self.stored(known, sent)),
                Some(_) => refuse(
                    "Send the password again when the username, scheme, host or port changes, or null when there is none.",
                ),
            };
        }

        match known.and_then(|known| self.stored(known, sent)) {
            None => refuse("This field is required, as there is no stored value to keep."),
            Some(_) if !is_same_server => refuse(
                "Send this secret again when the scheme, host or port of the URL changes, or leave the header or login out.",
            ),
            value => Ok(value),
        }
    }

    fn fill(self, http: &mut HttpProbe, secret: Option<String>) {
        match (self, &mut http.auth) {
            (Secret::Header(index), _) => http.headers[index].value = secret,
            (Secret::Password, Some(HttpAuth::Basic { password, .. })) => *password = secret,
            (Secret::Token, Some(HttpAuth::Bearer { token })) => *token = secret,
            _ => {}
        }
    }
}

/// In what a new monitor with these settings differs from one that has nothing but a name and a probe.
pub fn describe(settings: &MonitorSettings, known: &Known) -> laravel::Result<Vec<Change>> {
    let is_push = settings.probe.kind() == ProbeKind::Push;
    let tags: BTreeSet<&str> = settings
        .tags
        .iter()
        .flatten()
        .map(|tag| known.tags.find(&tag.name).map_or(&*tag.name, |tag| &tag.name))
        .collect();
    let group = settings.group.iter().flatten().next();
    let environment = settings.environment.iter().flatten().next();
    let channels: Option<BTreeSet<String>> = settings
        .notification_channel_ids
        .as_ref()
        .map(|ids| ids.iter().map(|id| known.channel(*id)).collect());
    let retries = if is_push { 0 } else { RETRIES };
    let retry_interval_seconds = (!is_push).then_some(RETRY_INTERVAL);

    let mut changes = vec![Change::new("name", Value::Null, &settings.name)];
    macro_rules! add {
        ($($field:ident: $is_other:expr, $to:expr;)+) => {
            $(if $is_other {
                changes.push(Change::new(stringify!($field), Value::Null, $to));
            })+
        };
    }
    add! {
        interval_seconds: settings.interval_seconds != INTERVAL, settings.interval_seconds;
        timeout_seconds: settings.timeout_seconds != TIMEOUT, settings.timeout_seconds;
        retries: settings.retries != retries, settings.retries;
        retry_interval_seconds: settings.retry_interval_seconds != retry_interval_seconds, settings.retry_interval_seconds;
        reminder_minutes: settings.reminder_minutes.is_some(), settings.reminder_minutes;
        degraded_after_ms: settings.degraded_after_ms.is_some(), settings.degraded_after_ms;
        certificate_warning_days: settings.certificate_warning_days.is_some(), settings.certificate_warning_days;
        inverted: settings.inverted, true;
        group: group.is_some(), group.map(|name| known.groups.find(name).map_or(&**name, |group| &group.name));
        environment: environment.is_some(),
            environment.map(|name| known.environments.find(name).map_or(&**name, |environment| &environment.name));
        alert_all_channels: channels.is_some(), false;
        notification_channels: channels.is_some(), &channels;
        tags: !tags.is_empty(), &tags;
        paused: settings.paused == Some(true), true;
    }
    changes.extend(monitor_changes::describe_probe(&settings.probe)?);

    Ok(changes)
}

/// The fields that may come from the defaults.
struct Shared {
    interval_seconds: i32,
    timeout_seconds: i32,
    retries: i32,
    retry_interval_seconds: Option<i32>,
    reminder_minutes: Option<i32>,
    degraded_after_ms: Option<i32>,
    certificate_warning_days: Option<i32>,
    inverted: bool,
    tags: Vec<String>,
    group: Option<String>,
    environment: Option<String>,
    channels: Option<Vec<Reference>>,
    paused: Option<bool>,
}

impl Shared {
    /// What is left out gets what a new monitor has in version 1 of the document, also once the API gives it something
    /// else.
    fn read(fields: &Fields<'_>, kind: Option<ProbeKind>) -> Self {
        let is_push = kind == Some(ProbeKind::Push);
        let longest = match kind {
            Some(ProbeKind::Push) | None => LONGEST_INTERVAL,
            Some(_) => 24 * 60 * 60,
        };
        let retries = fields.optional("retries", |place| place.integer(0..=10));
        // The quick retry belongs to the default retries, so whoever chooses those does without unless they ask for it.
        let has_quick_retry = !fields.has("retries") && !fields.has("retry_interval_seconds") && !is_push;
        let retry_interval_seconds = fields.nullable("retry_interval_seconds", |place| place.integer(10..=3600));

        Self {
            interval_seconds: fields
                .optional("interval_seconds", |place| place.integer(20..=longest.into()))
                .unwrap_or(INTERVAL),
            timeout_seconds: fields
                .optional("timeout_seconds", |place| place.integer(1..=60))
                .unwrap_or(TIMEOUT),
            retries: retries.unwrap_or(if is_push { 0 } else { RETRIES }),
            retry_interval_seconds: retry_interval_seconds.or(has_quick_retry.then_some(RETRY_INTERVAL)),
            reminder_minutes: fields.nullable("reminder_minutes", |place| place.integer(1..=10_080)),
            degraded_after_ms: fields.nullable("degraded_after_ms", |place| place.integer(1..=60_000)),
            certificate_warning_days: fields.nullable("certificate_warning_days", |place| place.integer(1..=365)),
            inverted: fields.optional("inverted", Place::boolean).unwrap_or(false),
            tags: fields
                .optional("tags", |place| {
                    Some(place.list(20)?.iter().filter_map(|tag| tag.name(32)).collect())
                })
                .unwrap_or_default(),
            group: label(fields, "group", 64),
            environment: label(fields, "environment", 32),
            channels: read_channels(fields),
            paused: fields.optional("paused", Place::boolean),
        }
    }
}

/// Checks the defaults by themselves, so a mistake in one shows up even when every item names the field.
pub fn check_defaults(place: &Place<'_>) {
    let Some(fields) = place.object(FIELDS) else {
        return;
    };

    for name in WITHOUT_DEFAULT.iter().filter(|name| fields.has(name)) {
        fields.refuse::<()>(name, "This field cannot have a default.");
    }

    Shared::read(&fields, None);
}

/// A blank name means none, as everywhere else.
fn label(fields: &Fields<'_>, name: &str, most: usize) -> Option<String> {
    let label = fields.nullable(name, |place| place.text(most))?;
    let label = label.trim();

    (!label.is_empty()).then(|| label.to_owned())
}

fn read_channels(fields: &Fields<'_>) -> Option<Vec<Reference>> {
    let all = fields.optional("alert_all_channels", Place::boolean);
    let chosen = fields.optional("notification_channels", |place| {
        let channels = place.list(100)?;

        Some(
            channels
                .iter()
                .filter_map(|place| {
                    Some(Reference {
                        path: place.path.clone(),
                        key: key(place)?,
                    })
                })
                .collect(),
        )
    });

    if all == Some(true) && fields.has("notification_channels") {
        return fields.refuse(
            "alert_all_channels",
            "Name the channels to alert or alert all of them, not both.",
        );
    }

    match all {
        Some(false) => Some(chosen.unwrap_or_default()),
        _ => chosen,
    }
}

fn read_probe(place: &Place<'_>) -> Option<(Probe, Vec<(Secret, Sent)>)> {
    let kinds = ["http", "tcp", "ping", "dns", "certificate", "domain", "push"];
    let kind: ProbeKind = place.variant("type", &kinds)?;
    let host = |place: &Place<'_>| place.name(usize::MAX);
    let port = |place: &Place<'_>| place.integer(1..=65_535);
    let days = |place: &Place<'_>| place.integer(0..=365);

    let probe = match kind {
        ProbeKind::Http => return read_http(place),
        ProbeKind::Tcp => {
            let fields = place.object(&["type", "host", "port"])?;
            let (host, port) = (fields.required("host", host), fields.required("port", port));

            Probe::Tcp {
                host: host?,
                port: port?,
            }
        }
        ProbeKind::Ping => Probe::Ping {
            host: place.object(&["type", "host"])?.required("host", host)?,
        },
        ProbeKind::Dns => {
            let fields = place.object(&["type", "hostname", "record_type", "expected"])?;
            let hostname = fields.required("hostname", host);
            let record_type = fields.required("record_type", |place| {
                place.choice(&["A", "AAAA", "CNAME", "MX", "NS", "TXT"])
            });

            Probe::Dns {
                expected: optional_text(&fields, "expected", usize::MAX),
                hostname: hostname?,
                record_type: record_type?,
            }
        }
        ProbeKind::Certificate => {
            let fields = place.object(&["type", "host", "port", "min_days_remaining"])?;
            let (host, port) = (fields.required("host", host), fields.required("port", port));

            Probe::Certificate {
                min_days_remaining: fields.required("min_days_remaining", days)?,
                host: host?,
                port: port?,
            }
        }
        ProbeKind::Domain => {
            let fields = place.object(&["type", "domain", "min_days_remaining"])?;
            let domain = fields.required("domain", |place| {
                let domain = place.name(usize::MAX)?;

                match domains::is_name(&domain) {
                    true => Some(domain),
                    false => place.refuse("Must be a domain name such as example.com."),
                }
            });

            Probe::Domain {
                min_days_remaining: fields.required("min_days_remaining", days)?,
                domain: domain?,
            }
        }
        ProbeKind::Push => {
            let fields = place.object(&["type", "schedule", "grace_seconds", "max_run_seconds"])?;
            let seconds = |range: &std::ops::RangeInclusive<i32>| i64::from(*range.start())..=i64::from(*range.end());

            Probe::Push(PushProbe {
                schedule: fields.nullable("schedule", read_schedule),
                grace_seconds: fields.nullable("grace_seconds", |place| place.integer(seconds(&GRACE))),
                max_run_seconds: fields.nullable("max_run_seconds", |place| place.integer(seconds(&MAX_RUN))),
            })
        }
    };

    Some((probe, Vec::new()))
}

fn read_schedule(place: &Place<'_>) -> Option<CronSchedule> {
    let fields = place.object(&["expression", "timezone"])?;
    let expression = fields.required("expression", |place| place.name(200));
    let timezone = fields.required("timezone", |place| place.name(100));
    let schedule = CronSchedule {
        expression: expression?,
        timezone: timezone?,
    };

    match schedule.problem() {
        Some(problem) => place.refuse(problem),
        None => Some(schedule),
    }
}

/// Text that is as good as absent when there is nothing in it.
fn optional_text(fields: &Fields<'_>, name: &str, most: usize) -> Option<String> {
    let text = fields.nullable(name, |place| place.text(most));

    text.filter(|text| !text.is_empty())
}

fn read_http(place: &Place<'_>) -> Option<(Probe, Vec<(Secret, Sent)>)> {
    let fields = place.object(&[
        "type",
        "url",
        "method",
        "headers",
        "body",
        "auth",
        "accepted_statuses",
        "ignore_tls_errors",
        "max_redirects",
        "keyword",
        "keyword_absent",
        "json",
    ])?;
    let mut secrets = Vec::new();
    let url = fields.required("url", |place| {
        let url = place.name(usize::MAX)?;

        match url.starts_with("http://") || url.starts_with("https://") {
            true => Some(url),
            false => place.refuse("Must be an http or https URL."),
        }
    });
    let headers = fields.optional("headers", |place| {
        let headers = place.list(20)?.into_iter().enumerate();

        Some(
            headers
                .filter_map(|(index, place)| {
                    let (header, sent) = read_header(&place)?;
                    secrets.push((Secret::Header(index), sent));

                    Some(header)
                })
                .collect(),
        )
    });
    let auth = fields.nullable("auth", |place| {
        let (auth, secret, sent) = read_auth(place)?;
        secrets.push((secret, sent));

        Some(auth)
    });
    let accepted_statuses = fields.optional("accepted_statuses", |place| {
        Some(place.list(10)?.iter().filter_map(read_status).collect())
    });

    let probe = HttpProbe {
        method: fields
            .optional("method", |place| {
                place.choice(&["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"])
            })
            .unwrap_or_default(),
        headers: headers.unwrap_or_default(),
        body: optional_text(&fields, "body", 10_000),
        auth,
        accepted_statuses: accepted_statuses.unwrap_or_default(),
        ignore_tls_errors: fields.optional("ignore_tls_errors", Place::boolean).unwrap_or(false),
        max_redirects: fields.nullable("max_redirects", |place| place.integer(0..=20)),
        keyword: optional_text(&fields, "keyword", usize::MAX),
        keyword_absent: fields.optional("keyword_absent", Place::boolean).unwrap_or(false),
        json: fields.nullable("json", read_json),
        url: url?,
    };

    Some((Probe::Http(probe), secrets))
}

fn read_status(place: &Place<'_>) -> Option<StatusRange> {
    let range = place.value.as_str().and_then(|range| range.parse().ok());

    range.or_else(|| place.refuse("Must be a status code or range as text, such as \"401\" or \"200-299\"."))
}

fn read_json(place: &Place<'_>) -> Option<JsonAssertion> {
    let fields = place.object(&["path", "operator", "value"])?;
    let path = fields.required("path", |place| place.filled(usize::MAX));
    let operator: JsonOperator = fields
        .optional("operator", |place| {
            place.choice(&["equals", "not_equals", "contains", "greater_than", "less_than"])
        })
        .unwrap_or_default();
    let value = fields.required("value", |place| {
        let value = place.text(usize::MAX)?;

        match operator.compares_numbers() && value.trim().parse::<f64>().is_err() {
            true => place.refuse("Must be a number, as text, for this operator."),
            false => Some(value),
        }
    });

    Some(JsonAssertion {
        path: path?,
        operator,
        value: value?,
    })
}

fn read_header(place: &Place<'_>) -> Option<(HttpHeader, Sent)> {
    let fields = place.object(&["name", "value"])?;
    let name = fields.required("name", |place| {
        let name = place.filled(usize::MAX)?;
        let is_name = name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));

        match is_name {
            true => Some(name),
            false => place.refuse("May only hold letters, digits, dashes, dots and underscores."),
        }
    });
    let (value, sent) = read_secret(&fields, "value", false);

    Some((HttpHeader { name: name?, value }, sent))
}

fn read_auth(place: &Place<'_>) -> Option<(HttpAuth, Secret, Sent)> {
    let kind: String = place.variant("type", &["basic", "bearer"])?;

    if kind == "bearer" {
        let (token, sent) = read_secret(&place.object(&["type", "token"])?, "token", false);

        return Some((HttpAuth::Bearer { token }, Secret::Token, sent));
    }

    let fields = place.object(&["type", "username", "password"])?;
    let username = fields.required("username", |place| place.filled(usize::MAX));
    let (password, sent) = read_secret(&fields, "password", true);
    let auth = HttpAuth::Basic {
        username: username?,
        password,
    };

    Some((auth, Secret::Password, sent))
}

/// A secret, which `{"$secret": "unknown"}` says there is one of without saying it.
fn read_secret(fields: &Fields<'_>, name: &str, is_optional: bool) -> (Option<String>, Sent) {
    let Some(place) = fields.get(name) else {
        return (None, Sent::Nothing);
    };

    match place.value {
        Value::Null if is_optional => (None, Sent::Null),
        Value::Null => {
            place.refuse::<()>("Cannot be null. Leave it out to keep the stored one.");

            (None, Sent::Nothing)
        }
        Value::Object(sent) => {
            let is_unknown = sent.len() == 1 && sent.get("$secret").and_then(Value::as_str) == Some("unknown");

            if !is_unknown {
                place.refuse::<()>("Must be text, or {\"$secret\": \"unknown\"} in a preview.");
            }

            (None, Sent::Unknown)
        }
        _ => (place.filled(usize::MAX), Sent::Value),
    }
}
