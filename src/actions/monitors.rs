use std::collections::HashMap;

use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::actions::changes;
use crate::actions::heartbeats::{self, Rhythm};
use crate::actions::identity::{self, Identity, Saved};
use crate::actions::logs::{self, Event};
use crate::actions::maintenance::Maintenance;
use crate::actions::monitor_changes::{self, Known, Stored};
use crate::actions::probes::Outcome;
use crate::actions::tags::{self, TagChoice};
use crate::actions::{
    domains, engine, environments, groups, installation, maintenance, offboarding, rollups, service_incidents, services,
};
use crate::automations::events::{self, EventType};
use crate::automations::flows;
use crate::events::{CertificateExpiring, CertificateRenewed, MonitorStatusChanged};
use crate::jobs::CheckMonitor;
use crate::models::{
    CheckResult, HttpAuth, HttpProbe, Incident, Monitor, MonitorStatus, NotificationChannel, Probe, ProbeKind,
};

/// How often a monitor that is checked from here may be checked, in seconds.
pub const CHECK_INTERVALS: std::ops::RangeInclusive<i32> = 20..=24 * 60 * 60;

/// Everything a person or API client chooses about a monitor.
pub struct MonitorSettings {
    pub name: String,
    pub probe: Probe,
    pub interval_seconds: i32,
    pub timeout_seconds: i32,
    pub retries: i32,
    pub retry_interval_seconds: Option<i32>,
    pub reminder_minutes: Option<i32>,
    pub degraded_after_ms: Option<i32>,
    pub certificate_warning_days: Option<i32>,
    pub inverted: bool,
    /// `None` leaves the monitor's tags as they are.
    pub tags: Option<Vec<TagChoice>>,
    /// The group by name. `None` keeps the current one and `Some(None)` takes the monitor out of its group.
    pub group: Option<Option<String>>,
    /// The environment by name, kept and cleared like `group`.
    pub environment: Option<Option<String>>,
    /// `None` keeps the current choice; a new monitor alerts every channel.
    pub alert_all_channels: Option<bool>,
    /// The channels alerted when not all of them are. `None` keeps the current selection.
    pub notification_channel_ids: Option<Vec<Uuid>>,
    /// `None` leaves a paused monitor paused and a running one running.
    pub paused: Option<bool>,
    pub identity: Identity,
}

impl MonitorSettings {
    /// The field that makes these settings unusable and why, for callers whose input was not validated field by field.
    pub fn problem(&self) -> Option<(&'static str, &'static str)> {
        let is_push = self.probe.kind() == ProbeKind::Push;

        if is_push && !(20..=heartbeats::LONGEST_INTERVAL).contains(&self.interval_seconds) {
            return Some((
                "interval_seconds",
                "The interval of a push monitor must be between 20 and 2678400 seconds.",
            ));
        }

        if !is_push && !CHECK_INTERVALS.contains(&self.interval_seconds) {
            return Some(("interval_seconds", "The interval must be between 20 and 86400 seconds."));
        }

        if !(1..=60).contains(&self.timeout_seconds) || self.timeout_seconds >= self.interval_seconds {
            return Some((
                "timeout_seconds",
                "The timeout must be between 1 and 60 seconds and shorter than the interval.",
            ));
        }

        if !(0..=10).contains(&self.retries) {
            return Some(("retries", "The retries must be between 0 and 10."));
        }

        if self
            .retry_interval_seconds
            .is_some_and(|seconds| !(10..=3600).contains(&seconds))
        {
            return Some((
                "retry_interval_seconds",
                "The retry interval must be between 10 and 3600 seconds.",
            ));
        }

        if self
            .degraded_after_ms
            .is_some_and(|milliseconds| !(1..=60_000).contains(&milliseconds))
        {
            return Some((
                "degraded_after_ms",
                "The slow response threshold must be between 1 and 60000 milliseconds.",
            ));
        }

        if self
            .certificate_warning_days
            .is_some_and(|days| !(1..=365).contains(&days))
        {
            return Some((
                "certificate_warning_days",
                "The certificate warning must be between 1 and 365 days.",
            ));
        }

        if self
            .reminder_minutes
            .is_some_and(|minutes| !(1..=10_080).contains(&minutes))
        {
            return Some(("reminder_minutes", "The reminder must be between 1 and 10080 minutes."));
        }

        if self.inverted && self.probe.kind() == ProbeKind::Push {
            return Some(("inverted", "A push monitor cannot be inverted."));
        }

        self.probe_problem().map(|problem| ("probe", problem))
    }

