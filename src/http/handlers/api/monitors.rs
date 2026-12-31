use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::validation::{Sometimes, invalid};
use serde::Serialize;

use crate::actions::identity::{Identity, Key, Saved};
use crate::actions::logs::{self, Event};
use crate::actions::monitors::{self as monitor_actions, MonitorSettings};
use crate::actions::tags::TagChoice;
use crate::http::handlers::api::filters;
use crate::http::handlers::heartbeats;
use crate::models::{
    ManagedBy, Monitor, MonitorEnvironment, MonitorGroup, MonitorStatus, NotificationChannel, Probe, ProbeKind, Tag,
};

#[derive(Serialize)]
pub struct MonitorResource {
    id: Uuid,
    name: String,
    /// Header values, passwords and tokens are secrets and are left out.
    probe: Probe,
    interval_seconds: i32,
    timeout_seconds: i32,
    retries: i32,
    retry_interval_seconds: Option<i32>,
    reminder_minutes: Option<i32>,
    /// A passing check slower than this many milliseconds counts as degraded.
    degraded_after_ms: Option<i32>,
    inverted: bool,
    paused: bool,
    status: MonitorStatus,
    /// Whether the latest check passed but was slower than `degraded_after_ms`.
    degraded: bool,
    /// When the certificate an HTTPS monitor's host presents runs out, as of the latest check.
    certificate_expires_at: Option<Timestamp>,
    /// Alerts once the certificate has fewer than this many days left.
    certificate_warning_days: Option<i32>,
    last_checked_at: Option<Timestamp>,
    status_changed_at: Option<Timestamp>,
    /// Where a push monitor's service reports in; absent for every other kind.
    push_url: Option<String>,
    tags: Vec<Tag>,
    group: Option<MonitorGroup>,
    environment: Option<MonitorEnvironment>,
    /// When false, only `notification_channel_ids` are alerted, and an empty list alerts nobody.
    alert_all_channels: bool,
    notification_channel_ids: Vec<Uuid>,
    /// What scripts and tools find it by.
    key: Option<String>,
    managed_by: Option<ManagedBy>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl MonitorResource {
    pub async fn new(mut monitor: Monitor) -> laravel::Result<Self> {
        monitor
            .load_missing((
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

        Ok(Self {
            id: monitor.id,
            name: monitor.name,
            probe: monitor.probe.without_secrets(),
            interval_seconds: monitor.interval_seconds,
            timeout_seconds: monitor.timeout_seconds,
            retries: monitor.retries,
            retry_interval_seconds: monitor.retry_interval_seconds,
            reminder_minutes: monitor.reminder_minutes,
            degraded_after_ms: monitor.degraded_after_ms,
            inverted: monitor.inverted,
            paused: monitor.paused,
            status: monitor.status,
            degraded: monitor.degraded,
            certificate_expires_at: monitor.certificate_expires_at,
            certificate_warning_days: monitor.certificate_warning_days,
            last_checked_at: monitor.last_checked_at,
            status_changed_at: monitor.status_changed_at,
            push_url,
            tags: Tag::sorted(&monitor.tags),
            group: (*monitor.group).clone(),
            environment: (*monitor.environment).clone(),
            alert_all_channels: monitor.alert_all_channels,
            notification_channel_ids: monitor.notification_channels.iter().map(|channel| channel.id).collect(),
            key: monitor.key,
            managed_by: monitor.managed_by,
            created_at: monitor.created_at,
            updated_at: monitor.updated_at,
        })
    }
}

#[laravel::input]
#[validate(authenticated)]
pub struct MonitorInput {
    #[validate(required, max_length(255))]
    name: String,
    probe: Probe,
    interval_seconds: Option<i32>,
    timeout_seconds: Option<i32>,
    retries: Option<i32>,
    retry_interval_seconds: Option<i32>,
    reminder_minutes: Option<i32>,
    degraded_after_ms: Option<i32>,
    certificate_warning_days: Option<i32>,
    inverted: Option<bool>,
    /// Omitted keeps the monitor's tags; a list replaces them.
    #[validate(max_items(20))]
    tags: Option<Vec<TagChoice>>,
    /// Omitted keeps the monitor's group, `null` takes it out of its group.
    #[validate(max_length(64))]
    group: Sometimes<Option<String>>,
    /// Omitted keeps the monitor's environment, `null` clears it.
    #[validate(max_length(32))]
    environment: Sometimes<Option<String>>,
    alert_all_channels: Option<bool>,
    #[validate(max_items(100), each(exists(NotificationChannel::id)))]
    notification_channel_ids: Option<Vec<Uuid>>,
    /// Omitted leaves a paused monitor paused.
    paused: Option<bool>,
    /// Omitted keeps the monitor's key, `null` clears it.
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

/// The fields of a monitor to change; every field left out stays as it is.
#[laravel::input]
#[validate(authenticated)]
pub struct MonitorPatch {
    #[validate(required, max_length(255))]
    name: Sometimes<String>,
    /// Replaces the whole probe. Secrets it leaves out are kept, as in an update.
    probe: Sometimes<Probe>,
    interval_seconds: Sometimes<i32>,
    timeout_seconds: Sometimes<i32>,
    retries: Sometimes<i32>,
    retry_interval_seconds: Sometimes<Option<i32>>,
    reminder_minutes: Sometimes<Option<i32>>,
    degraded_after_ms: Sometimes<Option<i32>>,
    certificate_warning_days: Sometimes<Option<i32>>,
    inverted: Sometimes<bool>,
    #[validate(max_items(20))]
    tags: Option<Vec<TagChoice>>,
    #[validate(max_length(64))]
    group: Sometimes<Option<String>>,
    #[validate(max_length(32))]
    environment: Sometimes<Option<String>>,
    alert_all_channels: Option<bool>,
    #[validate(max_items(100), each(exists(NotificationChannel::id)))]
    notification_channel_ids: Option<Vec<Uuid>>,
    paused: Option<bool>,
    #[validate(Key)]
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<ManagedBy>>,
}

/// Which monitors to list: those that match every filter that is given.
#[laravel::query]
pub struct MonitorFilters {
    name: Sometimes<Option<String>>,
    tag: Sometimes<Option<String>>,
    group: Sometimes<Option<String>>,
    environment: Sometimes<Option<String>>,
    key: Sometimes<Option<String>>,
    managed_by: Sometimes<Option<String>>,
}

pub async fn index(Query(filters): Query<MonitorFilters>) -> laravel::Result<Json<Vec<MonitorResource>>> {
    let managed_by = filters::managed_by(&filters.managed_by)?;
    let monitors = Monitor::query()
        .filter(filters::text("name", &filters.name)?.map(|name| Monitor::name.eq(name)))
        .filter(filters::text("key", &filters.key)?.map(|key| Monitor::key.eq(key)))
        .filter(managed_by.map(|by| by.matches(Monitor::managed_by)));
    let monitors = match filters::text("tag", &filters.tag)? {
        Some(name) => {
            let tags = filters::ids_named(Tag::all().await?, name, |tag| (tag.id, &tag.name));

            monitors.has_where(Monitor::tags, Tag::id.is_in(tags))
        }
        None => monitors,
    };
    let monitors = match filters::text("group", &filters.group)? {
        Some(name) => {
            let groups = filters::ids_named(MonitorGroup::all().await?, name, |group| (group.id, &group.name));

            monitors.filter(Monitor::group_id.is_in(groups))
        }
        None => monitors,
    };
    let monitors = match filters::text("environment", &filters.environment)? {
        Some(name) => {
            let environments = MonitorEnvironment::all().await?;
            let environments =
                filters::ids_named(environments, name, |environment| (environment.id, &environment.name));

            monitors.filter(Monitor::environment_id.is_in(environments))
        }
        None => monitors,
    };
    let monitors = monitors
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

    let mut resources = Vec::with_capacity(monitors.len());
    for monitor in monitors {
        resources.push(MonitorResource::new(monitor).await?);
    }

    Ok(Json(resources))
}

pub async fn store(Valid(input): Valid<MonitorInput>) -> laravel::Result<(StatusCode, Json<MonitorResource>)> {
    let monitor = monitor_actions::create(input.settings(None)?).await?;
    logs::record(Event::MonitorCreated).on(&monitor).await?;

    Ok((StatusCode::CREATED, Json(MonitorResource::new(monitor).await?)))
}

pub async fn show(monitor: Monitor) -> laravel::Result<Json<MonitorResource>> {
    Ok(Json(MonitorResource::new(monitor).await?))
}

pub async fn update(monitor: Monitor, Valid(input): Valid<MonitorInput>) -> laravel::Result<Json<MonitorResource>> {
    let saved = monitor_actions::update(monitor, |stored| input.settings(Some(&stored.probe))).await?;

    logged(saved).await
}

/// Changes only the fields that are sent.
pub async fn patch(monitor: Monitor, Valid(patch): Valid<MonitorPatch>) -> laravel::Result<Json<MonitorResource>> {
    let saved = monitor_actions::update(monitor, |stored| patch.settings(stored)).await?;

    logged(saved).await
}

async fn logged(saved: Saved<Monitor>) -> laravel::Result<Json<MonitorResource>> {
    saved.log(Event::MonitorCreated, Event::MonitorUpdated).await?;

    Ok(Json(MonitorResource::new(saved.into_inner()).await?))
}

pub async fn destroy(monitor: Monitor) -> laravel::Result<StatusCode> {
    let entry = logs::record(Event::MonitorDeleted).on(&monitor);
    monitor_actions::delete(monitor).await?;
    entry.await?;

    Ok(StatusCode::NO_CONTENT)
}

impl MonitorInput {
    // Responses leave a probe's secrets out, so a probe sent back without them keeps the stored ones...
    pub fn settings(self, stored: Option<&Probe>) -> laravel::Result<MonitorSettings> {
        let identity = Identity::new(&self.key, &self.managed_by);
        let probe = with_stored_secrets(self.probe, stored)?;

        // A push monitor alerts at the first failure: a retry of a daily job is a day later.
        let is_push = probe.kind() == ProbeKind::Push;
        // The quick retry belongs to the default retries; retries someone chose wait the normal interval unless told otherwise.
        let retry_interval_seconds = match self.retries {
            Some(_) => self.retry_interval_seconds,
            None if is_push => self.retry_interval_seconds,
            None => self.retry_interval_seconds.or(Some(15)),
        };

        let settings = MonitorSettings {
            name: self.name,
            probe,
            interval_seconds: self.interval_seconds.unwrap_or(60),
            timeout_seconds: self.timeout_seconds.unwrap_or(10),
            retries: self.retries.unwrap_or(if is_push { 0 } else { 2 }),
            retry_interval_seconds,
            reminder_minutes: self.reminder_minutes,
            degraded_after_ms: self.degraded_after_ms,
            certificate_warning_days: self.certificate_warning_days,
            inverted: self.inverted.unwrap_or(false),
            tags: self.tags,
            group: self.group.present().cloned(),
            environment: self.environment.present().cloned(),
            alert_all_channels: self.alert_all_channels,
            notification_channel_ids: self.notification_channel_ids,
            paused: self.paused,
            identity,
        };

        checked(settings)
    }
}

impl MonitorPatch {
    fn settings(self, stored: &Monitor) -> laravel::Result<MonitorSettings> {
        let probe = match self.probe.present() {
            Some(probe) => with_stored_secrets(probe.clone(), Some(&stored.probe))?,
            None => (*stored.probe).clone(),
        };
        let or = |sent: Sometimes<i32>, stored: i32| sent.present().copied().unwrap_or(stored);
        let or_none = |sent: Sometimes<Option<i32>>, stored: Option<i32>| sent.present().copied().unwrap_or(stored);

        checked(MonitorSettings {
            name: self.name.present().unwrap_or(&stored.name).clone(),
            probe,
            interval_seconds: or(self.interval_seconds, stored.interval_seconds),
            timeout_seconds: or(self.timeout_seconds, stored.timeout_seconds),
            retries: or(self.retries, stored.retries),
            retry_interval_seconds: or_none(self.retry_interval_seconds, stored.retry_interval_seconds),
            reminder_minutes: or_none(self.reminder_minutes, stored.reminder_minutes),
            degraded_after_ms: or_none(self.degraded_after_ms, stored.degraded_after_ms),
            certificate_warning_days: or_none(self.certificate_warning_days, stored.certificate_warning_days),
            inverted: self.inverted.present().copied().unwrap_or(stored.inverted),
            tags: self.tags,
            group: self.group.present().cloned(),
            environment: self.environment.present().cloned(),
            alert_all_channels: self.alert_all_channels,
            notification_channel_ids: self.notification_channel_ids,
            paused: self.paused,
            identity: Identity::new(&self.key, &self.managed_by),
        })
    }
}

fn with_stored_secrets(probe: Probe, stored: Option<&Probe>) -> laravel::Result<Probe> {
    match stored {
        // Without this the new login would be stored, and sent, with no password at all...
        Some(stored) if probe.drops_password_of(stored) => {
            invalid!("probe.auth.password".to_string() => "Send the password again when the username changes.")
        }
        Some(stored) => {
            if let Some(field) = probe.secret_for_another_server(stored) {
                invalid!(field.to_string() => "Send this secret again when the scheme, host or port of the URL changes, or leave the header or login out.");
            }

            Ok(probe.keeping_secrets_of(stored))
        }
        None => Ok(probe),
    }
}

fn checked(settings: MonitorSettings) -> laravel::Result<MonitorSettings> {
    if let Some((field, problem)) = settings.problem() {
        invalid!(field.to_string() => problem);
    }

    Ok(settings)
}
