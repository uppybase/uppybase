use std::collections::HashMap;

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::{Sometimes, invalid};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::actions::domains;
use crate::actions::engine;
use crate::actions::groups;
use crate::actions::heartbeats::Rhythm;
use crate::actions::hosts;
use crate::actions::identity::Identity;
use crate::actions::logs::{self, Event, Subject};
use crate::actions::maintenance::{self, Maintenance};
use crate::actions::monitor_filters::{BY_HAND, MonitorFilter};
use crate::actions::monitors::{self as monitor_actions, MonitorSettings};
use crate::actions::recent_history;
use crate::actions::services::{self, ServiceRef};
use crate::actions::tags::TagChoice;
use crate::actions::uptime::{self, Bucket, Measure, Slice};
use crate::automations::effects;
use crate::automations::events::EventType;
use crate::automations::matching;
use crate::http::handlers::heartbeats;
use crate::http::toast;
use crate::models::{
    CheckResult, CronSchedule, DisplayStatus, DnsRecordType, Flow, FlowVersion, HttpAuth, HttpHeader, HttpMethod,
    HttpProbe, Incident, JsonAssertion, JsonOperator, LogEntry, MaintenanceWindow, ManagedBy, ManagedByFilter, Monitor,
    MonitorEnvironment, MonitorGroup, MonitorStatus, NotificationChannel, Occurrence, Probe, ProbeKind, PushProbe,
    Service, StatusRange, Tag, User,
};

const RECENT_RESULTS: u64 = 50;
const SELECTED_RESULTS: u64 = 200;
const ACTIVITY_LIMIT: u64 = 8;
/// Two weeks leaves time to act on a renewal that should have happened by itself.
const DEFAULT_CERTIFICATE_WARNING_DAYS: i32 = 14;
const RECENT_INCIDENTS: u64 = 8;

/// How far back the detail page looks, and how finely it slices that window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, Enum)]
pub enum Range {
    #[default]
    #[serde(rename = "24h")]
    Day,
    #[serde(rename = "7d")]
    Week,
    #[serde(rename = "30d")]
    Month,
}

impl Range {
    pub fn buckets(self) -> (i64, i64) {
        match self {
            Range::Day => (15 * 60, 96),
            Range::Week => (2 * 60 * 60, 84),
            Range::Month => (8 * 60 * 60, 90),
        }
    }
}

#[laravel::query]
pub struct IndexQuery {
    tag: Option<String>,
    group: Option<String>,
    environment: Option<String>,
    managed_by: Option<String>,
    /// Narrows the list to one status. The page does the narrowing, so the counts keep covering every monitor.
    status: Option<DisplayStatus>,
    /// Narrows the list to names and targets that hold this, on the page as well.
    #[validate(max_length(255))]
    search: Option<String>,
    sort: Option<Sort>,
}

/// The order of the overview. The page does the sorting, as it follows the statuses.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Name,
    Status,
    Response,
    Uptime,
}

#[laravel::query]
pub struct CreateQuery {
    /// The monitor to start from, when duplicating one.
    from: Option<Uuid>,
}

#[laravel::query]
pub struct ShowQuery {
    range: Option<Range>,
    /// The start of the bucket picked in the chart, in Unix seconds.
    at: Option<i64>,
    /// The start of the last bucket when a stretch of them is picked; `at` alone picks one.
    to: Option<i64>,
}

#[derive(Serialize)]
struct MonitorSummary {
    id: Uuid,
    name: String,
    kind: ProbeKind,
    target: Option<String>,
    status: MonitorStatus,
    paused: bool,
    maintenance: bool,
    degraded: bool,
    degraded_after_ms: Option<i32>,
    certificate_expires_at: Option<Timestamp>,
    certificate_warning_days: Option<i32>,
    last_checked_at: Option<Timestamp>,
    status_changed_at: Option<Timestamp>,
    interval_seconds: i32,
    checks: i64,
    failures: i64,
    uptime: Option<f64>,
    avg_response_ms: Option<i64>,
    buckets: Vec<Bucket>,
    tags: Vec<Tag>,
    group: Option<MonitorGroup>,
    environment: Option<MonitorEnvironment>,
    /// The service the monitor plays a role in.
    service: Option<ServiceRef>,
}

/// What the overview shows of a monitor that only changes when someone edits it.
#[derive(Serialize)]
struct MonitorRow {
    id: Uuid,
    name: String,
    kind: ProbeKind,
    target: Option<String>,
    tags: Vec<Tag>,
    group: Option<MonitorGroup>,
    environment: Option<MonitorEnvironment>,
    service: Option<ServiceRef>,
    managed_by: Option<ManagedBy>,
}

/// How a monitor stands and the Unix time of its latest check. The overview asks for every monitor's each few
/// seconds, so it travels as a pair.
#[derive(Serialize)]
struct Standing(DisplayStatus, Option<i64>);

