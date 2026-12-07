use laravel::model::create;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::actions::alerts::{Alert, Outage};
use crate::automations::events::EventType;
use crate::automations::graph::{MessageOverride, Targets};
use crate::automations::messages;
use crate::automations::scope;
use crate::config::automations::Automations;
use crate::jobs::SendAlert;
use crate::models::{
    AlertDelivery, DeliveryKind, DeliveryStatus, FlowRun, FlowRunStep, Monitor, NotificationChannel, RecordedEvent,
    RunMode,
};

/// Why a node sends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    /// A notify node: says what the event says.
    Announce,
    /// A remind node: the monitor is still down.
    Remind,
    /// A notify-alerted node: brings the channels that heard of the incident up to date.
    Follow,
}

/// What a message is about, as the step that sends it found things.
pub struct Subject<'a> {
    pub event: &'a RecordedEvent,
    pub event_type: EventType,
    pub monitor: &'a Monitor,
    pub outage: Option<&'a Outage>,
    pub certificate_expires_at: Option<Timestamp>,
    /// Whether the run got here past a wait that timed out.
    pub escalated: bool,
}

impl Subject<'_> {
    /// The standard alert for the event, or `None` when there is nothing to say, such as about a
    /// certificate whose date is not known.
    pub fn alert(&self, purpose: Purpose, message: Option<&MessageOverride>) -> laravel::Result<Option<Alert>> {
        let monitor = self.monitor;
        let is_resolved = self.outage.is_some_and(|outage| outage.resolved_at.is_some());

        let alert = match (self.event_type, purpose, self.outage) {
            (EventType::MonitorDown, Purpose::Follow, Some(outage)) if is_resolved => Alert::recovery(monitor, outage)?,
            (EventType::MonitorDown, Purpose::Remind | Purpose::Follow, Some(outage)) => {
                Alert::reminder(monitor, outage)?
            }
            (EventType::MonitorDown, Purpose::Announce, Some(outage)) => Alert::down(monitor, outage)?,
            (EventType::MonitorUp, _, Some(outage)) => Alert::recovery(monitor, outage)?,
            (EventType::MonitorDown | EventType::MonitorUp, _, None) => return Ok(None),
            (EventType::CertificateExpiring, ..) => match self.certificate_expires_at {
                Some(expires_at) => Alert::certificate_expiring(monitor, expires_at)?,
                None => return Ok(None),
            },
            (EventType::CertificateRenewed, ..) => match self.certificate_expires_at {
                Some(expires_at) => Alert::certificate_renewed(monitor, expires_at)?,
                None => return Ok(None),
            },
        };

        let values = messages::values(self.event, laravel::now().timestamp());
        let (title, body) = messages::overridden(message, &values);

        Ok(Some(Alert {
            title: title.unwrap_or(alert.title),
            body: body.unwrap_or(alert.body),
            ..alert
        }))
    }

    pub fn delivery_kind(&self, purpose: Purpose) -> DeliveryKind {
        let is_resolved = self.outage.is_some_and(|outage| outage.resolved_at.is_some());

        match (purpose, self.event_type) {
            (Purpose::Remind, _) => DeliveryKind::Reminder,
            (Purpose::Follow, _) if is_resolved => DeliveryKind::Recovery,
            (Purpose::Follow, _) => DeliveryKind::Reminder,
            (Purpose::Announce, EventType::MonitorUp | EventType::CertificateRenewed) => DeliveryKind::Recovery,
            (Purpose::Announce, _) if self.escalated => DeliveryKind::Escalation,
            (Purpose::Announce, _) => DeliveryKind::Alert,
        }
    }
}