    fn probe_problem(&self) -> Option<&'static str> {
        match &self.probe {
            Probe::Http(http) => http_problem(http),
            Probe::Tcp { host, port } | Probe::Certificate { host, port, .. }
                if host.trim().is_empty() || *port == 0 =>
            {
                Some("The probe needs a host and a port.")
            }
            Probe::Certificate { min_days_remaining, .. } if !(0..=365).contains(min_days_remaining) => {
                Some("The probe min_days_remaining must be between 0 and 365.")
            }
            Probe::Ping { host } | Probe::Dns { hostname: host, .. } if host.trim().is_empty() => {
                Some("The probe needs a host.")
            }
            Probe::Domain { domain, .. } if !domains::is_name(domain) => {
                Some("The probe domain must be a domain name such as example.com.")
            }
            Probe::Domain { min_days_remaining, .. } if !(0..=365).contains(min_days_remaining) => {
                Some("The probe min_days_remaining must be between 0 and 365.")
            }
            Probe::Push(push) => heartbeats::problem(push),
            _ => None,
        }
    }

    // A push monitor gets its full time to report in before silence counts; anything else is checked right away...
    fn first_expectation(&self) -> (Option<Timestamp>, Timestamp) {
        let now = laravel::now().timestamp();

        match self.rhythm() {
            Some(rhythm) => {
                let next = rhythm.after(now);

                (Some(next.expected_at), next.deadline)
            }
            None => (None, now),
        }
    }

    fn rhythm(&self) -> Option<Rhythm> {
        match &self.probe {
            Probe::Push(push) => Some(Rhythm::new(push, self.interval_seconds, self.timeout_seconds)),
            _ => None,
        }
    }

    /// Whether these settings leave alone what is checked and when, so the next check can stay where it is.
    fn keeps_schedule_of(&self, stored: &Monitor) -> bool {
        match (self.rhythm(), Rhythm::of(stored)) {
            (None, None) => {
                self.probe == *stored.probe
                    && self.interval_seconds == stored.interval_seconds
                    && self.timeout_seconds == stored.timeout_seconds
            }
            (rhythm, stored) => rhythm == stored,
        }
    }

    /// When a stored monitor is expected and checked next under these settings, and since when its job runs.
    fn next_expectation(&self, stored: &Monitor) -> (Option<Timestamp>, Timestamp, Option<Timestamp>) {
        if self.keeps_schedule_of(stored) {
            return (stored.expected_at, stored.next_check_at, stored.run_started_at);
        }

        let Some(rhythm) = self.rhythm() else {
            return (None, laravel::now().timestamp(), None);
        };
        let next = rhythm.after_a_change(stored);
        // A job that is running does not start over because a setting changed.
        let deadline = stored
            .run_started_at
            .map_or(next.deadline, |started_at| rhythm.run_deadline(started_at));

        (Some(next.expected_at), deadline, stored.run_started_at)
    }
}

fn http_problem(http: &HttpProbe) -> Option<&'static str> {
    if !(http.url.starts_with("http://") || http.url.starts_with("https://")) {
        return Some("The probe url must be an http or https URL.");
    }

    if http.headers.len() > 20 {
        return Some("The probe takes at most 20 headers.");
    }

    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };

    if http.headers.iter().any(|header| !is_name(&header.name)) {
        return Some("The probe header names may only hold letters, digits, dashes, dots and underscores.");
    }

    if http.headers.iter().any(|header| header.value.is_none()) {
        return Some("Every probe header needs a value.");
    }

    if http.body.as_ref().is_some_and(|body| body.chars().count() > 10_000) {
        return Some("The probe body may not be longer than 10000 characters.");
    }

    if http.accepted_statuses.len() > 10 {
        return Some("The probe takes at most 10 accepted statuses.");
    }

    if http.max_redirects.is_some_and(|limit| limit > 20) {
        return Some("The probe follows at most 20 redirects.");
    }

    if http
        .json
        .as_ref()
        .is_some_and(|json| json.operator.compares_numbers() && json.value.trim().parse::<f64>().is_err())
    {
        return Some("The probe json value must be a number for this operator.");
    }

    match &http.auth {
        Some(HttpAuth::Basic { username, .. }) if username.is_empty() => Some("The probe auth needs a username."),
        Some(HttpAuth::Bearer { token }) if token.as_ref().is_none_or(|token| token.is_empty()) => {
            Some("The probe auth needs a token.")
        }
        _ => None,
    }
}

