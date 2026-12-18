use laravel::model::update;
use laravel::time::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::actions::maintenance;
use crate::actions::monitors::{self, MonitorSettings};
use crate::actions::services::{self, DependencySettings, MemberSettings, RoleSettings, ServiceSettings};
use crate::actions::tags::TagChoice;
use crate::models::{
    HttpAuth, Impact, Monitor, NotificationChannel, Probe, ProbeKind, Requirement, RoleKind, ServiceRoleMember, Tag,
    TagColor,
};

pub const FORMAT: &str = "uppybase.monitors";
pub const VERSION: u32 = 1;

/// Every monitor as a file that this or another installation can import.
#[derive(Serialize)]
pub struct Export {
    format: &'static str,
    version: u32,
    exported_at: Timestamp,
    monitors: Vec<ExportedMonitor>,
    services: Vec<ExportedService>,
}

/// A service as it travels between installations, naming its monitors rather than pointing at them.
#[derive(Serialize, Deserialize)]
struct ExportedService {
    name: String,
    #[serde(default)]
    group: Option<String>,
    roles: Vec<ExportedRole>,
    #[serde(default)]
    depends_on: Vec<ExportedDependency>,
}

#[derive(Serialize, Deserialize)]
struct ExportedDependency {
    name: String,
    #[serde(default)]
    impact: Option<Impact>,
}

#[derive(Serialize, Deserialize)]
struct ExportedRole {
    kind: RoleKind,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    impact: Option<Impact>,
    #[serde(default)]
    requirement: Option<Requirement>,
    #[serde(default)]
    min_up: Option<i32>,
    #[serde(default)]
    external: bool,
    monitors: Vec<ExportedMember>,
}

#[derive(Serialize, Deserialize)]
struct ExportedMember {
    name: String,
    #[serde(default)]
    primary: bool,
}

/// A monitor as it travels between installations: by names rather than ids, and without its secrets and history.
#[derive(Serialize, Deserialize)]
pub struct ExportedMonitor {
    name: String,
    /// Header values, passwords and tokens are secrets and are left out.
    probe: Probe,
    #[serde(default = "default_interval")]
    interval_seconds: i32,
    #[serde(default = "default_timeout")]
    timeout_seconds: i32,
    #[serde(default)]
    retries: i32,
    #[serde(default)]
    retry_interval_seconds: Option<i32>,
    #[serde(default)]
    reminder_minutes: Option<i32>,
    #[serde(default)]
    degraded_after_ms: Option<i32>,
    #[serde(default)]
    certificate_warning_days: Option<i32>,
    #[serde(default)]
    inverted: bool,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    tags: Vec<ExportedTag>,
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default = "default_alert_all")]
    alert_all_channels: bool,
    /// The channels alerted when not all of them are, by name.
    #[serde(default)]
    notification_channels: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct ExportedTag {
    name: String,
    #[serde(default, deserialize_with = "known_color")]
    color: Option<TagColor>,
}

/// A color this version does not have is left out, so the tag is given one like any new tag rather than failing the entry.
fn known_color<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<TagColor>, D::Error> {
    let color = Option::<Value>::deserialize(deserializer)?;

    Ok(color.and_then(|color| serde_json::from_value(color).ok()))
}

fn default_interval() -> i32 {
    60
}

fn default_timeout() -> i32 {
    10
}

fn default_alert_all() -> bool {
    true
}

/// What importing one entry of a file would do.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    New,
    /// A monitor with this name already checks the same thing, so the entry is skipped.
    Exists,
    Invalid,
}

/// One entry of an import file, looked at but not yet imported.
#[derive(Serialize)]
pub struct Review {
    pub name: Option<String>,
    pub kind: Option<ProbeKind>,
    pub target: Option<String>,
    pub verdict: Verdict,
    /// Why an invalid entry cannot be imported.
    pub problem: Option<String>,
    /// The export left header values, a password or a token out, so the monitor comes in without them.
    pub secrets_left_out: bool,
    /// Channels the entry names that this installation does not have.
    pub unknown_channels: Vec<String>,
    #[serde(skip)]
    settings: Option<(MonitorSettings, bool)>,
}

