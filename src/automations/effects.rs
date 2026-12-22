use laravel::model::create;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::actions::alerts::{Alert, Outage};
use crate::automations::events::EventType;
use crate::automations::graph::{Config, Graph, MessageOverride, Notify, Remind, Targets};
use crate::automations::limits::Limits;
use crate::automations::messages;
use crate::automations::scope;
use crate::automations::subject::Subject;
use crate::jobs::SendAlert;
use crate::models::{
    AlertDelivery, DeliveryKind, DeliveryStatus, FlowRun, FlowRunStep, HoldReason, NotificationChannel, RecordedEvent,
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
pub struct Occurrence<'a> {
    pub event: &'a RecordedEvent,
    pub event_type: EventType,
    pub subject: &'a Subject,
    pub outage: Option<&'a Outage>,
    pub certificate_expires_at: Option<Timestamp>,
    /// Whether the run got here past a wait that timed out.
    pub escalated: bool,
}

impl Occurrence<'_> {
    /// The standard alert for the event, or `None` when there is nothing to say, such as about a
    /// certificate whose date is not known.
    pub fn alert(&self, purpose: Purpose, message: Option<&MessageOverride>) -> laravel::Result<Option<Alert>> {
        let Subject::Monitor(monitor) = self.subject;
        let is_resolved = self.outage.is_some_and(|outage| outage.resolved_at.is_some());

        let alert = match (self.event_type, purpose, self.outage) {
            // A notify node is only reached after the resolve on a path that waited for it...
            (EventType::MonitorDown, Purpose::Follow | Purpose::Announce, Some(outage)) if is_resolved => {
                Alert::recovery(monitor, outage)?
            }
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
            (Purpose::Announce, EventType::MonitorDown) if is_resolved => DeliveryKind::Recovery,
            (Purpose::Follow, _) => DeliveryKind::Reminder,
            (Purpose::Announce, EventType::MonitorUp | EventType::CertificateRenewed) => DeliveryKind::Recovery,
            (Purpose::Announce, _) if self.escalated => DeliveryKind::Escalation,
            (Purpose::Announce, _) => DeliveryKind::Alert,
        }
    }
}

