//! What keeps a flow from sending without end. Three limits apply to every alert, in this order: the
//! whole installation's per hour, the run's own, and the channel's per window. An alert over a limit
//! is held: recorded, not sent, and counted in one summary the channel gets once the window is over.

use std::collections::HashSet;

use laravel::db::{self, values};
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::actions::alerts::Alert;
use crate::actions::installation;
use crate::automations::{notices, scope};
use crate::jobs::SendAlert;
use crate::models::{
    AlertDelivery, AlertSummary, AlertingSettings, DeliveryKind, DeliveryStatus, Flow, FlowRun, HoldReason, Incident,
    Monitor, NotificationChannel, RunMode, RunStatus, Service,
};

const AN_HOUR: i64 = 60 * 60;
/// How long a channel without a limit of its own waits for the summary of what another limit held.
const SUMMARY_WAIT: i64 = 10 * 60;
/// How many monitors a summary names before it counts the rest.
const NAMED: usize = 10;

impl AlertingSettings {
    /// The installation's settings, which the migration that made the table also filled in.
    pub async fn current() -> laravel::Result<Self> {
        match Self::query().first().await? {
            Some(settings) => Ok(settings),
            None => create!(AlertingSettings {}).await,
        }
    }

    /// When the limit was reached within the last hour, which is as long as one trip lasts.
    pub fn tripped_lately(&self) -> Option<Timestamp> {
        let an_hour_ago = laravel::now().timestamp().minus(AN_HOUR.seconds());

        self.tripped_at.filter(|tripped_at| *tripped_at > an_hour_ago)
    }
}

/// The limits one sending step checks its alerts against. A test run sends nothing, so what it would
/// have sent is counted here instead of read from the deliveries.
pub struct Limits {
    settings: AlertingSettings,
    per_run: Option<i32>,
    run: FlowRunRef,
    /// The channels a test run would have sent to so far, by name: that is all its steps keep.
    would_send: Vec<String>,
}

struct FlowRunRef {
    id: Uuid,
    is_test: bool,
}

impl Limits {
    /// `would_send` names the channels a test run's earlier steps would have sent to.
    pub async fn of(run: &FlowRun, would_send: Vec<String>) -> laravel::Result<Self> {
        let per_run = Flow::find(run.flow_id).await?.and_then(|flow| flow.max_alerts_per_run);

        Ok(Self {
            settings: AlertingSettings::current().await?,
            per_run,
            run: FlowRunRef {
                id: run.id,
                is_test: run.mode == RunMode::Test,
            },
            would_send,
        })
    }

    /// The limits of an alert passed on to a backup channel after its run's step was done: the
    /// installation's and the channel's.
    pub async fn outside_a_run() -> laravel::Result<Self> {
        Ok(Self {
            settings: AlertingSettings::current().await?,
            per_run: None,
            run: FlowRunRef {
                id: Uuid::nil(),
                is_test: false,
            },
            would_send: Vec::new(),
        })
    }

    /// Which limit, if any, keeps the next alert to this channel back.
    pub async fn check(&self, channel: &NotificationChannel) -> laravel::Result<Option<HoldReason>> {
        self.check_past(channel, &[]).await
    }

