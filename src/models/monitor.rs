use std::str::FromStr;

use laravel::crypt::Encrypted;
use laravel::db;
use laravel::model::{BelongsTo, BelongsToMany, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::models::{CheckResult, Incident, ManagedBy, MonitorEnvironment, MonitorGroup, NotificationChannel, Tag};

#[model]
pub struct Monitor {
    pub id: Uuid,
    pub name: String,
    /// Holds request headers and credentials, so it is encrypted at rest and never serialized.
    #[serde(skip)]
    pub probe: Encrypted<Probe>,
    #[default]
    pub interval_seconds: i32,
    #[default]
    pub timeout_seconds: i32,
    /// Failed checks tolerated before the monitor is marked down.
    #[default]
    pub retries: i32,
    /// How soon a failed check is tried again while retries remain; `None` waits the normal interval.
    pub retry_interval_seconds: Option<i32>,
    /// How often the alert is repeated while the monitor stays down; `None` alerts once.
    pub reminder_minutes: Option<i32>,
    /// Expects the target to be unreachable: a check that fails counts as up.
    #[default]
    pub inverted: bool,
    /// A passing check slower than this many milliseconds counts as degraded; `None` never does.
    pub degraded_after_ms: Option<i32>,
    #[default]
    pub paused: bool,
    #[default]
    pub status: MonitorStatus,
    /// Whether the latest check passed but was slower than `degraded_after_ms`.
    #[default]
    pub degraded: bool,
    /// When the certificate an HTTPS monitor's host presents runs out, as of the latest check.
    pub certificate_expires_at: Option<Timestamp>,
    /// Alerts once the certificate has fewer than this many days left; `None` never does.
    pub certificate_warning_days: Option<i32>,
    /// When the channels were warned about the certificate in use; cleared once it is renewed.
    #[serde(skip)]
    pub certificate_warned_at: Option<Timestamp>,
    #[default]
    pub consecutive_failures: i32,
    #[serde(skip)]
    pub push_token: Option<String>,
    pub next_check_at: Timestamp,
    /// When a push monitor should next hear from its job, before the grace period; `None` until that is known.
    #[serde(skip)]
    pub expected_at: Option<Timestamp>,
    /// When the job behind a push monitor said it started, for as long as it has not said it is done.
    #[serde(skip)]
    pub run_started_at: Option<Timestamp>,
    /// Whether maintenance gave the job behind a push monitor a fresh start since it was last heard of. It does so once,
    /// or a window every day would hide for ever that the job stopped.
    #[default]
    #[serde(skip)]
    pub excused: bool,
    pub last_checked_at: Option<Timestamp>,
    pub status_changed_at: Option<Timestamp>,
    /// When false, only the channels in `notification_channels` are alerted.
    #[default]
    pub alert_all_channels: bool,
    pub group_id: Option<Uuid>,
    pub environment_id: Option<Uuid>,
    /// What scripts and tools find this record by, unique among its kind; `None` for one made by hand.
    #[serde(skip)]
    pub key: Option<String>,
    #[serde(skip)]
    pub managed_by: Option<ManagedBy>,
    /// Waits for the worker to delete it, as part of a large selection. Resuming it takes this back.
    #[default]
    #[serde(skip)]
    pub deleting: bool,
    /// When a configuration that no longer names this monitor switched it off; `None` once anyone or anything else decides
    /// whether it is off.
    #[serde(skip)]
    pub pruned_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[has_many]
    pub check_results: HasMany<CheckResult>,
    #[has_many]
    pub incidents: HasMany<Incident>,
    #[belongs_to_many]
    pub tags: BelongsToMany<Tag>,
    #[belongs_to_many]
    pub notification_channels: BelongsToMany<NotificationChannel>,
    #[belongs_to]
    pub group: BelongsTo<Option<MonitorGroup>>,
    #[belongs_to]
    pub environment: BelongsTo<Option<MonitorEnvironment>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MonitorStatus {
    Pending,
    Up,
    Down,
}

/// How a monitor reads on the dashboard, ordered from least to most alarming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DisplayStatus {
    Paused,
    Pending,
    Up,
    Maintenance,
    Degraded,
    Down,
}

impl Monitor {
    /// A paused monitor reads as paused, and one under maintenance as such, whatever it last reported.
    pub fn display_status(&self, is_under_maintenance: bool) -> DisplayStatus {
        if self.paused {
            return DisplayStatus::Paused;
        }

        if is_under_maintenance {
            return DisplayStatus::Maintenance;
        }

        match self.status {
            MonitorStatus::Pending => DisplayStatus::Pending,
            MonitorStatus::Up if self.degraded => DisplayStatus::Degraded,
            MonitorStatus::Up => DisplayStatus::Up,
            MonitorStatus::Down => DisplayStatus::Down,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, db::Json)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Probe {
    Http(HttpProbe),
    Tcp {
        host: String,
        port: u16,
    },
    Ping {
        host: String,
    },
    Dns {
        hostname: String,
        record_type: DnsRecordType,
        #[serde(default)]
        expected: Option<String>,
    },
    /// Down when the TLS certificate is invalid or expires within `min_days_remaining`.
    Certificate {
        host: String,
        port: u16,
        min_days_remaining: i64,
    },
    /// Down when the domain's registration runs out within `min_days_remaining`.
    Domain {
        domain: String,
        min_days_remaining: i64,
    },
    /// The monitored service reports in itself; silence past the deadline counts as a failure.
    Push(PushProbe),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ProbeKind {
    Http,
    Tcp,
    Ping,
    Dns,
    Certificate,
    Domain,
    Push,
}

impl Probe {
    pub fn kind(&self) -> ProbeKind {
        match self {
            Probe::Http(_) => ProbeKind::Http,
            Probe::Tcp { .. } => ProbeKind::Tcp,
            Probe::Ping { .. } => ProbeKind::Ping,
            Probe::Dns { .. } => ProbeKind::Dns,
            Probe::Certificate { .. } => ProbeKind::Certificate,
            Probe::Domain { .. } => ProbeKind::Domain,
            Probe::Push(_) => ProbeKind::Push,
        }
    }

    /// What the probe points at, as shown next to the monitor's name.
    pub fn target(&self) -> Option<String> {
        match self {
            Probe::Http(http) => Some(http.url.clone()),
            Probe::Tcp { host, port } | Probe::Certificate { host, port, .. } => Some(format!("{host}:{port}")),
            Probe::Ping { host } | Probe::Domain { domain: host, .. } => Some(host.clone()),
            Probe::Dns {
                hostname, record_type, ..
            } => Some(format!("{hostname} {}", format!("{record_type:?}").to_uppercase())),
            Probe::Push(_) => None,
        }
    }

    /// The probe as it may leave the server: header values, passwords and tokens are left out.
    pub fn without_secrets(&self) -> Probe {
        let Probe::Http(http) = self else {
            return self.clone();
        };

        let headers = http
            .headers
            .iter()
            .map(|header| HttpHeader {
                name: header.name.clone(),
                value: None,
            })
            .collect();
        let auth = http.auth.as_ref().map(|auth| match auth {
            HttpAuth::Basic { username, .. } => HttpAuth::Basic {
                username: username.clone(),
                password: None,
            },
            HttpAuth::Bearer { .. } => HttpAuth::Bearer { token: None },
        });

        Probe::Http(HttpProbe {
            headers,
            auth,
            ..http.clone()
        })
    }

    /// Whether this probe logs in under another username than `stored` without saying the password that goes with it.
    pub fn drops_password_of(&self, stored: &Probe) -> bool {
        let (Probe::Http(http), Probe::Http(stored)) = (self, stored) else {
            return false;
        };

        matches!(
            (&http.auth, &stored.auth),
            (
                Some(HttpAuth::Basic { username, password: None }),
                Some(HttpAuth::Basic { username: known, password: Some(_) }),
            ) if username != known
        )
    }

    /// The first secret that would be filled in from `stored` although this probe goes to another server. Whoever may
    /// edit a monitor could otherwise have secrets they cannot read sent to themselves.
    pub fn secret_for_another_server(&self, stored: &Probe) -> Option<String> {
        let (Probe::Http(sent), Probe::Http(known)) = (self, stored) else {
            return None;
        };
        let Probe::Http(filled) = self.clone().keeping_secrets_of(stored) else {
            return None;
        };

        if is_same_server(&sent.url, &known.url) {
            return None;
        }

        let mut headers = sent.headers.iter().zip(&filled.headers);
        if let Some(index) = headers.position(|(sent, filled)| sent.value.is_none() && filled.value.is_some()) {
            return Some(format!("probe.headers.{index}.value"));
        }

        match (&sent.auth, &filled.auth) {
            (Some(HttpAuth::Basic { password: None, .. }), Some(HttpAuth::Basic { password: Some(_), .. })) => {
                Some("probe.auth.password".to_owned())
            }
            (Some(HttpAuth::Bearer { token: None }), Some(HttpAuth::Bearer { token: Some(_) })) => {
                Some("probe.auth.token".to_owned())
            }
            _ => None,
        }
    }

    /// Fills the secrets this probe leaves out from `stored`, so a probe read without them can be sent back as it is.
    pub fn keeping_secrets_of(self, stored: &Probe) -> Probe {
        let (Probe::Http(mut http), Probe::Http(stored)) = (self.clone(), stored) else {
            return self;
        };

        let sent = http.headers.clone();
        for (index, header) in http.headers.iter_mut().enumerate() {
            if header.value.is_none() {
                header.value =
                    HttpHeader::counterpart(&stored.headers, &sent, index).and_then(|known| known.value.clone());
            }
        }

        match (&mut http.auth, &stored.auth) {
            (
                Some(HttpAuth::Basic { username, password }),
                Some(HttpAuth::Basic {
                    username: known_username,
                    password: known,
                }),
            ) if password.is_none() && username == known_username => *password = known.clone(),
            (Some(HttpAuth::Bearer { token }), Some(HttpAuth::Bearer { token: known })) if token.is_none() => {
                *token = known.clone();
            }
            _ => {}
        }

        Probe::Http(http)
    }
}

/// Whether two addresses have the same scheme, host and port, read the way the check itself reads them.
pub fn is_same_server(a: &str, b: &str) -> bool {
    match (Url::parse(a), Url::parse(b)) {
        (Ok(a), Ok(b)) => a.origin() == b.origin(),
        _ => a == b,
    }
}

/// When a push monitor's job should report in. Everything may be left out, as in probes from before this existed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PushProbe {
    /// The moments the job runs at. `None` expects it once every interval of the monitor.
    #[serde(default)]
    pub schedule: Option<CronSchedule>,
    /// How late the job may be before its silence counts as a failure. `None` allows the monitor's timeout.
    #[serde(default)]
    pub grace_seconds: Option<i32>,
    /// How long the job may take once it said it started. `None` allows it the grace period.
    #[serde(default)]
    pub max_run_seconds: Option<i32>,
}

/// A cron expression of five fields, read on the clock of a time zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CronSchedule {
    pub expression: String,
    pub timezone: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HttpProbe {
    pub url: String,
    #[serde(default)]
    pub method: HttpMethod,
    #[serde(default)]
    pub headers: Vec<HttpHeader>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub auth: Option<HttpAuth>,
    /// The status codes that count as up. Empty accepts any 2xx.
    #[serde(default)]
    pub accepted_statuses: Vec<StatusRange>,
    /// Skips certificate verification, for endpoints with a self-signed or internal certificate.
    #[serde(default)]
    pub ignore_tls_errors: bool,
    /// How many redirects are followed. `None` follows up to ten and zero follows none.
    #[serde(default)]
    pub max_redirects: Option<u8>,
    #[serde(default)]
    pub keyword: Option<String>,
    /// Turns the keyword check around: the response must not contain it.
    #[serde(default)]
    pub keyword_absent: bool,
    #[serde(default)]
    pub json: Option<JsonAssertion>,
}

impl HttpProbe {
    pub fn accepts(&self, status: u16) -> bool {
        match self.accepted_statuses.as_slice() {
            [] => (200..300).contains(&status),
            ranges => ranges.iter().any(|range| (range.from..=range.to).contains(&status)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    #[default]
    Get,
    Head,
    Post,
    Put,
    Patch,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HttpHeader {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

impl HttpHeader {
    /// The header among `known` that `sent[index]` stands for. A name that is sent more than once stands for each of them
    /// in turn.
    pub fn counterpart<'a>(known: &'a [Self], sent: &[Self], index: usize) -> Option<&'a Self> {
        let is_same = |header: &&Self| header.name.eq_ignore_ascii_case(&sent[index].name);
        let before = sent[..index].iter().filter(is_same).count();
        let mut same = known.iter().filter(is_same);

        same.clone().nth(before).or_else(|| same.next())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HttpAuth {
    Basic {
        username: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        password: Option<String>,
    },
    Bearer {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
}

/// One status code or an inclusive range of them, written as `401` or `200-299`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StatusRange {
    pub from: u16,
    pub to: u16,
}

impl FromStr for StatusRange {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (from, to) = text.split_once('-').unwrap_or((text, text));
        let code = |part: &str| part.trim().parse::<u16>().ok().filter(|code| (100..600).contains(code));

        match (code(from), code(to)) {
            (Some(from), Some(to)) if from <= to => Ok(Self { from, to }),
            _ => Err(format!(
                "\"{}\" is not a status code or range, such as 401 or 200-299.",
                text.trim()
            )),
        }
    }
}

impl TryFrom<String> for StatusRange {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

impl From<StatusRange> for String {
    fn from(range: StatusRange) -> Self {
        if range.from == range.to {
            range.from.to_string()
        } else {
            format!("{}-{}", range.from, range.to)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JsonAssertion {
    /// Dot-separated path into the response body, such as `services.database.status`.
    pub path: String,
    #[serde(default)]
    pub operator: JsonOperator,
    pub value: String,
}

impl JsonAssertion {
    /// Whether the value found at the path passes, or why it cannot be compared.
    pub fn holds(&self, found: &str) -> Result<bool, String> {
        let number = |text: &str| {
            text.trim()
                .parse::<f64>()
                .map_err(|_| format!("\"{text}\" is not a number"))
        };

        Ok(match self.operator {
            JsonOperator::Equals => found == self.value,
            JsonOperator::NotEquals => found != self.value,
            JsonOperator::Contains => found.contains(&self.value),
            JsonOperator::GreaterThan => number(found)? > number(&self.value)?,
            JsonOperator::LessThan => number(found)? < number(&self.value)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum JsonOperator {
    #[default]
    Equals,
    NotEquals,
    Contains,
    GreaterThan,
    LessThan,
}

impl JsonOperator {
    pub fn compares_numbers(self) -> bool {
        matches!(self, JsonOperator::GreaterThan | JsonOperator::LessThan)
    }

    /// How the operator reads in a failure message, between the path and the value.
    pub fn phrase(self) -> &'static str {
        match self {
            JsonOperator::Equals => "to equal",
            JsonOperator::NotEquals => "not to equal",
            JsonOperator::Contains => "to contain",
            JsonOperator::GreaterThan => "to be greater than",
            JsonOperator::LessThan => "to be less than",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "UPPERCASE")]
pub enum DnsRecordType {
    A,
    Aaaa,
    Cname,
    Mx,
    Ns,
    Txt,
}

#[factory(Monitor)]
pub struct MonitorFactory;

impl MonitorFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Monitor> {
        let probe = Probe::Http(HttpProbe {
            url: "https://example.com/health".into(),
            ..HttpProbe::default()
        });

        create!(Monitor {
            name: fake.name(),
            probe,
            next_check_at: laravel::now(),
        })
    }

    pub fn probing(self, probe: Probe) -> Self {
        self.state(move |monitor, _| monitor.probe(probe.clone()))
    }

    pub fn push(self) -> Self {
        self.state(|monitor, _| {
            monitor
                .probe(Probe::Push(PushProbe::default()))
                .push_token(laravel::str::random(32))
        })
    }

    pub fn paused(self) -> Self {
        self.state(|monitor, _| monitor.paused(true))
    }
}