pub async fn export() -> laravel::Result<Export> {
    let monitors = Monitor::query()
        .with((
            Monitor::tags,
            Monitor::notification_channels,
            Monitor::group,
            Monitor::environment,
        ))
        .order_by(Monitor::name.asc())
        .order_by(Monitor::id.asc())
        .get()
        .await?;

    let monitors = monitors
        .iter()
        .map(|monitor| ExportedMonitor {
            name: monitor.name.clone(),
            probe: monitor.probe.without_secrets(),
            interval_seconds: monitor.interval_seconds,
            timeout_seconds: monitor.timeout_seconds,
            retries: monitor.retries,
            retry_interval_seconds: monitor.retry_interval_seconds,
            reminder_minutes: monitor.reminder_minutes,
            degraded_after_ms: monitor.degraded_after_ms,
            certificate_warning_days: monitor.certificate_warning_days,
            inverted: monitor.inverted,
            paused: monitor.paused,
            tags: Tag::sorted(&monitor.tags)
                .into_iter()
                .map(|tag| ExportedTag {
                    name: tag.name,
                    color: Some(tag.color),
                })
                .collect(),
            group: monitor.group.as_ref().map(|group| group.name.clone()),
            environment: monitor.environment.as_ref().map(|environment| environment.name.clone()),
            alert_all_channels: monitor.alert_all_channels,
            notification_channels: monitor
                .notification_channels
                .iter()
                .map(|channel| channel.name.clone())
                .collect(),
        })
        .collect();

    Ok(Export {
        format: FORMAT,
        version: VERSION,
        exported_at: laravel::now().timestamp(),
        monitors,
        services: exported_services().await?,
    })
}

async fn exported_services() -> laravel::Result<Vec<ExportedService>> {
    let overview = services::overview(&maintenance::current().await?).await?;

    Ok(overview
        .services
        .iter()
        .map(|service| {
            let mut roles: Vec<_> = service.roles.iter().collect();
            roles.sort_by_key(|role| (role.position, role.id));

            ExportedService {
                name: service.name.clone(),
                group: service.group.as_ref().map(|group| group.name.clone()),
                roles: roles
                    .into_iter()
                    .map(|role| ExportedRole {
                        kind: role.kind,
                        name: Some(role.name.clone()),
                        impact: Some(role.impact),
                        requirement: Some(role.requirement),
                        min_up: role.min_up,
                        external: role.external,
                        monitors: role
                            .members
                            .iter()
                            .map(|member| ExportedMember {
                                name: member.monitor.name.clone(),
                                primary: member.is_primary,
                            })
                            .collect(),
                    })
                    .collect(),
                depends_on: overview
                    .depends_on(service.id)
                    .into_iter()
                    .map(|other| ExportedDependency {
                        name: other.name,
                        impact: Some(other.impact),
                    })
                    .collect(),
            }
        })
        .collect())
}

/// Creates the services of a file whose monitors are all here, and says how many that were.
///
/// A service is skipped when its name is taken, or when one of its monitors is missing, shares its name with another
/// monitor, or already sits in a service: a half-built service would report a wrong status. What a service depends
/// on is tied up once all of them exist, leaving out any service that is not here.
pub async fn import_services(entries: Vec<Value>) -> laravel::Result<usize> {
    let mut imported = Vec::new();

    for entry in entries {
        let Ok(service) = serde_json::from_value::<ExportedService>(entry) else {
            continue;
        };

        if services::named(&service.name).await?.is_some() {
            continue;
        }

        let Some(roles) = role_settings(service.roles).await? else {
            continue;
        };
        let settings = ServiceSettings {
            name: service.name,
            group: service.group,
            roles,
            dependencies: Vec::new(),
        };

        // Whatever else the form would refuse is skipped the same way.
        if let Ok(created) = services::create(settings).await {
            imported.push((created, service.depends_on));
        }
    }

    for (service, depends_on) in &imported {
        let mut dependencies = Vec::new();

        for other in depends_on {
            if let Some(found) = services::named(&other.name).await? {
                dependencies.push(DependencySettings {
                    service_id: found.id,
                    impact: other.impact,
                });
            }
        }

        // A file that asks for a circle or names a service twice keeps the service and loses these links.
        let _ = services::set_dependencies(service, dependencies).await;
    }

    Ok(imported.len())
}