/// The last day of the listed monitors, in slices of `bucket_seconds` from `starts_at` on.
#[derive(Serialize)]
struct RecentDay {
    starts_at: i64,
    bucket_seconds: i64,
    monitors: HashMap<Uuid, MonitorDay>,
}

#[derive(Serialize)]
struct MonitorDay {
    uptime: Option<f64>,
    avg_response_ms: Option<i64>,
    buckets: Vec<Slice>,
}

/// A run of monitors the overview shows together: one group, or the monitors in none.
#[derive(Serialize)]
struct Section {
    group: Option<MonitorGroup>,
    status: DisplayStatus,
}

pub async fn index(Query(query): Query<IndexQuery>) -> laravel::Result<Page> {
    // Tags no monitor wears would only filter down to an empty page...
    let tags = Tag::query().has(Tag::monitors).order_by(Tag::name.asc()).get().await?;
    let groups = MonitorGroup::query()
        .has(MonitorGroup::monitors)
        .order_by(MonitorGroup::name.asc())
        .get()
        .await?;
    let environments = MonitorEnvironment::query()
        .has(MonitorEnvironment::monitors)
        .order_by(MonitorEnvironment::name.asc())
        .get()
        .await?;

    let managers = managers().await?;

    // A filter naming something that no longer exists shows everything rather than an empty page...
    let shown = MonitorFilter {
        tag: query.tag.filter(|name| tags.iter().any(|tag| &tag.name == name)),
        group: query
            .group
            .filter(|name| groups.iter().any(|group| &group.name == name)),
        environment: query
            .environment
            .filter(|name| environments.iter().any(|environment| &environment.name == name)),
        managed_by: query
            .managed_by
            .filter(|name| name == BY_HAND || managers.iter().any(|by| ManagedByFilter::parse(name).is(Some(by)))),
        ..MonitorFilter::default()
    };

    let monitors = shown.query().with(Monitor::group).get().await?;
    let maintenance = maintenance::current().await?;
    let sections = sections(&monitors, &maintenance);
    let statuses: HashMap<Uuid, Standing> = monitors
        .iter()
        .map(|monitor| {
            let status = monitor.display_status(maintenance.covers(monitor.id));

            (
                monitor.id,
                Standing(status, monitor.last_checked_at.map(|at| at.as_second())),
            )
        })
        .collect();
    let created: Vec<(Uuid, Timestamp)> = monitors
        .iter()
        .map(|monitor| (monitor.id, monitor.created_at))
        .collect();

    Ok(inertia::render(
        "monitors/Index",
        props! {
            engine => engine::health().await?,
            monitors => inertia::lazy(async move || rows(monitors).await),
            statuses,
            sections,
            history => inertia::defer(async move || recent_day(created).await),
            tags,
            tag => shown.tag,
            groups,
            group => shown.group,
            environments,
            environment => shown.environment,
            managers,
            managedBy => shown.managed_by,
            status => query.status,
            search => query.search,
            sort => query.sort,
            channels => inertia::optional(channel_options),
            hasServices => Service::query().exists().await?,
        },
    ))
}

/// The tools that keep monitors, each configuration of one by itself.
async fn managers() -> laravel::Result<Vec<ManagedBy>> {
    let mut managers: Vec<ManagedBy> = Vec::new();
    let kept = Monitor::query()
        .distinct()
        .filter(Monitor::managed_by.is_not_null())
        .pluck(Monitor::managed_by)
        .await?;

    for by in kept.into_iter().flatten() {
        if !managers.contains(&by) {
            managers.push(by);
        }
    }
    managers.sort_by(|a, b| (&a.tool, &a.scope).cmp(&(&b.tool, &b.scope)));

    Ok(managers)
}

async fn rows(mut monitors: Vec<Monitor>) -> laravel::Result<Vec<MonitorRow>> {
    monitors.load((Monitor::tags, Monitor::environment)).await?;
    let mut services = services::by_monitor().await?;

    Ok(monitors
        .into_iter()
        .map(|monitor| MonitorRow {
            id: monitor.id,
            kind: monitor.probe.kind(),
            target: monitor.probe.target(),
            tags: Tag::sorted(&monitor.tags),
            group: (*monitor.group).clone(),
            environment: (*monitor.environment).clone(),
            service: services.remove(&monitor.id),
            managed_by: monitor.managed_by,
            name: monitor.name,
        })
        .collect())
}