/// The enabled channels a node's targets come down to for this subject. "The monitor's channels" is
/// what monitors always alerted: every channel, or the ones picked on the monitor.
pub async fn channels(targets: &Targets, subject: &Subject) -> laravel::Result<Vec<NotificationChannel>> {
    let Subject::Monitor(monitor) = subject;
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

/// Whether a flow with this graph sends to channels chosen in the flow itself, at least one of them enabled.
pub async fn names_enabled_channels(graph: &Graph) -> laravel::Result<bool> {
    let mut named = Vec::new();

    for node in &graph.nodes {
        let targets = match node.kind().and_then(|kind| kind.parse(node).ok()) {
            Some(Config::Notify(Notify { targets, .. }) | Config::Remind(Remind { targets, .. })) => targets,
            _ => continue,
        };

        if let Targets::Channels { channel_ids } = targets {
            named.extend(channel_ids);
        }
    }

    NotificationChannel::query()
        .filter(NotificationChannel::enabled.eq(true) & NotificationChannel::id.is_in(named))
        .exists()
        .await
}

/// The enabled channels that were sent anything about an incident.
pub async fn alerted_channels(incident_id: Uuid) -> laravel::Result<Vec<NotificationChannel>> {
    let alerted = scope::deliveries()
        .filter(AlertDelivery::incident_id.eq(incident_id) & AlertDelivery::status.is_in(DeliveryStatus::OUT))
        .pluck(AlertDelivery::notification_channel_id)
        .await?
        .into_iter()
        .flatten();

    NotificationChannel::query()
        .filter(NotificationChannel::enabled.eq(true) & NotificationChannel::id.is_in(alerted.collect::<Vec<_>>()))
        .get()
        .await
}

/// The channels a test run's earlier steps would have sent to, which stand in for the channels a
/// real incident reached.
pub async fn would_be_alerted(run: &FlowRun) -> laravel::Result<Vec<NotificationChannel>> {
    let mut names = would_have_sent(run).await?;
    let mut seen = Vec::new();
    names.retain(|name| {
        let is_new = !seen.contains(name);
        seen.push(name.clone());
        is_new
    });

    let channels = NotificationChannel::query()
        .filter(NotificationChannel::enabled.eq(true) & NotificationChannel::name.is_in(names.clone()))
        .get()
        .await?;

    Ok(names
        .iter()
        .filter_map(|name| channels.iter().find(|channel| channel.name == *name).cloned())
        .collect())
}

/// Every channel name a test run's steps would have sent to so far, once per alert.
async fn would_have_sent(run: &FlowRun) -> laravel::Result<Vec<String>> {
    let outputs = FlowRunStep::query()
        .filter(FlowRunStep::flow_run_id.eq(run.id))
        .order_by(FlowRunStep::started_at.asc())
        .pluck(FlowRunStep::output)
        .await?;

    Ok(outputs
        .iter()
        .flatten()
        .filter_map(|output| output["would_send_to"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect())
}

/// The channels that were sent an alert about the run's incident, not counting ones held back. A
/// test run has no deliveries, so there it is the channels its earlier steps would have sent to.
async fn heard_of_the_outage(run: &FlowRun, would_send: &[String]) -> laravel::Result<Vec<Uuid>> {
    if run.mode == RunMode::Test {
        return NotificationChannel::query()
            .filter(NotificationChannel::name.is_in(would_send.to_vec()))
            .pluck(NotificationChannel::id)
            .await;
    }

    let Some(incident_id) = run.incident_id else {
        return Ok(Vec::new());
    };

    scope::deliveries()
        .filter(
            AlertDelivery::incident_id.eq(incident_id)
                & AlertDelivery::status.is_in(DeliveryStatus::OUT)
                & AlertDelivery::kind.is_in([DeliveryKind::Alert, DeliveryKind::Escalation, DeliveryKind::Reminder]),
        )
        .pluck(AlertDelivery::notification_channel_id)
        .await
        .map(|ids| ids.into_iter().flatten().collect())
}

/// Hands an alert to each channel and says what happened as the step's output. A live run writes a
/// delivery per channel and queues the sending, or holds the alert when a limit is reached; a test
/// run only says where it would have gone and what would have been held.
pub async fn send(
    run: &FlowRun,
    node_id: &str,
    kind: DeliveryKind,
    alert: &Alert,
    channels: Vec<NotificationChannel>,
) -> laravel::Result<Value> {
    let is_test = run.mode == RunMode::Test;
    let earlier = if is_test {
        would_have_sent(run).await?
    } else {
        Vec::new()
    };
    let heard = if kind == DeliveryKind::Recovery {
        heard_of_the_outage(run, &earlier).await?
    } else {
        Vec::new()
    };
    let mut limits = Limits::of(run, earlier).await?;
    let mut sent = Vec::new();
    let mut held = Vec::new();
    let mut held_by = None;

    for channel in channels {
        // Whoever was told a monitor went down is told it is up again; only the installation's limit stands in the way...
        let waived: &[HoldReason] = match kind {
            _ if heard.contains(&channel.id) => &[HoldReason::FlowLimit, HoldReason::ChannelLimit],
            DeliveryKind::LastReminder => &[HoldReason::FlowLimit],
            _ => &[],
        };
        let reason = limits.check_past(&channel, waived).await?;
        held_by = held_by.or(reason);

        if is_test {
            match reason {
                Some(_) => held.push(channel.name),
                None => {
                    limits.would_send_to(&channel);
                    sent.push(channel.name);
                }
            }

            continue;
        }

        let delivery = create!(AlertDelivery {
            team_id: run.team_id,
            flow_run_id: Some(run.id),
            node_id: Some(node_id.to_owned()),
            notification_channel_id: Some(channel.id),
            channel_name: channel.name.clone(),
            channel_kind: channel.kind,
            incident_id: run.incident_id,
            event: alert.event.clone(),
            kind,
            status: if reason.is_some() {
                DeliveryStatus::Held
            } else {
                DeliveryStatus::Queued
            },
            held_by: reason,
            created_at: laravel::now(),
        })
        .await?;

        match reason {
            Some(_) => {
                limits.held(&delivery, &channel).await?;
                held.push(channel.name);
            }
            None => {
                SendAlert {
                    channel_id: channel.id,
                    alert: alert.clone(),
                    delivery_id: Some(delivery.id),
                }
                .dispatch()
                .await?;

                sent.push(channel.name);
            }
        }
    }

    let mut output = serde_json::Map::new();
    output.insert(
        if is_test { "would_send_to" } else { "sent_to" }.to_owned(),
        json!(sent),
    );

    if let Some(reason) = held_by {
        output.insert("held".to_owned(), json!(held));
        output.insert("held_by".to_owned(), json!(reason));
    }

    Ok(Value::Object(output))
}