pub async fn create(settings: MonitorSettings) -> laravel::Result<Monitor> {
    let key = settings.identity.asked();
    let created = db::transaction(async |_| {
        settings.identity.claim::<Monitor>(None).await?;

        Box::pin(insert(settings)).await
    })
    .await;

    identity::or_taken::<Monitor, _>(created, key.as_deref()).await
}

/// Saves what differs from the stored monitor and nothing else. The settings are made from the monitor as it is once
/// nobody else can change it.
pub async fn update(
    monitor: Monitor,
    settings: impl FnOnce(&Monitor) -> laravel::Result<MonitorSettings>,
) -> laravel::Result<Saved<Monitor>> {
    let mut key = None;
    let settings = |stored: &Monitor| {
        let settings = settings(stored)?;
        key = settings.identity.asked();

        Ok(settings)
    };
    let saved = db::transaction(async |_| Box::pin(change(monitor.id, settings)).await).await;

    identity::or_taken::<Monitor, _>(saved, key.as_deref()).await
}

/// Updates the monitor with this key, or creates it when there is none.
pub async fn put(
    key: &str,
    settings: impl FnOnce(Option<&Monitor>) -> laravel::Result<MonitorSettings>,
) -> laravel::Result<Saved<Monitor>> {
    let saved = db::transaction(async |_| {
        let known = match identity::reserve::<Monitor>(key).await? {
            Some(id) => {
                // A large delete that was holding it takes its key away, and then it is not the one anymore...
                identity::hold_all::<Monitor>(&[id]).await?;
                identity::find::<Monitor>(key).await?
            }
            None => None,
        };

        match known {
            Some(id) => Box::pin(change(id, |stored| settings(Some(stored)))).await,
            None => Ok(Saved::Created(Box::pin(insert(settings(None)?)).await?)),
        }
    })
    .await;

    identity::or_taken::<Monitor, _>(saved, Some(key)).await
}

/// What the names in the settings of a monitor stand for.
pub struct Links {
    pub group_id: Option<Uuid>,
    pub environment_id: Option<Uuid>,
    /// `None` leaves the monitor's tags as they are.
    pub tag_ids: Option<Vec<Uuid>>,
    /// `None` leaves its choice of channels as it is.
    pub channel_ids: Option<Vec<Uuid>>,
}

impl Links {
    /// Makes the labels that do not exist yet. This comes before the monitor is written: a written monitor holds on to its
    /// group, and a new tag waits for whoever is changing a name, who may be waiting for that group.
    async fn resolve(settings: &MonitorSettings, stored: Option<&Monitor>) -> laravel::Result<Self> {
        let group_id = match &settings.group {
            Some(name) => groups::resolve(name.as_deref()).await?,
            None => stored.and_then(|monitor| monitor.group_id),
        };
        let environment_id = match &settings.environment {
            Some(name) => environments::resolve(name.as_deref()).await?,
            None => stored.and_then(|monitor| monitor.environment_id),
        };
        let tag_ids = match &settings.tags {
            Some(choices) => Some(tags::resolve(choices.clone()).await?),
            None => None,
        };
        // Ids of channels deleted while the form was open are dropped instead of failing the save...
        let channel_ids = match &settings.notification_channel_ids {
            Some(ids) => {
                let channels = NotificationChannel::find_many(ids.iter().copied()).await?;

                Some(channels.iter().map(|channel| channel.id).collect())
            }
            None => None,
        };

        Ok(Self {
            group_id,
            environment_id,
            tag_ids,
            channel_ids,
        })
    }
}

// Boxed where it is called, like the other steps of a save: in place a debug build overflows the stack of its thread...
async fn insert(settings: MonitorSettings) -> laravel::Result<Monitor> {
    let links = Links::resolve(&settings, None).await?;

    Box::pin(add(laravel::str::uuid7(), settings, links)).await
}

