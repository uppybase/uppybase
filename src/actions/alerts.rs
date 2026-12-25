use laravel::http::client;
use laravel::mail as mailer;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actions::logs::{self, Event};
use crate::automations::limits;
use crate::http::handlers::{alerting_settings, monitors, services};
use crate::mail::{self, AlertMail};
use crate::models::{ChannelConfig, Incident, Monitor, MonitorStatus, NotificationChannel, Probe, Service};

/// What a channel is told, already worded so every channel says the same thing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alert {
    /// `monitor.down`, `monitor.still_down`, `monitor.up`, `certificate.expiring`, `certificate.renewed`,
    /// `monitor.reminders_stopped`, `alerts.held` or `test`. For a service: `service.down`, `service.still_down`,
    /// `service.up`, `service.degraded`, `service.still_degraded`, `service.at_risk`, `service.still_at_risk` or
    /// `service.reminders_stopped`.
    pub event: String,
    pub title: String,
    pub body: String,
    pub url: Option<String>,
    pub monitor: Option<String>,
    pub occurred_at: Timestamp,
    /// What the monitor checks, such as `HTTP https://example.com/health`. Only the email shows it.
    #[serde(default)]
    pub checks: Option<String>,
    /// How long the monitor was down, on a recovery. Only the email shows it.
    #[serde(default)]
    pub downtime: Option<String>,
    /// Ties a down alert, its reminders and its recovery together for channels that track incidents themselves.
    #[serde(default)]
    pub incident_id: Option<Uuid>,
    /// The monitor whose certificate this is about, which ties a warning and the renewal together the same way.
    #[serde(default)]
    pub certificate_of: Option<Uuid>,
    /// The service this is about, when it is not about a monitor.
    #[serde(default)]
    pub service: Option<String>,
    /// Ties a warning about a service and its end together, as those have no incident.
    #[serde(default)]
    pub service_id: Option<Uuid>,
}

/// A stretch of downtime as an alert describes it: read from the incident, or from what an event kept of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Outage {
    pub incident_id: Option<Uuid>,
    pub cause: Option<String>,
    pub started_at: Timestamp,
    pub resolved_at: Option<Timestamp>,
}

impl From<&Incident> for Outage {
    fn from(incident: &Incident) -> Self {
        Self {
            incident_id: Some(incident.id),
            cause: incident.cause.clone(),
            started_at: incident.started_at,
            resolved_at: incident.resolved_at,
        }
    }
}

/// What there is to say about a service.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServiceNews {
    Down,
    StillDown,
    UpAgain,
    Degraded,
    StillDegraded,
    AtRisk,
    StillAtRisk,
    /// No longer degraded or at risk. It was never down.
    BackToNormal,
    RemindersStopped {
        limit: i32,
    },
}

impl Alert {
    pub fn for_incident(monitor: &Monitor, incident: &Incident) -> laravel::Result<Self> {
        let outage = Outage::from(incident);

        if monitor.status != MonitorStatus::Down && outage.resolved_at.is_some() {
            Self::recovery(monitor, &outage)
        } else {
            Self::down(monitor, &outage)
        }
    }

    pub fn down(monitor: &Monitor, outage: &Outage) -> laravel::Result<Self> {
        Ok(Self {
            event: "monitor.down".into(),
            title: format!("{} is down", monitor.name),
            body: outage.cause.as_deref().unwrap_or("No details").to_string(),
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: outage.started_at,
            checks: Some(checks(&monitor.probe)),
            downtime: None,
            incident_id: outage.incident_id,
            certificate_of: None,
            service: None,
            service_id: None,
        })
    }

    pub fn recovery(monitor: &Monitor, outage: &Outage) -> laravel::Result<Self> {
        let resolved_at = outage.resolved_at.unwrap_or_else(|| laravel::now().timestamp());
        let downtime = downtime(outage.started_at, resolved_at);

        Ok(Self {
            event: "monitor.up".into(),
            title: format!("{} is up again", monitor.name),
            body: format!("Recovered after {downtime}."),
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: resolved_at,
            checks: Some(checks(&monitor.probe)),
            downtime: Some(downtime),
            incident_id: outage.incident_id,
            certificate_of: None,
            service: None,
            service_id: None,
        })
    }