/// The last day of these monitors, each given with when it was created.
async fn recent_day(monitors: Vec<(Uuid, Timestamp)>) -> laravel::Result<RecentDay> {
    let history = recent_history::all().await?;
    let starts_at = uptime::starts_at(&history);
    let ids: Vec<Uuid> = monitors.iter().map(|(id, _)| *id).collect();
    let downtime = uptime::downtime(&ids, starts_at).await?;

    let monitors = monitors
        .into_iter()
        .filter_map(|(id, created_at)| {
            let buckets = history.get(&id)?;
            let totals = uptime::totals(buckets);
            let down_seconds = downtime.get(&id).copied().unwrap_or(0);

            Some((
                id,
                MonitorDay {
                    uptime: (totals.checks > 0).then(|| uptime::share_since(created_at, starts_at, down_seconds)),
                    avg_response_ms: totals.avg_response_ms,
                    buckets: buckets.iter().map(Slice::from).collect(),
                },
            ))
        })
        .collect();

    Ok(RecentDay {
        starts_at,
        bucket_seconds: recent_history::BUCKET_SECONDS,
        monitors,
    })
}

pub async fn show(
    Authenticated(user): Authenticated<User>,
    mut monitor: Monitor,
    Query(query): Query<ShowQuery>,
) -> laravel::Result<Page> {
    monitor
        .load((Monitor::tags, Monitor::group, Monitor::environment))
        .await?;
    let range = query.range.unwrap_or_default();
    let (bucket_seconds, count) = range.buckets();

    let rhythm = Rhythm::of(&monitor);
    let measure = if rhythm.is_some() {
        Measure::Run
    } else {
        Measure::Response
    };

    let buckets = uptime::history_of(measure, &[monitor.id], bucket_seconds, count)
        .await?
        .remove(&monitor.id)
        .unwrap_or_default();
    let down_seconds = uptime::downtime_of(&monitor, &buckets).await?;
    let timings = match buckets.first() {
        Some(first) => uptime::timings(measure, monitor.id, first.starts_at).await?,
        None => uptime::Timings::default(),
    };
    let results = monitor
        .check_results()
        .order_by(CheckResult::checked_at.desc())
        .order_by(CheckResult::id.desc())
        .limit(RECENT_RESULTS)
        .get()
        .await?;
    let results = readable_by(&user, results);
    // A moment that is no bucket of this range, such as one kept from another range, selects nothing...
    let is_bucket = |moment: &i64| buckets.iter().any(|bucket| bucket.starts_at == *moment);
    let selected = match query.at.filter(is_bucket) {
        Some(at) => {
            let ends_at = query.to.filter(is_bucket).map_or(at, |to| to.max(at)) + bucket_seconds;
            let results = monitor
                .check_results()
                .filter(
                    CheckResult::checked_at.ge(Timestamp::from_second(at)?)
                        & CheckResult::checked_at.lt(Timestamp::from_second(ends_at)?),
                )
                .order_by(CheckResult::checked_at.desc())
                .order_by(CheckResult::id.desc())
                .limit(SELECTED_RESULTS)
                .get()
                .await?;
            let results = readable_by(&user, results);

            Some(json!({ "starts_at": at, "ends_at": ends_at, "results": results }))
        }
        None => None,
    };
    let incidents = monitor
        .incidents()
        .order_by(Incident::started_at.desc())
        .limit(RECENT_INCIDENTS)
        .get()
        .await?;
    let settings = json!({
        "timeout_seconds": monitor.timeout_seconds,
        "retries": monitor.retries,
        "inverted": monitor.inverted,
        "push": rhythm.map(|rhythm| json!({
            "schedule": rhythm.schedule(),
            "grace_seconds": rhythm.grace_seconds(),
            "max_run_seconds": rhythm.max_run_seconds(),
            "expected_at": monitor.expected_at,
            "run_started_at": monitor.run_started_at,
        })),
        "created_at": monitor.created_at,
    });
    let now = laravel::now().timestamp();
    let windows: Vec<(MaintenanceWindow, Occurrence)> = maintenance::ahead()
        .await?
        .into_iter()
        .filter(|(window, _)| window.covers(monitor.id))
        .collect();
    let is_under_maintenance = windows.iter().any(|(_, next)| next.starts_at <= now);
    let maintenance: Vec<Value> = windows
        .iter()
        .map(|(window, next)| {
            json!({
                "id": window.id,
                "title": window.title,
                "starts_at": next.starts_at,
                "ends_at": next.ends_at,
                "recurrence": window.recurrence,
                "active": next.starts_at <= now,
            })
        })
        .collect();

    let service = services::by_monitor().await?.remove(&monitor.id);

    Ok(inertia::render(
        "monitors/Show",
        props! {
            monitor => summarize(&monitor, buckets, down_seconds, is_under_maintenance, service),
            range,
            results,
            selected,
            timings,
            incidents,
            settings,
            maintenance,
            managedBy => &monitor.managed_by,
            alerting => alerting(&monitor).await?,
            activity => activity(&user, &monitor).await?,
        },
    ))
}

/// The results as this person may see them: what a job printed is for admins.
pub fn readable_by(user: &User, results: Vec<CheckResult>) -> Vec<CheckResult> {
    if user.is_admin() {
        return results;
    }

    results.into_iter().map(CheckResult::without_output).collect()
}