    /// The same for an alert that some limits make way for.
    pub async fn check_past(
        &self,
        channel: &NotificationChannel,
        waived: &[HoldReason],
    ) -> laravel::Result<Option<HoldReason>> {
        let now = laravel::now().timestamp();
        let would_send = self.would_send.len() as u64;
        let applies = |reason: HoldReason| !waived.contains(&reason);

        if let Some(max) = self
            .settings
            .max_alerts_per_hour
            .filter(|_| applies(HoldReason::GlobalLimit))
        {
            let sent = sent().filter(AlertDelivery::created_at.gt(now.minus(AN_HOUR.seconds())));

            if sent.count().await? + would_send >= at_least_zero(max) {
                return Ok(Some(HoldReason::GlobalLimit));
            }
        }

        if let Some(max) = self.per_run.filter(|_| applies(HoldReason::FlowLimit)) {
            let sent = sent().filter(AlertDelivery::flow_run_id.eq(self.run.id));

            if sent.count().await? + would_send >= at_least_zero(max) {
                return Ok(Some(HoldReason::FlowLimit));
            }
        }

        if let Some(limit) = channel.rate_limit().filter(|_| applies(HoldReason::ChannelLimit)) {
            let since = now.minus(i64::from(limit.window_seconds).seconds());
            let sent = sent()
                .filter(AlertDelivery::notification_channel_id.eq(channel.id) & AlertDelivery::created_at.gt(since));
            let would_send = self.would_send.iter().filter(|name| **name == channel.name).count() as u64;

            if sent.count().await? + would_send >= at_least_zero(limit.count) {
                return Ok(Some(HoldReason::ChannelLimit));
            }
        }

        Ok(None)
    }

    /// Notes that a test run would have sent to this channel.
    pub fn would_send_to(&mut self, channel: &NotificationChannel) {
        if self.run.is_test {
            self.would_send.push(channel.name.clone());
        }
    }

    /// What follows from holding an alert back: the channel is owed a summary, and reaching the
    /// installation's limit is something the admins hear of, once per hour it lasts.
    pub async fn held(&mut self, delivery: &AlertDelivery, channel: &NotificationChannel) -> laravel::Result<()> {
        let Some(reason) = delivery.held_by else {
            return Ok(());
        };
        // The summary counts from the alert that opened it, which was recorded before this moment...
        let now = delivery.created_at;

        let due_at = match reason {
            HoldReason::GlobalLimit => self.trip().await?.plus(AN_HOUR.seconds()),
            HoldReason::FlowLimit | HoldReason::ChannelLimit => {
                let wait = channel
                    .rate_limit()
                    .map_or(SUMMARY_WAIT, |limit| i64::from(limit.window_seconds));

                now.plus(wait.seconds())
            }
        };

        loop {
            db::table("alert_summaries")
                .insert_or_ignore(values! {
                    id: laravel::str::uuid7(),
                    team_id: scope::team_id(),
                    notification_channel_id: channel.id,
                    starts_at: now,
                    due_at: due_at,
                    pending: true,
                })
                .await?;

            // Workers hold alerts side by side. Whoever opened the summary may have done so for a later alert than
            // this one, and the lock this takes keeps the summary from leaving before this alert can be counted. When
            // it left just now, the next one is opened.
            let channel_id = channel.id;
            let is_counted = db::query!(
                "UPDATE alert_summaries SET starts_at = LEAST(starts_at, {now})
                 WHERE notification_channel_id = {channel_id} AND pending"
            )
            .update()
            .await?;

            if is_counted > 0 {
                return Ok(());
            }
        }
    }

    /// Marks the installation's limit as reached and returns since when. Only the step that finds it
    /// newly reached gets to write that, and so only it mails the admins.
    async fn trip(&mut self) -> laravel::Result<Timestamp> {
        if let Some(tripped_at) = self.settings.tripped_lately() {
            return Ok(tripped_at);
        }

        let now = laravel::now().timestamp();
        let an_hour_ago = now.minus(AN_HOUR.seconds());
        let newly = update!(AlertingSettings::query().filter(
            AlertingSettings::id.eq(self.settings.id)
                & (AlertingSettings::tripped_at.is_null() | AlertingSettings::tripped_at.le(an_hour_ago))
        ) {
            tripped_at: now
        })
        .await?;

        self.settings = AlertingSettings::current().await?;

        if newly > 0 {
            notices::alerts_paused(self.settings.max_alerts_per_hour.unwrap_or_default()).await;
        }

        Ok(self.settings.tripped_at.unwrap_or(now))
    }
}