    /// Warns that a certificate runs out soon. The monitor itself is still up, so no incident is involved.
    pub fn certificate_expiring(monitor: &Monitor, expires_at: Timestamp) -> laravel::Result<Self> {
        let now = laravel::now().timestamp();
        let days = (expires_at.as_second() - now.as_second()).div_euclid(86_400);
        let date = expires_at.strftime("%-d %b %Y");

        let (title, body) = match days {
            ..0 => (
                format!("The certificate of {} has expired", monitor.name),
                format!("It expired on {date}. Visitors now get a security warning."),
            ),
            0 => (
                format!("The certificate of {} expires today", monitor.name),
                format!("It expires on {date}. Renew it before visitors get a security warning."),
            ),
            _ => (
                format!("The certificate of {} expires in {days} days", monitor.name),
                format!("It expires on {date}. Renew it before visitors get a security warning."),
            ),
        };

        Ok(Self {
            event: "certificate.expiring".into(),
            title,
            body,
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: now,
            checks: Some(checks(&monitor.probe)),
            downtime: None,
            incident_id: None,
            certificate_of: Some(monitor.id),
            service: None,
            service_id: None,
        })
    }

    pub fn certificate_renewed(monitor: &Monitor, expires_at: Timestamp) -> laravel::Result<Self> {
        Ok(Self {
            event: "certificate.renewed".into(),
            title: format!("The certificate of {} was renewed", monitor.name),
            body: format!("The new one is valid until {}.", expires_at.strftime("%-d %b %Y")),
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: laravel::now().timestamp(),
            checks: Some(checks(&monitor.probe)),
            downtime: None,
            incident_id: None,
            certificate_of: Some(monitor.id),
            service: None,
            service_id: None,
        })
    }

    /// Repeats a down alert for a monitor that has not recovered since.
    pub fn reminder(monitor: &Monitor, outage: &Outage) -> laravel::Result<Self> {
        let now = laravel::now().timestamp();
        let cause = outage.cause.as_deref().unwrap_or("No details");

        Ok(Self {
            event: "monitor.still_down".into(),
            title: format!("{} is still down", monitor.name),
            body: format!("Down for {}. {cause}", downtime(outage.started_at, now)),
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: now,
            checks: Some(checks(&monitor.probe)),
            downtime: None,
            incident_id: outage.incident_id,
            certificate_of: None,
            service: None,
            service_id: None,
        })
    }

    /// Says that an outage is no longer reminded about because its run may send no more alerts.
    pub fn reminders_stopped(monitor: &Monitor, outage: &Outage, limit: i32) -> laravel::Result<Self> {
        let alerts = if limit == 1 { "alert" } else { "alerts" };

        Ok(Self {
            event: "monitor.reminders_stopped".into(),
            title: format!("No more reminders for {}", monitor.name),
            body: format!(
                "This automation reached its limit of {limit} {alerts} per run. You'll still hear when it recovers."
            ),
            url: Some(route!(monitors::show, monitor)?),
            monitor: Some(monitor.name.clone()),
            occurred_at: laravel::now().timestamp(),
            checks: Some(checks(&monitor.probe)),
            downtime: None,
            incident_id: outage.incident_id,
            certificate_of: None,
            service: None,
            service_id: None,
        })
    }