/// Who hears of it when the monitor goes down: the automations that take it in, and the channels that count as
/// the monitor's own, which those automations may alert. `names_channels` tells whether one of them alerts
/// channels of its own choice, so an outage is heard of even when the monitor has none.
async fn alerting(monitor: &Monitor) -> laravel::Result<Value> {
    let flow_ids: Vec<Uuid> = matching::alerting_triggers_for(EventType::MonitorDown, monitor)
        .await?
        .iter()
        .map(|trigger| trigger.flow_id)
        .collect();
    let flows = Flow::query()
        .filter(Flow::id.is_in(&flow_ids) & Flow::enabled.eq(true) & Flow::archived_at.is_null())
        .order_by(Flow::name.asc())
        .get()
        .await?;
    let channels = if monitor.alert_all_channels {
        NotificationChannel::query()
    } else {
        monitor.notification_channels().query()
    }
    .filter(NotificationChannel::enabled.eq(true))
    .order_by(NotificationChannel::name.asc())
    .get()
    .await?;

    let version_ids: Vec<Uuid> = flows.iter().filter_map(|flow| flow.published_version_id).collect();
    let mut names_channels = false;
    for version in FlowVersion::find_many(version_ids).await? {
        names_channels = names_channels || effects::names_enabled_channels(&version.graph).await?;
    }

    Ok(json!({
        "automations": flows.iter().map(|flow| json!({ "id": flow.id, "name": flow.name })).collect::<Vec<_>>(),
        "channels": channels
            .iter()
            .map(|channel| json!({ "id": channel.id, "name": channel.name, "kind": channel.kind }))
            .collect::<Vec<_>>(),
        "all_channels": monitor.alert_all_channels,
        "names_channels": names_channels,
    }))
}

/// The latest of what happened to the monitor and who did it. The log is for admins, so viewers get none.
async fn activity(user: &User, monitor: &Monitor) -> laravel::Result<Option<Vec<LogEntry>>> {
    if !user.is_admin() {
        return Ok(None);
    }

    let entries = LogEntry::query()
        .filter(LogEntry::subject_kind.eq(Monitor::KIND) & LogEntry::subject_id.eq(monitor.id))
        .order_by(LogEntry::created_at.desc())
        .order_by(LogEntry::id.desc())
        .limit(ACTIVITY_LIMIT)
        .get()
        .await?;

    Ok(Some(entries))
}

#[laravel::input]
#[validate(authenticated)]
// The host is required for five kinds, and a `required_if` names one, so it is written out for each.
#[allow(clippy::duplicated_attributes)]
pub struct MonitorForm {
    #[validate(required, max_length(255))]
    name: String,
    kind: ProbeKind,
    /// Up to a day, and up to 31 days for a push monitor.
    #[validate(required, between(20, 2678400))]
    interval_seconds: i32,
    #[validate(required, between(1, 60), lt(interval_seconds).message("The timeout must be shorter than the interval."))]
    timeout_seconds: i32,
    #[serde(default)]
    #[validate(between(0, 10))]
    retries: i32,
    #[validate(between(10, 3600))]
    retry_interval_seconds: Option<i32>,
    /// A push monitor whose job runs at set moments has a cron expression; without one it is expected every interval.
    #[validate(required_with(cron_timezone).message("Enter when the job runs, or choose an interval."), max_length(255), label = "schedule")]
    cron_expression: Option<String>,
    #[validate(required_with(cron_expression), timezone, label = "time zone")]
    cron_timezone: Option<String>,
    /// How late a push monitor's job may be.
    #[validate(required_if(kind, "push").message("The grace period field is required."), between(60, 86400), label = "grace period")]
    grace_seconds: Option<i32>,
    /// How long a push monitor's job may take once it said it started; empty allows it the grace period.
    #[validate(between(60, 604800), label = "maximum run time")]
    max_run_seconds: Option<i32>,
    /// After how many failures in a row a push monitor alerts. The other kinds say how many `retries` they get.
    #[validate(between(1, 11), label = "number of failures")]
    alert_after: Option<i32>,
    #[validate(between(1, 10080))]
    reminder_minutes: Option<i32>,
    #[validate(between(1, 60000))]
    degraded_after_ms: Option<i32>,
    #[validate(between(1, 365))]
    certificate_warning_days: Option<i32>,