/// The limit of a run that has sent as many alerts as it may, or `None` while it has some left.
pub async fn used_up(run: &FlowRun) -> laravel::Result<Option<i32>> {
    let Some(max) = Flow::find(run.flow_id).await?.and_then(|flow| flow.max_alerts_per_run) else {
        return Ok(None);
    };
    let sent = sent().filter(AlertDelivery::flow_run_id.eq(run.id)).count().await?;

    Ok((sent >= at_least_zero(max)).then_some(max))
}

/// The alerts that count towards a limit: those sent or on their way, without the summaries, which no limit holds.
fn sent() -> laravel::db::Builder<AlertDelivery> {
    scope::deliveries()
        .filter(AlertDelivery::status.is_in(DeliveryStatus::OUT) & AlertDelivery::kind.ne(DeliveryKind::Summary))
}

fn at_least_zero(limit: i32) -> u64 {
    u64::try_from(limit).unwrap_or(0)
}

/// Whether a flow has started as many runs in the last hour as it may.
pub async fn is_out_of_runs(flow: &Flow) -> laravel::Result<bool> {
    let Some(max) = flow.max_runs_per_hour else {
        return Ok(false);
    };

    let an_hour_ago = laravel::now().timestamp().minus(AN_HOUR.seconds());
    let started = scope::runs()
        .filter(
            FlowRun::flow_id.eq(flow.id)
                & FlowRun::mode.eq(RunMode::Live)
                & FlowRun::started_at.gt(an_hour_ago)
                & (FlowRun::reason.is_null() | FlowRun::reason.ne(FLOW_LIMIT)),
        )
        .count()
        .await?;

    Ok(started >= at_least_zero(max))
}

/// The reason a run carries that was not started because its flow had run too often.
pub const FLOW_LIMIT: &str = "flow_limit";

/// Whether this is the first run in an hour that the flow's limit turned away, which is when it is
/// worth telling someone; every later one within the hour would say the same.
pub async fn is_first_turned_away(run: &FlowRun) -> laravel::Result<bool> {
    let an_hour_ago = laravel::now().timestamp().minus(AN_HOUR.seconds());
    let turned_away = scope::runs()
        .filter(
            FlowRun::flow_id.eq(run.flow_id)
                & FlowRun::status.eq(RunStatus::Cancelled)
                & FlowRun::reason.eq(FLOW_LIMIT)
                & FlowRun::started_at.gt(an_hour_ago),
        )
        .count()
        .await?;

    Ok(turned_away <= 1)
}

/// Sends the summaries that are due: one message per channel saying how many alerts were held back
/// from it and for which monitors. Scheduled every minute, so it does not depend on a delayed job
/// surviving in the queue, and a summary is at most that late.
pub async fn send_due_summaries() -> laravel::Result<()> {
    if !installation::is_active().await? {
        return Ok(());
    }

    let due = AlertSummary::query()
        .filter(AlertSummary::pending.eq(true) & AlertSummary::due_at.le(laravel::now().timestamp()))
        .pluck(AlertSummary::id)
        .await?;

    for id in due {
        db::transaction(async |_| {
            // Two schedulers may find the same summary; the lock lets one of them send it...
            let summary = AlertSummary::query()
                .filter(AlertSummary::id.eq(id) & AlertSummary::pending.eq(true))
                .lock_for_update()
                .first()
                .await?;

            match summary {
                Some(summary) => send_summary(summary).await,
                None => Ok(()),
            }
        })
        .await?;
    }

    Ok(())
}