/// Creates a monitor whose labels exist.
pub async fn add(id: Uuid, settings: MonitorSettings, links: Links) -> laravel::Result<Monitor> {
    let push_token = (settings.probe.kind() == ProbeKind::Push).then(|| laravel::str::random(32));
    let (expected_at, next_check_at) = settings.first_expectation();

    let monitor = create!(Monitor {
        id,
        name: settings.name,
        probe: settings.probe,
        interval_seconds: settings.interval_seconds,
        timeout_seconds: settings.timeout_seconds,
        retries: settings.retries,
        retry_interval_seconds: settings.retry_interval_seconds,
        reminder_minutes: settings.reminder_minutes,
        degraded_after_ms: settings.degraded_after_ms,
        certificate_warning_days: settings.certificate_warning_days,
        inverted: settings.inverted,
        paused: settings.paused.unwrap_or(false),
        push_token,
        next_check_at,
        expected_at,
        alert_all_channels: settings.alert_all_channels.unwrap_or(true),
        group_id: links.group_id,
        environment_id: links.environment_id,
        key: settings.identity.key_or(None),
        managed_by: settings.identity.managed_by_or(None),
    })
    .await?;

    if let Some(ids) = links.tag_ids.filter(|ids| !ids.is_empty()) {
        monitor.tags().attach(ids).await?;
    }
    if let Some(ids) = links.channel_ids.filter(|ids| !ids.is_empty()) {
        monitor.notification_channels().attach(ids).await?;
    }

    Ok(monitor)
}

async fn change(
    id: Uuid,
    settings: impl FnOnce(&Monitor) -> laravel::Result<MonitorSettings>,
) -> laravel::Result<Saved<Monitor>> {
    identity::hold::<Monitor>(id).await?;
    let monitor = Monitor::find_or_fail(id).await?;
    let settings = settings(&monitor)?;
    settings.identity.claim::<Monitor>(monitor.key.as_ref()).await?;

    let paused = settings.paused;
    let known = Known::load(&settings).await?;
    let stored = Stored::load(monitor, &settings).await?;
    let changes = monitor_changes::compare(&stored, &settings, &known)?;
    let links = Links::resolve(&settings, Some(&stored.monitor)).await?;
    let mut monitor = stored.monitor;
    Box::pin(write(&mut monitor, settings, links)).await?;

    match paused {
        Some(paused) if paused != monitor.paused => set_paused(&mut monitor, paused).await?,
        // Whoever says that it is paused decides so from now on...
        Some(true) => update!(monitor { pruned_at: None }).await?,
        _ => {}
    }

    Ok(Saved::changed(monitor, changes::logged(&changes)))
}

/// Saves the settings of a monitor that nobody else can change, and leaves columns that already are as asked alone.
/// Whether it is paused is left to the caller.
pub async fn write(monitor: &mut Monitor, settings: MonitorSettings, links: Links) -> laravel::Result<()> {
    let push_token = match (&settings.probe, monitor.push_token.clone()) {
        (Probe::Push(_), None) => Some(laravel::str::random(32)),
        (_, existing) => existing,
    };
    let (expected_at, next_check_at, run_started_at) = settings.next_expectation(monitor);
    // A warning was about the old threshold; under a new one the next check decides afresh, without a renewal notice...
    let certificate_warned_at = monitor
        .certificate_warned_at
        .filter(|_| settings.certificate_warning_days == monitor.certificate_warning_days);

    update!(monitor {
        certificate_warned_at,
        name: settings.name,
        probe: settings.probe,
        interval_seconds: settings.interval_seconds,
        timeout_seconds: settings.timeout_seconds,
        retries: settings.retries,
        retry_interval_seconds: settings.retry_interval_seconds,
        reminder_minutes: settings.reminder_minutes,
        degraded_after_ms: settings.degraded_after_ms,
        certificate_warning_days: settings.certificate_warning_days,
        inverted: settings.inverted,
        push_token,
        next_check_at,
        expected_at,
        run_started_at,
        alert_all_channels: settings.alert_all_channels.unwrap_or(monitor.alert_all_channels),
        group_id: links.group_id,
        environment_id: links.environment_id,
        key: settings.identity.key_or(monitor.key.as_ref()),
        managed_by: settings.identity.managed_by_or(monitor.managed_by.as_ref()),
    })
    .await?;

    if let Some(ids) = links.tag_ids {
        monitor.tags().sync(&ids).await?;
    }
    if let Some(ids) = links.channel_ids {
        monitor.notification_channels().sync(&ids).await?;
    }

    Ok(())
}

async fn set_paused(monitor: &mut Monitor, paused: bool) -> laravel::Result<()> {
    let event = if paused {
        update!(monitor {
            paused: true,
            pruned_at: None
        })
        .await?;

        Event::MonitorPaused
    } else {
        resume(&[monitor.id]).await?;
        monitor.refresh().await?;

        Event::MonitorResumed
    };

    logs::record(event).on(&*monitor).await
}