async fn role_settings(roles: Vec<ExportedRole>) -> laravel::Result<Option<Vec<RoleSettings>>> {
    let monitors = Monitor::all().await?;
    let taken: Vec<_> = ServiceRoleMember::all()
        .await?
        .into_iter()
        .map(|member| member.monitor_id)
        .collect();
    let mut settings = Vec::with_capacity(roles.len());

    for role in roles {
        let mut members = Vec::with_capacity(role.monitors.len());

        for member in role.monitors {
            let mut named = monitors.iter().filter(|monitor| monitor.name == member.name);
            let (Some(monitor), None) = (named.next(), named.next()) else {
                return Ok(None);
            };

            if taken.contains(&monitor.id) {
                return Ok(None);
            }

            members.push(MemberSettings {
                monitor_id: monitor.id,
                is_primary: member.primary,
            });
        }

        settings.push(RoleSettings {
            id: None,
            kind: role.kind,
            name: role.name,
            impact: role.impact,
            requirement: role.requirement,
            min_up: role.min_up,
            external: role.external,
            members,
        });
    }

    Ok(Some(settings))
}

/// One entry of an import file, in this application's own format or beyond what it can take over.
pub enum Entry {
    Monitor(Value),
    /// Something another tool monitors in a way this one cannot, with the reason.
    Unsupported {
        name: Option<String>,
        problem: String,
    },
}

/// Says for every entry whether it would become a monitor, without creating any.
pub async fn review(entries: Vec<Entry>) -> laravel::Result<Vec<Review>> {
    let channels = NotificationChannel::all().await?;
    // What already exists, and what earlier entries of this file will have created by the time a later one is reached.
    let mut taken: Vec<(String, Probe)> = Monitor::all()
        .await?
        .into_iter()
        .map(|monitor| (monitor.name.to_lowercase(), monitor.probe.without_secrets()))
        .collect();

    let mut reviews = Vec::with_capacity(entries.len());

    for entry in entries {
        let entry = match entry {
            Entry::Monitor(entry) => entry,
            Entry::Unsupported { name, problem } => {
                reviews.push(Review::invalid(name, None, problem));
                continue;
            }
        };
        let named = entry.get("name").and_then(Value::as_str).map(str::to_string);

        let monitor: ExportedMonitor = match serde_json::from_value(entry) {
            Ok(monitor) => monitor,
            Err(error) => {
                reviews.push(Review::invalid(named, None, error.to_string()));
                continue;
            }
        };

        let (probe, secrets_left_out) = without_empty_secrets(monitor.probe);
        let identity = (monitor.name.trim().to_lowercase(), probe.without_secrets());
        let (known, unknown_channels): (Vec<String>, Vec<String>) = monitor
            .notification_channels
            .into_iter()
            .partition(|name| channels.iter().any(|channel| &channel.name == name));

        let settings = MonitorSettings {
            name: monitor.name.trim().to_string(),
            probe,
            interval_seconds: monitor.interval_seconds,
            timeout_seconds: monitor.timeout_seconds,
            retries: monitor.retries,
            retry_interval_seconds: monitor.retry_interval_seconds,
            reminder_minutes: monitor.reminder_minutes,
            degraded_after_ms: monitor.degraded_after_ms,
            certificate_warning_days: monitor.certificate_warning_days,
            inverted: monitor.inverted,
            tags: Some(
                monitor
                    .tags
                    .into_iter()
                    .map(|tag| TagChoice {
                        name: tag.name,
                        color: tag.color,
                    })
                    .collect(),
            ),
            group: Some(monitor.group),
            environment: Some(monitor.environment),
            alert_all_channels: Some(monitor.alert_all_channels),
            notification_channel_ids: Some(
                channels
                    .iter()
                    .filter(|channel| known.contains(&channel.name))
                    .map(|channel| channel.id)
                    .collect(),
            ),
        };

        if let Some(problem) = problem(&settings) {
            reviews.push(Review::invalid(
                Some(settings.name),
                Some(&settings.probe),
                problem.into(),
            ));
            continue;
        }

        let verdict = if taken.contains(&identity) {
            Verdict::Exists
        } else {
            taken.push(identity);
            Verdict::New
        };

        reviews.push(Review {
            name: Some(settings.name.clone()),
            kind: Some(settings.probe.kind()),
            target: settings.probe.target(),
            verdict,
            problem: None,
            secrets_left_out,
            unknown_channels,
            settings: (verdict == Verdict::New).then_some((settings, monitor.paused)),
        });
    }

    Ok(reviews)
}