    /// Says how a service is doing. `affected` names the services that suffer from it, or is empty.
    pub fn service(service: &Service, state: ServiceNews, outage: &Outage, affected: &str) -> laravel::Result<Self> {
        let now = laravel::now().timestamp();
        let name = &service.name;
        let cause = outage.cause.as_deref().filter(|cause| !cause.is_empty());
        let cause = cause.map_or_else(|| "No details.".to_owned(), |cause| format!("{cause}."));
        let lasted = downtime(outage.started_at, outage.resolved_at.unwrap_or(now));
        let also = match affected {
            "" => String::new(),
            affected => format!(" Also affected: {affected}."),
        };

        let (event, title, body) = match state {
            ServiceNews::Down => ("service.down", format!("{name} is down"), format!("{cause}{also}")),
            ServiceNews::StillDown => (
                "service.still_down",
                format!("{name} is still down"),
                format!("Down for {lasted}. {cause}{also}"),
            ),
            ServiceNews::UpAgain => (
                "service.up",
                format!("{name} is up again"),
                format!("Recovered after {lasted}."),
            ),
            ServiceNews::Degraded => (
                "service.degraded",
                format!("{name} is degraded"),
                format!("{cause} The service still works, but not fully.{also}"),
            ),
            ServiceNews::StillDegraded => (
                "service.still_degraded",
                format!("{name} is still degraded"),
                format!("Degraded for {lasted}. {cause}{also}"),
            ),
            ServiceNews::AtRisk => (
                "service.at_risk",
                format!("{name} is at risk"),
                format!("{cause} Everything still works, but the next failure can take the service down."),
            ),
            ServiceNews::StillAtRisk => (
                "service.still_at_risk",
                format!("{name} is still at risk"),
                format!("At risk for {lasted}. {cause}"),
            ),
            ServiceNews::BackToNormal => (
                "service.up",
                format!("{name} is back to normal"),
                format!("It took {lasted}."),
            ),
            ServiceNews::RemindersStopped { limit } => (
                "service.reminders_stopped",
                format!("No more reminders for {name}"),
                format!(
                    "This automation reached its limit of {limit} {} per run. You'll still hear when it recovers.",
                    if limit == 1 { "alert" } else { "alerts" }
                ),
            ),
        };

        Ok(Self {
            event: event.into(),
            title,
            body,
            url: Some(route!(services::show, service)?),
            monitor: None,
            occurred_at: match state {
                ServiceNews::Down | ServiceNews::Degraded | ServiceNews::AtRisk => outage.started_at,
                ServiceNews::UpAgain | ServiceNews::BackToNormal => outage.resolved_at.unwrap_or(now),
                _ => now,
            },
            checks: None,
            downtime: matches!(state, ServiceNews::UpAgain).then_some(lasted),
            incident_id: outage.incident_id,
            certificate_of: None,
            service: Some(service.name.clone()),
            service_id: Some(service.id),
        })
    }

    pub fn test() -> Self {
        Self {
            event: "test".into(),
            title: "Test notification".into(),
            body: "If you can read this, uppybase can reach this channel.".into(),
            url: None,
            monitor: None,
            occurred_at: laravel::now().timestamp(),
            checks: None,
            downtime: None,
            incident_id: None,
            certificate_of: None,
            service: None,
            service_id: None,
        }
    }

    /// Tells a channel how many alerts a limit kept from it, and about which monitors.
    pub fn held_back(count: usize, monitors: &[String]) -> laravel::Result<Self> {
        let title = match count {
            1 => "1 alert was held back".to_owned(),
            count => format!("{count} alerts were held back"),
        };
        let about = match monitors {
            [] => String::new(),
            monitors => format!(" They were about: {}.", limits::listed(monitors)),
        };

        Ok(Self {
            event: "alerts.held".into(),
            title,
            body: format!(
                "uppybase did not send them because an alert limit was reached.{about} \
                 The limits can be changed under Settings, Alerting."
            ),
            url: Some(route!(alerting_settings::edit)?),
            monitor: None,
            occurred_at: laravel::now().timestamp(),
            checks: None,
            downtime: None,
            incident_id: None,
            certificate_of: None,
            service: None,
            service_id: None,
        })
    }

    fn is_down(&self) -> bool {
        [
            "monitor.down",
            "monitor.still_down",
            "service.down",
            "service.still_down",
        ]
        .contains(&self.event.as_str())
    }

    /// Something to act on while the monitor or service still works.
    pub fn is_warning(&self) -> bool {
        [
            "certificate.expiring",
            "alerts.held",
            "monitor.reminders_stopped",
            "service.degraded",
            "service.still_degraded",
            "service.at_risk",
            "service.still_at_risk",
            "service.reminders_stopped",
        ]
        .contains(&self.event.as_str())
    }