pub async fn delete(monitor: Monitor) -> laravel::Result<()> {
    let id = monitor.id;
    monitor.delete().await?;

    flows::stop_runs_about(id).await
}

/// Stops the checks of these monitors. For one that a configuration had switched off this is a decision of its own, so it
/// stays off when that configuration names it again.
pub async fn pause(ids: &[Uuid]) -> laravel::Result<()> {
    db::transaction(async |_| {
        identity::hold_all::<Monitor>(ids).await?;
        update!(Monitor::query()
            .filter(Monitor::id.is_in(ids))
            .filter(Monitor::paused.eq(false) | Monitor::pruned_at.is_not_null())
        {
            paused: true,
            pruned_at: None,
        })
        .await?;

        Ok(())
    })
    .await
}

/// Stops the checks of monitors that a configuration no longer names, and remembers that this is why.
pub async fn prune(ids: &[Uuid]) -> laravel::Result<()> {
    update!(Monitor::query().filter(Monitor::id.is_in(ids) & Monitor::paused.eq(false)) {
        paused: true,
        pruned_at: laravel::now(),
    })
    .await?;

    Ok(())
}

/// Resumes the paused monitors among these and says how many that were. They are checked right away, except that a
/// push monitor gets its full time to report in: nobody listened while it was paused.
pub async fn resume(ids: &[Uuid]) -> laravel::Result<u64> {
    db::transaction(async |_| {
        identity::hold_all::<Monitor>(ids).await?;
        let (push, checked): (Vec<Monitor>, Vec<Monitor>) = Monitor::query()
            .filter(Monitor::id.is_in(ids) & Monitor::paused.eq(true))
            .get()
            .await?
            .into_iter()
            .partition(|monitor| monitor.probe.kind() == ProbeKind::Push);
        let of = |monitors: &[Monitor]| monitors.iter().map(|monitor| monitor.id).collect::<Vec<Uuid>>();
        let (push_ids, checked_ids) = (of(&push), of(&checked));

        heartbeats::wait_afresh(push).await?;
        let resumed = update!(Monitor::query().filter(Monitor::id.is_in(&push_ids)) {
            paused: false,
            deleting: false,
            pruned_at: None,
        })
        .await?;
        let checked = update!(Monitor::query().filter(Monitor::id.is_in(&checked_ids)) {
            paused: false,
            deleting: false,
            pruned_at: None,
            next_check_at: laravel::now(),
        })
        .await?;

        Box::pin(offboarding::forget_monitors(&[push_ids, checked_ids].concat())).await?;

        Ok(resumed + checked)
    })
    .await
}

pub async fn dispatch_due() -> laravel::Result<()> {
    engine::beat_scheduler().await?;

    if !installation::is_active().await? {
        return Ok(());
    }

    let maintenance = maintenance::current().await?;
    maintenance::hold_due(&maintenance).await?;

    check_due(&maintenance).await?;

    // Pauses, maintenance and edits move a service without a check, so those are caught up with here...
    Box::pin(service_incidents::sync()).await
}

/// Queues a check of every monitor whose time has come. One whose last check has not run yet is passed over and stays
/// due, so a worker that cannot keep up finds each monitor on the queue once, however far behind it gets.
async fn check_due(maintenance: &Maintenance) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let Some(covered) = maintenance.monitor_ids() else {
        return Ok(());
    };
    let due = Monitor::query()
        .filter(Monitor::paused.eq(false) & Monitor::next_check_at.le(now))
        .filter(Monitor::id.is_not_in(covered))
        .get()
        .await?;
    let mut queued = Vec::new();

    for monitor in due {
        let is_queued = CheckMonitor { monitor_id: monitor.id }.dispatch().await?.is_some();

        // The deadline of a push monitor stays until its check has looked at it, so a heartbeat that comes in first
        // still counts.
        if is_queued && monitor.probe.kind() != ProbeKind::Push {
            queued.push(monitor);
        }
    }

    schedule_next(&queued, now).await
}

/// How often the scheduler looks for monitors that are due.
const TICK_SECONDS: usize = 5;

/// So many monitors at once are no burden, whatever their share.
const FEW: usize = 5;

