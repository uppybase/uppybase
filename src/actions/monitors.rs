use laravel::db;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::actions::logs::{self, Event};
use crate::actions::probes::Outcome;
use crate::actions::tags::{self, TagChoice};
use crate::actions::{
    domains, engine, environments, groups, installation, maintenance, rollups, service_incidents, services,
};
use crate::automations::events::{self, EventType};
use crate::automations::flows;
use crate::events::{CertificateExpiring, CertificateRenewed, MonitorStatusChanged};
use crate::jobs::CheckMonitor;
use crate::models::{CheckResult, HttpAuth, HttpProbe, Incident, Monitor, MonitorStatus, NotificationChannel, Probe};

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
}

impl MonitorSettings {
    /// The field that makes these settings unusable and why, for callers whose input was not validated field by field.
    pub fn problem(&self) -> Option<(&'static str, &'static str)> {
        if !(20..=86_400).contains(&self.interval_seconds) {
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

        if self.inverted && self.probe == Probe::Push {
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
            _ => None,
        }
    }

    // A push monitor gets one full interval plus its grace period before silence counts as down...
    fn first_deadline(&self) -> laravel::time::Timestamp {
        let now = laravel::now();

        match self.probe {
            Probe::Push => now
                .plus((self.interval_seconds + self.timeout_seconds).seconds())
                .timestamp(),
            _ => now.timestamp(),
        }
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
    let push_token = (settings.probe == Probe::Push).then(|| laravel::str::random(32));
    let next_check_at = settings.first_deadline();
    let group_id = groups::resolve(settings.group.flatten().as_deref()).await?;
    let environment_id = environments::resolve(settings.environment.flatten().as_deref()).await?;

    let monitor = create!(Monitor {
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
        alert_all_channels: settings.alert_all_channels.unwrap_or(true),
        group_id,
        environment_id,
    })
    .await?;

    relate(&monitor, settings.tags, settings.notification_channel_ids).await?;

    Ok(monitor)
}

pub async fn update(mut monitor: Monitor, settings: MonitorSettings) -> laravel::Result<Monitor> {
    let push_token = match (&settings.probe, monitor.push_token.take()) {
        (Probe::Push, None) => Some(laravel::str::random(32)),
        (_, existing) => existing,
    };
    let next_check_at = settings.first_deadline();
    let group_id = match settings.group {
        Some(name) => groups::resolve(name.as_deref()).await?,
        None => monitor.group_id,
    };
    let environment_id = match settings.environment {
        Some(name) => environments::resolve(name.as_deref()).await?,
        None => monitor.environment_id,
    };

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
        alert_all_channels: settings.alert_all_channels.unwrap_or(monitor.alert_all_channels),
        group_id,
        environment_id,
    })
    .await?;

    relate(&monitor, settings.tags, settings.notification_channel_ids).await?;

    Ok(monitor)
}

pub async fn delete(monitor: Monitor) -> laravel::Result<()> {
    let id = monitor.id;
    monitor.delete().await?;

    flows::stop_runs_about(id).await
}

async fn relate(
    monitor: &Monitor,
    tag_choices: Option<Vec<TagChoice>>,
    channel_ids: Option<Vec<Uuid>>,
) -> laravel::Result<()> {
    if let Some(choices) = tag_choices {
        monitor.tags().sync(&tags::resolve(choices).await?).await?;
    }

    // Ids of channels deleted while the form was open are dropped instead of failing the save...
    if let Some(ids) = channel_ids {
        let ids: Vec<Uuid> = NotificationChannel::find_many(ids)
            .await?
            .iter()
            .map(|channel| channel.id)
            .collect();

        monitor.notification_channels().sync(&ids).await?;
    }

    Ok(())
}

pub async fn dispatch_due() -> laravel::Result<()> {
    engine::beat_scheduler().await?;

    if !installation::is_active().await? {
        return Ok(());
    }

    let maintenance = maintenance::current().await?;
    maintenance::hold_due(&maintenance).await?;

    let due = Monitor::query()
        .filter(Monitor::paused.eq(false) & Monitor::next_check_at.le(laravel::now().timestamp()))
        .get()
        .await?;

    for monitor in due {
        if maintenance.covers(monitor.id) {
            continue;
        }

        if claim(&monitor).await? {
            CheckMonitor { monitor_id: monitor.id }.dispatch().await?;
        }
    }

    // Pauses, maintenance and edits move a service without a check, so those are caught up with here...
    Box::pin(service_incidents::sync()).await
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
    let is_retrying = !outcome.up && status != MonitorStatus::Down && *monitor.probe != Probe::Push;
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

pub async fn record_heartbeat(mut monitor: Monitor) -> laravel::Result<Monitor> {
    if maintenance::current().await?.covers(monitor.id) {
        return Ok(monitor);
    }

    let grace = (monitor.interval_seconds + monitor.timeout_seconds).seconds();
    update!(monitor {
        next_check_at: laravel::now().plus(grace)
    })
    .await?;

    record(monitor, Outcome::up(None, None)).await
}

/// A push monitor cannot be expected to report in during maintenance, so its silence only counts from the window's end.
/// Returns whether the deadline moved.
pub async fn defer_push_after_maintenance(monitor: &mut Monitor) -> laravel::Result<bool> {
    let grace = (monitor.interval_seconds + monitor.timeout_seconds).seconds();

    let Some(ended_at) = maintenance::ended_within(monitor.id, grace).await? else {
        return Ok(false);
    };

    update!(monitor {
        next_check_at: ended_at.checked_add(grace)?
    })
    .await?;

    Ok(true)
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

// Only the runner whose update still matches the loaded deadline may dispatch, so concurrent schedulers never double-check a monitor...
async fn claim(monitor: &Monitor) -> laravel::Result<bool> {
    let claimed = update!(Monitor::query().filter(
        Monitor::id.eq(monitor.id) & Monitor::next_check_at.eq(monitor.next_check_at)
    ) {
        next_check_at: next_deadline(monitor),
    })
    .await?;

    Ok(claimed == 1)
}

// Counting from the previous deadline keeps a monitor on its rhythm; counting from "now" would let every late tick push it back for good...
fn next_deadline(monitor: &Monitor) -> laravel::time::Timestamp {
    let now = laravel::now().timestamp();
    let interval = monitor.interval_seconds.seconds();
    let on_rhythm = monitor.next_check_at.plus(interval);

    if on_rhythm > now { on_rhythm } else { now.plus(interval) }
}