    #[validate(required_if(kind, "http").message("The URL field is required."), url, max_length(2048), label = "URL")]
    url: Option<String>,
    method: Option<HttpMethod>,
    #[validate(max_items(20))]
    headers: Option<Vec<HeaderField>>,
    #[validate(max_length(10000))]
    body: Option<String>,
    auth_type: Option<AuthKind>,
    #[validate(required_if(auth_type, "basic").message("The username field is required."), max_length(255), label = "username")]
    auth_username: Option<String>,
    #[validate(max_length(255))]
    auth_password: Option<String>,
    #[validate(required_if(auth_type, "bearer").message("The token field is required."), max_length(4096), label = "token")]
    auth_token: Option<String>,
    /// Codes and ranges separated by commas, such as `200-299, 401`.
    #[validate(max_length(255))]
    accepted_statuses: Option<String>,
    ignore_tls_errors: Option<bool>,
    #[validate(between(0, 20))]
    max_redirects: Option<u8>,
    #[validate(max_length(255))]
    keyword: Option<String>,
    keyword_absent: Option<bool>,
    #[validate(max_length(255), required_with(json_value))]
    json_path: Option<String>,
    json_operator: Option<JsonOperator>,
    #[validate(max_length(255), required_with(json_path))]
    json_value: Option<String>,
    inverted: Option<bool>,
    #[validate(
        required_if(kind, "tcp").message("The host field is required."),
        required_if(kind, "ping").message("The host field is required."),
        required_if(kind, "dns").message("The host field is required."),
        required_if(kind, "certificate").message("The host field is required."),
        required_if(kind, "domain").message("The host field is required."),
        max_length(255)
    )]
    host: Option<String>,
    #[validate(required_if(kind, "tcp").message("The port field is required."), between(1, 65535))]
    port: Option<u16>,
    #[validate(required_if(kind, "dns").message("The record type field is required."))]
    record_type: Option<DnsRecordType>,
    #[validate(max_length(255))]
    expected: Option<String>,
    #[validate(between(0, 365))]
    min_days_remaining: Option<i64>,

    #[validate(max_items(20))]
    tags: Option<Vec<TagChoice>>,
    #[validate(max_length(64))]
    group: Sometimes<Option<String>>,
    #[validate(max_length(32))]
    environment: Sometimes<Option<String>>,
    alert_all_channels: Option<bool>,
    #[validate(max_items(100))]
    notification_channel_ids: Option<Vec<Uuid>>,
}

#[laravel::input]
#[derive(Clone)]
pub struct HeaderField {
    #[validate(required, max_length(100), regex(r"\A[A-Za-z0-9_.-]+\z").message("A header name holds letters, digits, dashes, dots and underscores."))]
    name: String,
    #[validate(max_length(4096))]
    value: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Basic,
    Bearer,
}

pub async fn create(Query(query): Query<CreateQuery>) -> laravel::Result<Page> {
    let original = match query.from {
        Some(id) => Monitor::find(id).await?,
        None => None,
    };
    let monitor = match original {
        Some(original) => copy_of(original).await?,
        None => new_monitor(),
    };

    Ok(inertia::render(
        "monitors/Create",
        props! {
            monitor,
            tagOptions => Tag::query().order_by(Tag::name.asc()).get().await?,
            groupOptions => group_options().await?,
            environmentOptions => environment_options().await?,
            channels => channel_options().await?,
        },
    ))
}

/// The form filled in like the original, as a monitor of its own: no id, and a name that tells the two apart.
async fn copy_of(mut original: Monitor) -> laravel::Result<Value> {
    original
        .load((
            Monitor::tags,
            Monitor::notification_channels,
            Monitor::group,
            Monitor::environment,
        ))
        .await?;
    let mut values = form_values(&original);

    if let Some(values) = values.as_object_mut() {
        values.remove("id");
        values.insert("name".into(), json!(format!("{} (copy)", original.name)));
    }

    Ok(values)
}

fn new_monitor() -> Value {
    json!({
                "name": "",
                "kind": "http",
                "interval_seconds": 60,
                "timeout_seconds": 10,
                "retries": 2,
                "retry_interval_seconds": 15,
                "reminder_minutes": null,
                "degraded_after_ms": null,
                "certificate_warning_days": DEFAULT_CERTIFICATE_WARNING_DAYS,
                "inverted": false,
                "tags": [],
                "group": null,
                "environment": null,
                "alert_all_channels": true,
        "notification_channel_ids": [],
    })
}

pub async fn store(Valid(form): Valid<MonitorForm>) -> laravel::Result<Redirect> {
    let settings = form.settings()?;
    form.reject_unknown_host(&settings.probe, None).await?;
    let monitor = monitor_actions::create(settings).await?;

    logs::record(Event::MonitorCreated).on(&monitor).await?;
    toast::success("monitor_created", &monitor.name)?;

    // A new push monitor lands on its edit page, the only place that shows the heartbeat URL...
    if monitor.probe.kind() == ProbeKind::Push {
        return Ok(redirect!(edit, &monitor));
    }

    Ok(redirect!(index))
}

pub async fn edit(mut monitor: Monitor) -> laravel::Result<Page> {
    monitor
        .load((
            Monitor::tags,
            Monitor::notification_channels,
            Monitor::group,
            Monitor::environment,
        ))
        .await?;
    let push_url = match &monitor.push_token {
        Some(token) if monitor.probe.kind() == ProbeKind::Push => Some(route!(heartbeats::store, token)?),
        _ => None,
    };

    Ok(inertia::render(
        "monitors/Edit",
        props! {
            monitor => form_values(&monitor),
            paused => monitor.paused,
            managedBy => monitor.managed_by,
            pushUrl => push_url,
            tagOptions => Tag::query().order_by(Tag::name.asc()).get().await?,
            groupOptions => group_options().await?,
            environmentOptions => environment_options().await?,
            channels => channel_options().await?,
        },
    ))
}