    fn is_recovery(&self) -> bool {
        ["monitor.up", "certificate.renewed", "service.up"].contains(&self.event.as_str())
    }

    fn link_text(&self) -> &'static str {
        match self.service {
            Some(_) => "Open service",
            None => "Open monitor",
        }
    }

    pub fn text(&self) -> String {
        let icon = match (self.is_down(), self.is_warning()) {
            (true, _) => "🔴",
            (_, true) => "🟠",
            _ => "🟢",
        };
        let link = self.url.as_deref().map(|url| format!("\n{url}")).unwrap_or_default();

        format!("{icon} {}\n{}{link}", self.title, self.body)
    }
}

pub async fn deliver(channel: &NotificationChannel, alert: &Alert) -> laravel::Result<()> {
    match &*channel.config {
        ChannelConfig::Email { to } => {
            mailer::to(to)
                .send(AlertMail {
                    sender: mail::sender().await?,
                    alert: alert.clone(),
                })
                .await?;
        }
        ChannelConfig::Slack { webhook_url } => {
            post(webhook_url, json!({ "text": alert.text() })).await?;
        }
        ChannelConfig::Discord { webhook_url } => {
            let color = match (alert.is_down(), alert.is_warning()) {
                (true, _) => 0xF8_71_71,
                (_, true) => 0xFB_BF_24,
                _ => 0x34_D3_99,
            };

            post(
                webhook_url,
                json!({
                    "embeds": [{
                        "title": alert.title,
                        "description": alert.body,
                        "url": alert.url,
                        "color": color,
                        "timestamp": alert.occurred_at,
                    }],
                }),
            )
            .await?;
        }
        ChannelConfig::Telegram { bot_token, chat_id } => {
            post(
                &format!("https://api.telegram.org/bot{bot_token}/sendMessage"),
                json!({ "chat_id": chat_id, "text": alert.text() }),
            )
            .await?;
        }
        ChannelConfig::Teams { webhook_url } => post(webhook_url, teams_card(alert)).await?,
        ChannelConfig::Ntfy {
            url,
            topic,
            access_token,
        } => {
            let request = client::post(url).json(json!({
                "topic": topic,
                "title": alert.title,
                "message": alert.body,
                "click": alert.url,
                "priority": match (alert.is_down(), alert.is_warning()) {
                    (true, _) => 5,
                    (_, true) => 4,
                    _ => 3,
                },
                "tags": [match (alert.is_down(), alert.is_warning()) {
                    (true, _) => "red_circle",
                    (_, true) => "warning",
                    _ => "green_circle",
                }],
            }));
            let request = match access_token {
                Some(token) => request.token(token),
                None => request,
            };

            request.timeout(10.seconds()).ensure_successful().await?;
        }
        ChannelConfig::Pagerduty { routing_key } => {
            post(
                "https://events.pagerduty.com/v2/enqueue",
                pagerduty_event(routing_key, alert),
            )
            .await?;
        }
        ChannelConfig::Webhook { url } => {
            post(
                url,
                json!({
                    "event": alert.event,
                    "title": alert.title,
                    "body": alert.body,
                    "url": alert.url,
                    "monitor": alert.monitor,
                    "service": alert.service,
                    "occurred_at": alert.occurred_at,
                }),
            )
            .await?;
        }
    }

    Ok(())
}

/// Notes in the log that an alert reached the channel, or with `error` that it never did, and gives
/// that error back as it may be kept: without the channel's secrets.
pub async fn record(
    channel: &NotificationChannel,
    alert: &Alert,
    error: Option<&laravel::Error>,
) -> laravel::Result<Option<String>> {
    let error = error.map(|error| without_secrets(&channel.config, &error.to_string()));
    let event = match error {
        Some(_) => Event::AlertFailed,
        None => Event::AlertSent,
    };
    logs::record(event)
        .by_system()
        .on(channel)
        .with("alert", &alert.event)
        .with("monitor", alert.monitor.as_ref().or(alert.service.as_ref()))
        .with("error", &error)
        .await?;

    Ok(error)
}