/// Moves monitors that were just queued to their next check. This comes after the queueing: a scheduler that is killed
/// in between checks a monitor twice, and the other way around it would skip one, which for some takes a day.
async fn schedule_next(queued: &[Monitor], now: Timestamp) -> laravel::Result<()> {
    let crowded = crowded_intervals(queued).await?;
    let (crowded, steady): (Vec<&Monitor>, Vec<&Monitor>) = queued
        .iter()
        .partition(|monitor| crowded.contains(&monitor.interval_seconds));
    let ids = |monitors: Vec<&Monitor>| monitors.iter().map(|monitor| monitor.id).collect::<Vec<Uuid>>();
    let (crowded, steady) = (ids(crowded), ids(steady));

    db::transaction(async |_| {
        // In the order a change to many monitors takes them, or the two could wait for each other...
        identity::hold_all::<Monitor>(&[&*crowded, &*steady].concat()).await?;

        // Both leave a monitor alone whose next check was set in the meantime, by an edit or by the check itself.
        // Counting from the previous deadline keeps a monitor on its rhythm; counting from "now" would let every late
        // tick push it back for good...
        if !steady.is_empty() {
            db::query!(
                "UPDATE monitors SET next_check_at = CASE
                    WHEN next_check_at + make_interval(secs => interval_seconds) > {now}
                    THEN next_check_at + make_interval(secs => interval_seconds)
                    ELSE {now} + make_interval(secs => interval_seconds)
                 END
                 WHERE id IN ({...steady}) AND next_check_at <= {now}"
            )
            .update()
            .await?;
        }

        // Sooner than their interval and never later, and not so soon that two failures in a row say little.
        if !crowded.is_empty() {
            db::query!(
                "UPDATE monitors
                 SET next_check_at = {now} + make_interval(secs => interval_seconds * (0.5 + random() / 2))
                 WHERE id IN ({...crowded}) AND next_check_at <= {now}"
            )
            .update()
            .await?;
        }

        Ok(())
    })
    .await
}

/// The intervals with far more monitors due at once than their share. An import, a resume or the end of maintenance
/// lines monitors up, and without this they would all be checked in the same second from then on.
async fn crowded_intervals(queued: &[Monitor]) -> laravel::Result<Vec<i32>> {
    let mut due: HashMap<i32, usize> = HashMap::new();
    for monitor in queued {
        *due.entry(monitor.interval_seconds).or_default() += 1;
    }
    due.retain(|_, count| *count > FEW);

    let mut crowded = Vec::new();
    for (interval, count) in due {
        let running = Monitor::query()
            .filter(Monitor::paused.eq(false) & Monitor::interval_seconds.eq(interval))
            .count()
            .await?;
        let share = usize::try_from(running)? * TICK_SECONDS / usize::try_from(interval)?.max(TICK_SECONDS);

        if count > FEW + share + share / 2 {
            crowded.push(interval);
        }
    }

    Ok(crowded)
}