pub async fn update(monitor: Monitor, Valid(form): Valid<MonitorForm>) -> laravel::Result<Redirect> {
    let settings = form.settings()?;
    form.reject_unknown_host(&settings.probe, Some(&monitor.probe)).await?;
    let saved = monitor_actions::update(monitor, |_| Ok(settings)).await?;

    saved.log(Event::MonitorCreated, Event::MonitorUpdated).await?;
    let monitor = saved.into_inner();
    toast::success("monitor_updated", &monitor.name)?;

    Ok(redirect!(index))
}

pub async fn destroy(monitor: Monitor) -> laravel::Result<Redirect> {
    let entry = logs::record(Event::MonitorDeleted).on(&monitor);
    toast::success("monitor_deleted", &monitor.name)?;
    monitor_actions::delete(monitor).await?;
    entry.await?;

    Ok(redirect!(index))
}

impl MonitorForm {
    fn probe(&self) -> laravel::Result<Probe> {
        if self.timeout_seconds >= self.interval_seconds {
            invalid!(timeout_seconds => "The timeout must be shorter than the interval.");
        }

        let probe = match self.kind {
            ProbeKind::Http => Probe::Http(HttpProbe {
                url: self.required_url()?,
                method: self.method.unwrap_or_default(),
                headers: self.http_headers(),
                // The form hides the body for these methods, so one typed earlier is not sent along...
                body: self
                    .body
                    .clone()
                    .filter(|_| !matches!(self.method, None | Some(HttpMethod::Get | HttpMethod::Head))),
                auth: self.auth()?,
                accepted_statuses: self.status_ranges()?,
                ignore_tls_errors: self.ignore_tls_errors.unwrap_or(false),
                max_redirects: self.max_redirects,
                keyword: self.keyword.clone(),
                keyword_absent: self.keyword.is_some() && self.keyword_absent.unwrap_or(false),
                json: self.json_assertion()?,
            }),
            ProbeKind::Tcp => {
                let Some(port) = self.port else {
                    invalid!(port => "The port field is required.");
                };

                Probe::Tcp {
                    host: self.required_host()?,
                    port,
                }
            }
            ProbeKind::Ping => Probe::Ping {
                host: self.required_host()?,
            },
            ProbeKind::Dns => {
                let Some(record_type) = self.record_type else {
                    invalid!(record_type => "The record type field is required.");
                };

                Probe::Dns {
                    hostname: self.required_host()?,
                    record_type,
                    expected: self.expected.clone(),
                }
            }
            ProbeKind::Certificate => Probe::Certificate {
                host: self.required_host()?,
                port: self.port.unwrap_or(443),
                min_days_remaining: self.min_days_remaining.unwrap_or(14),
            },
            ProbeKind::Domain => {
                let domain = self.required_host()?.to_ascii_lowercase();

                if !domains::is_name(&domain) {
                    invalid!(host => "Enter a domain name such as example.com, without https:// or a path.");
                }

                Probe::Domain {
                    domain,
                    min_days_remaining: self.min_days_remaining.unwrap_or(30),
                }
            }
            ProbeKind::Push => Probe::Push(PushProbe {
                schedule: self.schedule()?,
                grace_seconds: self.grace_seconds,
                max_run_seconds: self.max_run_seconds,
            }),
        };

        Ok(probe)
    }

    fn schedule(&self) -> laravel::Result<Option<CronSchedule>> {
        let Some((expression, timezone)) = self.cron_expression.clone().zip(self.cron_timezone.clone()) else {
            return Ok(None);
        };
        let schedule = CronSchedule { expression, timezone };

        if let Some(problem) = schedule.problem() {
            invalid!(cron_expression => problem);
        }

        Ok(Some(schedule))
    }

    fn json_assertion(&self) -> laravel::Result<Option<JsonAssertion>> {
        let Some((path, value)) = self.json_path.clone().zip(self.json_value.clone()) else {
            return Ok(None);
        };
        let operator = self.json_operator.unwrap_or_default();

        if operator.compares_numbers() && value.trim().parse::<f64>().is_err() {
            invalid!(json_value => "Enter a number to compare against.");
        }

        Ok(Some(JsonAssertion { path, operator, value }))
    }

    fn http_headers(&self) -> Vec<HttpHeader> {
        self.headers
            .iter()
            .flatten()
            .map(|header| HttpHeader {
                name: header.name.clone(),
                value: Some(header.value.clone().unwrap_or_default()),
            })
            .collect()
    }