// An HTTP error names the address it could not reach, and for most channels that address is the secret.
fn without_secrets(config: &ChannelConfig, message: &str) -> String {
    let secrets: Vec<&str> = match config {
        ChannelConfig::Email { .. } => vec![],
        ChannelConfig::Slack { webhook_url }
        | ChannelConfig::Discord { webhook_url }
        | ChannelConfig::Teams { webhook_url } => vec![webhook_url],
        ChannelConfig::Telegram { bot_token, .. } => vec![bot_token],
        ChannelConfig::Ntfy { access_token, .. } => access_token.iter().map(String::as_str).collect(),
        ChannelConfig::Pagerduty { routing_key } => vec![routing_key],
        ChannelConfig::Webhook { url } => vec![url],
    };

    secrets
        .into_iter()
        .filter(|secret| !secret.is_empty())
        .fold(message.to_string(), |message, secret| {
            message.replace(secret, "[hidden]")
        })
}

async fn post(url: &str, body: serde_json::Value) -> laravel::Result<()> {
    client::post(url)
        .json(body)
        .timeout(10.seconds())
        .ensure_successful()
        .await?;

    Ok(())
}

fn teams_card(alert: &Alert) -> serde_json::Value {
    let color = match (alert.is_down(), alert.is_warning(), alert.is_recovery()) {
        (true, ..) => "attention",
        (_, true, _) => "warning",
        (.., true) => "good",
        _ => "default",
    };
    let actions: Vec<serde_json::Value> = alert
        .url
        .iter()
        .map(|url| json!({ "type": "Action.OpenUrl", "title": alert.link_text(), "url": url }))
        .collect();

    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [
                    { "type": "TextBlock", "text": alert.title, "weight": "bolder", "size": "medium", "color": color, "wrap": true },
                    { "type": "TextBlock", "text": alert.body, "wrap": true },
                ],
                "actions": actions,
            },
        }],
    })
}

// One dedup key per incident lets the recovery resolve the page the down alert opened, and reminders add to it...
fn pagerduty_event(routing_key: &str, alert: &Alert) -> serde_json::Value {
    let dedup_key = match (alert.incident_id, alert.certificate_of) {
        (Some(id), _) => format!("uppybase-{id}"),
        (None, Some(monitor_id)) => format!("uppybase-certificate-{monitor_id}"),
        (None, None) if alert.service_id.is_some() => {
            format!("uppybase-service-{}", alert.service_id.unwrap_or_default())
        }
        (None, None) if alert.event == "alerts.held" => "uppybase-alerts-held".into(),
        (None, None) => "uppybase-test".into(),
    };

    if alert.is_recovery() {
        return json!({ "routing_key": routing_key, "event_action": "resolve", "dedup_key": dedup_key });
    }

    let links: Vec<serde_json::Value> = alert
        .url
        .iter()
        .map(|url| json!({ "href": url, "text": alert.link_text() }))
        .collect();

    json!({
        "routing_key": routing_key,
        "event_action": "trigger",
        "dedup_key": dedup_key,
        "payload": {
            "summary": format!("{}: {}", alert.title, alert.body),
            "source": alert.monitor.as_deref().or(alert.service.as_deref()).unwrap_or("uppybase"),
            "severity": match (alert.is_down(), alert.is_warning()) {
                (true, _) => "critical",
                (_, true) => "warning",
                _ => "info",
            },
            "timestamp": alert.occurred_at,
        },
        "links": links,
    })
}

fn checks(probe: &Probe) -> String {
    let kind = match probe {
        Probe::Http(_) => "HTTP",
        Probe::Tcp { .. } => "TCP",
        Probe::Ping { .. } => "Ping",
        Probe::Dns { .. } => "DNS",
        Probe::Certificate { .. } => "TLS certificate",
        Probe::Domain { .. } => "Domain registration",
        Probe::Push(_) => return "Push heartbeats".into(),
    };

    match probe.target() {
        Some(target) => format!("{kind} {target}"),
        None => kind.into(),
    }
}

pub fn downtime(started_at: Timestamp, resolved_at: Timestamp) -> String {
    let seconds = (resolved_at.as_second() - started_at.as_second()).max(0);

    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}