pub async fn record(mut monitor: Monitor, outcome: Outcome) -> laravel::Result<Monitor> {
    let now = laravel::now();
    let previous = monitor.status;
    let is_degraded = outcome.up
        && outcome
            .response_time_ms
            .zip(monitor.degraded_after_ms)
            .is_some_and(|(taken, threshold)| taken > threshold);
    let connection = outcome.connection.clone();

    db::transaction(async |_| {
        create!(CheckResult {
            monitor: &monitor,
            up: outcome.up,
            response_time_ms: outcome.response_time_ms,
            message: outcome.message.clone(),
            response: outcome.response.clone(),
            status_code: outcome.status_code,
            dns_ms: connection.dns_ms,
            connect_ms: connection.connect_ms,
            tls_ms: connection.tls_ms,
            run_ms: outcome.run_ms,
            degraded: is_degraded,
            checked_at: now.clone(),
        })
        .await?;

        rollups::add(monitor.id, now.date(), &outcome).await
    })
    .await?;

    let failures = if outcome.up {
        0
    } else {
        monitor.consecutive_failures + 1
    };
    let status = if outcome.up {
        MonitorStatus::Up
    } else if failures > monitor.retries {
        MonitorStatus::Down
    } else {
        monitor.status
    };

    let has_changed = status != monitor.status;
    // A failure that may still be a blip is looked at again sooner than the next regular check...
    let is_retrying = !outcome.up && status != MonitorStatus::Down && monitor.probe.kind() != ProbeKind::Push;
    let retry_at = monitor
        .retry_interval_seconds
        .filter(|_| is_retrying)
        .map(|seconds| now.plus(seconds.seconds()));

    // The change and the events that tell of it are written together, so flows never miss one or act on one that was rolled back...
    // Two monitors of one service that change at once must each see the other, so the first to get here goes first...
    let moves_service = (has_changed || is_degraded != monitor.degraded) && services::has_monitor(monitor.id).await?;

    db::transaction(async |_| {
        if moves_service {
            service_incidents::lock().await?;
        }

        let mut update = monitor
            .update()
            .consecutive_failures(failures)
            .last_checked_at(now.clone())
            .status(status)
            .degraded(is_degraded);

        // A check that could not read the certificate, such as one that never connected, keeps the last known date...
        if let Some(expires_at) = connection.certificate_expires_at {
            update = update.certificate_expires_at(expires_at);
        }

        if has_changed {
            update = update.status_changed_at(now.clone());
        }

        if let Some(retry_at) = retry_at {
            update = update.next_check_at(retry_at);
        }

        update.await?;

        // Only a date read during this check counts; an older one may be of a certificate since replaced...
        if let Some(expires_at) = connection.certificate_expires_at {
            watch_certificate(&mut monitor, expires_at).await?;
        }

        if let Some(incident) = track_incident(&monitor, previous, outcome.message).await? {
            let event = match monitor.status {
                MonitorStatus::Down => Event::MonitorDown,
                _ => Event::MonitorRecovered,
            };
            logs::record(event)
                .by_system()
                .on(&monitor)
                .with("incident_id", incident.id)
                .with("cause", &incident.cause)
                .await?;

            MonitorStatusChanged {
                monitor_id: monitor.id,
                status: monitor.status,
                incident_id: incident.id,
            }
            .dispatch()
            .await?;
        }

        if moves_service {
            Box::pin(service_incidents::reconcile()).await?;
        }

        Ok(())
    })
    .await?;

    Ok(monitor)
}

/// Warns once when the certificate gets too close to running out, and says so once when it has been replaced.
async fn watch_certificate(monitor: &mut Monitor, expires_at: Timestamp) -> laravel::Result<()> {
    let Some(days) = monitor.certificate_warning_days else {
        return Ok(());
    };

    let now = laravel::now().timestamp();
    let is_expiring = expires_at <= now.plus(i64::from(days).days());

    match (is_expiring, monitor.certificate_warned_at) {
        (true, None) => {
            update!(monitor {
                certificate_warned_at: now
            })
            .await?;

            events::record(EventType::CertificateExpiring, monitor, None).await?;
            logs::record(Event::CertificateExpiring)
                .by_system()
                .on(&*monitor)
                .with("expires_at", expires_at)
                .await?;

            CertificateExpiring { monitor_id: monitor.id }.dispatch().await?;
        }
        (false, Some(_)) => {
            update!(monitor {
                certificate_warned_at: None
            })
            .await?;

            events::record(EventType::CertificateRenewed, monitor, None).await?;
            logs::record(Event::CertificateRenewed)
                .by_system()
                .on(&*monitor)
                .with("expires_at", expires_at)
                .await?;

            CertificateRenewed { monitor_id: monitor.id }.dispatch().await?;
        }
        _ => {}
    }

    Ok(())
}

/// Opens an incident when the monitor goes down and closes it on recovery. A first successful check has nothing to close.
async fn track_incident(
    monitor: &Monitor,
    previous: MonitorStatus,
    cause: Option<String>,
) -> laravel::Result<Option<Incident>> {
    let now = laravel::now();

    match (previous, monitor.status) {
        (MonitorStatus::Down, MonitorStatus::Down) => Ok(None),
        (_, MonitorStatus::Down) => {
            let incident = create!(Incident {
                monitor,
                cause,
                started_at: now
            })
            .await?;

            events::record(EventType::MonitorDown, monitor, Some(&incident)).await?;

            Ok(Some(incident))
        }
        (MonitorStatus::Down, MonitorStatus::Up) => {
            let open = monitor
                .incidents()
                .filter(Incident::resolved_at.is_null())
                .order_by(Incident::started_at.desc())
                .first()
                .await?;

            let Some(mut incident) = open else {
                return Ok(None);
            };

            update!(incident { resolved_at: now }).await?;

            events::record(EventType::MonitorUp, monitor, Some(&incident)).await?;

            Ok(Some(incident))
        }
        _ => Ok(None),
    }
}