async fn send_summary(mut summary: AlertSummary) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let held = scope::deliveries()
        .filter(
            AlertDelivery::notification_channel_id.eq(summary.notification_channel_id)
                & AlertDelivery::status.eq(DeliveryStatus::Held)
                & AlertDelivery::created_at.ge(summary.starts_at)
                & AlertDelivery::created_at.le(now),
        )
        .order_by(AlertDelivery::created_at.asc())
        .order_by(AlertDelivery::id.asc())
        .get()
        .await?;

    update!(summary {
        pending: None::<bool>,
        sent_at: now,
    })
    .await?;

    let channel = NotificationChannel::find(summary.notification_channel_id).await?;
    let Some(channel) = channel.filter(|channel| channel.enabled && !held.is_empty()) else {
        return Ok(());
    };

    let outages = Outages::among(&held).await?;
    let alert = Alert::held_back(held.len(), &subjects_of(&held, &outages).await?, &outages)?;
    let delivery = create!(AlertDelivery {
        team_id: summary.team_id,
        notification_channel_id: Some(channel.id),
        channel_name: channel.name.clone(),
        channel_kind: channel.kind,
        event: alert.event.clone(),
        kind: DeliveryKind::Summary,
        status: DeliveryStatus::Queued,
        created_at: now,
    })
    .await?;

    SendAlert {
        channel_id: channel.id,
        alert,
        delivery_id: Some(delivery.id),
    }
    .dispatch()
    .await?;

    Ok(())
}

/// How the outages stand that held alerts were about. Their recovery is not told to a channel that only has the
/// summary, so the summary says which part is over.
#[derive(Default)]
pub struct Outages {
    pub total: usize,
    ongoing: HashSet<Uuid>,
}

impl Outages {
    async fn among(held: &[AlertDelivery]) -> laravel::Result<Self> {
        let ids: HashSet<Uuid> = held
            .iter()
            .filter(|delivery| delivery.kind != DeliveryKind::Recovery)
            .filter_map(|delivery| delivery.incident_id)
            .collect();
        let ongoing = Incident::query()
            .filter(Incident::id.is_in(ids.iter().copied().collect::<Vec<_>>()) & Incident::resolved_at.is_null())
            .pluck(Incident::id)
            .await?;

        Ok(Self {
            total: ids.len(),
            ongoing: ongoing.into_iter().collect(),
        })
    }

    pub fn ongoing(&self) -> usize {
        self.ongoing.len()
    }

    fn is_ongoing(&self, delivery: &AlertDelivery) -> bool {
        delivery.incident_id.is_some_and(|id| self.ongoing.contains(&id))
    }
}

/// The names of the monitors and services the held alerts were about, each once: first those still in trouble, and
/// then in the order they were first held.
async fn subjects_of(held: &[AlertDelivery], outages: &Outages) -> laravel::Result<Vec<String>> {
    let run_ids: Vec<_> = held.iter().filter_map(|delivery| delivery.flow_run_id).collect();
    let runs = scope::runs().filter(FlowRun::id.is_in(run_ids)).get().await?;
    let monitor_ids: Vec<_> = runs.iter().filter_map(|run| run.monitor_id).collect();
    let monitors = Monitor::query().filter(Monitor::id.is_in(monitor_ids)).get().await?;
    let service_ids: Vec<_> = runs.iter().filter_map(|run| run.service_id).collect();
    let services = Service::query().filter(Service::id.is_in(service_ids)).get().await?;

    let mut names: Vec<String> = Vec::new();
    let (ongoing, rest): (Vec<_>, Vec<_>) = held.iter().partition(|delivery| outages.is_ongoing(delivery));
    for delivery in ongoing.into_iter().chain(rest) {
        let Some(run) = runs.iter().find(|run| Some(run.id) == delivery.flow_run_id) else {
            continue;
        };
        let monitor = monitors.iter().find(|monitor| Some(monitor.id) == run.monitor_id);
        let service = services.iter().find(|service| Some(service.id) == run.service_id);
        let name = monitor
            .map(|monitor| &monitor.name)
            .or(service.map(|service| &service.name));

        if let Some(name) = name.filter(|name| !names.contains(name)) {
            names.push(name.clone());
        }
    }

    Ok(names)
}

/// "API, Shop and 3 more": the first few names, then how many are left.
pub fn listed(names: &[String]) -> String {
    let shown = names.iter().take(NAMED).cloned().collect::<Vec<_>>().join(", ");

    match names.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}