    fn auth(&self) -> laravel::Result<Option<HttpAuth>> {
        let auth = match self.auth_type {
            Some(AuthKind::Basic) => {
                let Some(username) = self.auth_username.clone() else {
                    invalid!(auth_username => "The username field is required.");
                };

                HttpAuth::Basic {
                    username,
                    password: self.auth_password.clone(),
                }
            }
            Some(AuthKind::Bearer) => {
                if self.auth_token.is_none() {
                    invalid!(auth_token => "The token field is required.");
                }

                HttpAuth::Bearer {
                    token: self.auth_token.clone(),
                }
            }
            None => return Ok(None),
        };

        Ok(Some(auth))
    }

    fn status_ranges(&self) -> laravel::Result<Vec<StatusRange>> {
        let mut ranges = Vec::new();

        for part in self.accepted_statuses.iter().flat_map(|text| text.split(',')) {
            match part.parse() {
                Ok(range) => ranges.push(range),
                Err(problem) => invalid!(accepted_statuses => problem),
            }
        }

        if ranges.len() > 10 {
            invalid!(accepted_statuses => "Enter at most 10 codes or ranges.");
        }

        Ok(ranges)
    }

    fn required_url(&self) -> laravel::Result<String> {
        match &self.url {
            Some(url) => Ok(url.clone()),
            None => invalid!(url => "The URL field is required."),
        }
    }

    fn required_host(&self) -> laravel::Result<String> {
        match &self.host {
            Some(host) => Ok(host.clone()),
            None => invalid!(host => "The host field is required."),
        }
    }

    // A monitor that already points at the host is left alone, so its other settings stay editable...
    async fn reject_unknown_host(&self, probe: &Probe, stored: Option<&Probe>) -> laravel::Result<()> {
        if stored.is_some_and(|stored| stored.target() == probe.target()) {
            return Ok(());
        }

        let Some(host) = hosts::unknown(probe).await else {
            return Ok(());
        };
        let message = format!("The host {host} does not exist. Check the address for a typing mistake.");

        match self.kind {
            ProbeKind::Http => invalid!(url => message),
            _ => invalid!(host => message),
        }
    }

    fn settings(&self) -> laravel::Result<MonitorSettings> {
        let is_push = self.kind == ProbeKind::Push;

        if !is_push && self.interval_seconds > 86_400 {
            invalid!(interval_seconds => "The interval seconds field must be between 20 and 86400.");
        }

        Ok(MonitorSettings {
            name: self.name.clone(),
            probe: self.probe()?,
            interval_seconds: self.interval_seconds,
            timeout_seconds: self.timeout_seconds,
            retries: if is_push {
                self.alert_after.unwrap_or(1) - 1
            } else {
                self.retries
            },
            retry_interval_seconds: self.retry_interval_seconds.filter(|_| !is_push),
            reminder_minutes: self.reminder_minutes,
            degraded_after_ms: self.degraded_after_ms,
            certificate_warning_days: self.certificate_warning_days,
            // The form hides the choice for a push monitor, which has no check to turn around...
            inverted: !is_push && self.inverted.unwrap_or(false),
            tags: self.tags.clone(),
            group: self.group.present().cloned(),
            environment: self.environment.present().cloned(),
            alert_all_channels: self.alert_all_channels,
            notification_channel_ids: self.notification_channel_ids.clone(),
            paused: None,
            identity: Identity::default(),
        })
    }
}