/// Creates a monitor for every entry that is new and valid, and says how many that were.
pub async fn import(entries: Vec<Entry>) -> laravel::Result<usize> {
    let mut imported = 0;

    for review in review(entries).await? {
        let Some((settings, paused)) = review.settings else {
            continue;
        };

        let mut monitor = monitors::create(settings).await?;

        if paused {
            update!(monitor { paused: true }).await?;
        }

        imported += 1;
    }

    Ok(imported)
}

impl Review {
    fn invalid(name: Option<String>, probe: Option<&Probe>, problem: String) -> Self {
        Self {
            name,
            kind: probe.map(Probe::kind),
            target: probe.and_then(Probe::target),
            verdict: Verdict::Invalid,
            problem: Some(problem),
            secrets_left_out: false,
            unknown_channels: Vec::new(),
            settings: None,
        }
    }
}

// The limits the monitor form and the API put on these fields before the settings reach `MonitorSettings::problem`.
fn problem(settings: &MonitorSettings) -> Option<&'static str> {
    let is_too_long = |name: &Option<Option<String>>, max: usize| {
        name.as_ref()
            .and_then(Option::as_ref)
            .is_some_and(|name| name.chars().count() > max)
    };
    let tags = settings.tags.as_deref().unwrap_or_default();

    if settings.name.is_empty() || settings.name.chars().count() > 255 {
        return Some("The name must be between 1 and 255 characters.");
    }

    if tags.len() > 20 || tags.iter().any(|tag| tag.name.chars().count() > 32) {
        return Some("A monitor takes at most 20 tags of at most 32 characters each.");
    }

    if is_too_long(&settings.group, 64) {
        return Some("The group may not be longer than 64 characters.");
    }

    if is_too_long(&settings.environment, 32) {
        return Some("The environment may not be longer than 32 characters.");
    }

    settings.problem()
}

// An export names a header or a way to log in without its secret; such a half is dropped, as nothing can be sent for it.
fn without_empty_secrets(probe: Probe) -> (Probe, bool) {
    let Probe::Http(mut http) = probe else {
        return (probe, false);
    };

    let headers = http.headers.len();
    http.headers.retain(|header| header.value.is_some());

    let is_auth_complete = match &http.auth {
        Some(HttpAuth::Basic { password, .. }) => password.is_some(),
        Some(HttpAuth::Bearer { token }) => token.is_some(),
        None => true,
    };

    if !is_auth_complete {
        http.auth = None;
    }

    let left_out = http.headers.len() < headers || !is_auth_complete;

    (Probe::Http(http), left_out)
}