/// The enabled channels a node's targets come down to for this monitor. "The monitor's channels" is
/// what monitors always alerted: every channel, or the ones picked on the monitor.
pub async fn channels(targets: &Targets, monitor: &Monitor) -> laravel::Result<Vec<NotificationChannel>> {
    let enabled = NotificationChannel::enabled.eq(true);

    match targets {
        Targets::MonitorChannels if monitor.alert_all_channels => {
            NotificationChannel::query().filter(enabled).get().await
        }
        Targets::MonitorChannels => monitor.notification_channels().query().filter(enabled).get().await,
        Targets::Channels { channel_ids } => {
            NotificationChannel::query()
                .filter(enabled & NotificationChannel::id.is_in(channel_ids.clone()))
                .get()
                .await
        }
    }
}

/// The enabled channels that were sent anything about an incident.
pub async fn alerted_channels(incident_id: Uuid) -> laravel::Result<Vec<NotificationChannel>> {
    let alerted = scope::deliveries()
        .filter(AlertDelivery::incident_id.eq(incident_id) & AlertDelivery::status.eq(DeliveryStatus::Sent))
        .pluck(AlertDelivery::notification_channel_id)
        .await?;

    NotificationChannel::query()
        .filter(NotificationChannel::enabled.eq(true) & NotificationChannel::id.is_in(alerted))
        .get()
        .await
}

/// The names a test run's earlier steps would have sent to, which stand in for the channels a real
/// incident reached.
pub async fn would_be_alerted(run: &FlowRun) -> laravel::Result<Vec<String>> {
    let outputs = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id))
        .order_by(FlowRunStep::started_at.asc())
        .pluck(FlowRunStep::output)
        .await?;

    let mut names: Vec<String> = Vec::new();
    for name in outputs
        .iter()
        .flatten()
        .filter_map(|output| output["would_send_to"].as_array())
        .flatten()
        .filter_map(Value::as_str)
    {
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }

    Ok(names)
}

/// Hands an alert to each channel and says what happened as the step's output. A live run writes a
/// delivery per channel and queues the sending; a test run only says where it would have gone.
pub async fn send(
    run: &FlowRun,
    node_id: &str,
    kind: DeliveryKind,
    alert: &Alert,
    channels: Vec<NotificationChannel>,
) -> laravel::Result<Value> {
    if run.mode == RunMode::Test {
        let names: Vec<&str> = channels.iter().map(|channel| channel.name.as_str()).collect();

        return Ok(json!({ "would_send_to": names }));
    }

    let mut sent = Vec::new();
    let mut suppressed = Vec::new();

    for channel in channels {
        let status = if is_flooded(&channel).await? {
            DeliveryStatus::Suppressed
        } else {
            DeliveryStatus::Sent
        };

        create!(AlertDelivery {
            team_id: run.team_id,
            flow_run_id: Some(run.id),
            node_id: Some(node_id.to_owned()),
            notification_channel_id: channel.id,
            incident_id: run.incident_id,
            kind,
            status,
            sent_at: laravel::now(),
        })
        .await?;

        if status == DeliveryStatus::Suppressed {
            suppressed.push(channel.name);
            continue;
        }

        SendAlert {
            channel_id: channel.id,
            alert: alert.clone(),
        }
        .dispatch()
        .await?;

        sent.push(channel.name);
    }

    Ok(if suppressed.is_empty() {
        json!({ "sent_to": sent })
    } else {
        json!({ "sent_to": sent, "suppressed": suppressed })
    })
}

async fn is_flooded(channel: &NotificationChannel) -> laravel::Result<bool> {
    let config = laravel::config();
    let limits = config.section::<Automations>();
    if limits.alerts_per_channel <= 0 {
        return Ok(false);
    }

    let since = laravel::now().timestamp().minus(limits.alert_window_seconds.seconds());

    let recent = scope::deliveries()
        .filter(
            AlertDelivery::notification_channel_id.eq(channel.id)
                & AlertDelivery::status.eq(DeliveryStatus::Sent)
                & AlertDelivery::sent_at.gt(since),
        )
        .count()
        .await?;

    Ok(recent >= limits.alerts_per_channel as u64)
}