fn form_values(monitor: &Monitor) -> Value {
    let mut values = json!({
        "id": monitor.id,
        "name": monitor.name,
        "kind": monitor.probe.kind(),
        "interval_seconds": monitor.interval_seconds,
        "timeout_seconds": monitor.timeout_seconds,
        "retries": monitor.retries,
        "retry_interval_seconds": monitor.retry_interval_seconds,
        "reminder_minutes": monitor.reminder_minutes,
        "degraded_after_ms": monitor.degraded_after_ms,
        "certificate_warning_days": monitor.certificate_warning_days,
        "inverted": monitor.inverted,
        "tags": Tag::sorted(&monitor.tags),
        "group": monitor.group.as_ref().map(|group| &group.name),
        "environment": monitor.environment.as_ref().map(|environment| &environment.name),
        "alert_all_channels": monitor.alert_all_channels,
        "notification_channel_ids": monitor
            .notification_channels
            .iter()
            .map(|channel| channel.id)
            .collect::<Vec<_>>(),
    });

    // Like a channel's, the edit form is the one place a monitor's secrets go back to the browser...
    let probe = match &*monitor.probe {
        Probe::Http(http) => {
            let (auth_type, auth_username, auth_password, auth_token) = match &http.auth {
                Some(HttpAuth::Basic { username, password }) => {
                    (Some(AuthKind::Basic), Some(username), password.as_ref(), None)
                }
                Some(HttpAuth::Bearer { token }) => (Some(AuthKind::Bearer), None, None, token.as_ref()),
                None => (None, None, None, None),
            };
            let accepted_statuses: Vec<String> = http.accepted_statuses.iter().map(|range| (*range).into()).collect();

            json!({
                "url": http.url,
                "method": http.method,
                "headers": http.headers,
                "body": http.body,
                "auth_type": auth_type,
                "auth_username": auth_username,
                "auth_password": auth_password,
                "auth_token": auth_token,
                "accepted_statuses": accepted_statuses.join(", "),
                "ignore_tls_errors": http.ignore_tls_errors,
                "max_redirects": http.max_redirects,
                "keyword": http.keyword,
                "keyword_absent": http.keyword_absent,
                "json_path": http.json.as_ref().map(|assertion| &assertion.path),
                "json_operator": http.json.as_ref().map(|assertion| assertion.operator),
                "json_value": http.json.as_ref().map(|assertion| &assertion.value),
            })
        }
        Probe::Tcp { host, port } => json!({ "host": host, "port": port }),
        Probe::Ping { host } => json!({ "host": host }),
        Probe::Dns {
            hostname,
            record_type,
            expected,
        } => {
            json!({ "host": hostname, "record_type": record_type, "expected": expected })
        }
        Probe::Certificate {
            host,
            port,
            min_days_remaining,
        } => {
            json!({ "host": host, "port": port, "min_days_remaining": min_days_remaining })
        }
        Probe::Domain {
            domain,
            min_days_remaining,
        } => json!({ "host": domain, "min_days_remaining": min_days_remaining }),
        // The grace period in use, so a monitor from before it was a setting shows what it had.
        Probe::Push(push) => json!({
            "cron_expression": push.schedule.as_ref().map(|schedule| &schedule.expression),
            "cron_timezone": push.schedule.as_ref().map(|schedule| &schedule.timezone),
            "grace_seconds": push.grace_seconds.unwrap_or(monitor.timeout_seconds.max(60)),
            "max_run_seconds": push.max_run_seconds,
            "alert_after": monitor.retries + 1,
        }),
    };

    if let (Some(values), Value::Object(probe)) = (values.as_object_mut(), probe) {
        values.extend(probe);
    }

    values
}

fn summarize(
    monitor: &Monitor,
    buckets: Vec<Bucket>,
    down_seconds: i64,
    is_under_maintenance: bool,
    service: Option<ServiceRef>,
) -> MonitorSummary {
    let totals = uptime::totals(&buckets);

    MonitorSummary {
        id: monitor.id,
        name: monitor.name.clone(),
        kind: monitor.probe.kind(),
        target: monitor.probe.target(),
        status: monitor.status,
        paused: monitor.paused,
        maintenance: is_under_maintenance,
        degraded: monitor.degraded,
        degraded_after_ms: monitor.degraded_after_ms,
        certificate_expires_at: monitor.certificate_expires_at,
        certificate_warning_days: monitor.certificate_warning_days,
        last_checked_at: monitor.last_checked_at,
        status_changed_at: monitor.status_changed_at,
        interval_seconds: monitor.interval_seconds,
        checks: totals.checks,
        failures: totals.failures,
        uptime: uptime::share(monitor, &buckets, down_seconds),
        avg_response_ms: totals.avg_response_ms,
        buckets,
        tags: Tag::sorted(&monitor.tags),
        group: (*monitor.group).clone(),
        environment: (*monitor.environment).clone(),
        service,
    }
}

// Groups follow each other by name and monitors outside any group come last, each run in the name order it was loaded in...
fn sections(monitors: &[Monitor], maintenance: &Maintenance) -> Vec<Section> {
    let mut ordered: Vec<&Monitor> = monitors.iter().collect();
    ordered.sort_by_key(|monitor| {
        let group = monitor.group.as_ref();

        (group.is_none(), group.map(|group| group.name.to_lowercase()))
    });

    let mut sections: Vec<(Option<MonitorGroup>, Vec<&Monitor>)> = Vec::new();

    for monitor in ordered {
        match sections.last_mut() {
            Some((group, members)) if group.as_ref().map(|group| group.id) == monitor.group_id => members.push(monitor),
            _ => sections.push(((*monitor.group).clone(), vec![monitor])),
        }
    }

    sections
        .into_iter()
        .map(|(group, members)| Section {
            group,
            status: groups::status(
                members
                    .iter()
                    .map(|monitor| monitor.display_status(maintenance.covers(monitor.id))),
            ),
        })
        .collect()
}

async fn group_options() -> laravel::Result<Vec<MonitorGroup>> {
    MonitorGroup::query().order_by(MonitorGroup::name.asc()).get().await
}

async fn environment_options() -> laravel::Result<Vec<MonitorEnvironment>> {
    MonitorEnvironment::query()
        .order_by(MonitorEnvironment::name.asc())
        .get()
        .await
}

async fn channel_options() -> laravel::Result<Vec<Value>> {
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name.asc())
        .order_by(NotificationChannel::id.asc())
        .get()
        .await?;

    Ok(channels.iter().map(NotificationChannel::listing).collect())
}
