//! Changes to many monitors at once. Each is a few statements however many monitors it is about, and leaves alone what
//! already is as asked.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use laravel::db;
use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::validation::invalid;
use serde::Serialize;

use crate::actions::environments;
use crate::actions::groups;
use crate::actions::heartbeats::{self, Expectation, Rhythm};
use crate::actions::identity;
use crate::actions::logs::Entry;
use crate::actions::monitor_filters::MonitorFilter;
use crate::actions::monitors::{self, CHECK_INTERVALS};
use crate::automations::flows;
use crate::jobs::DeleteMonitors;
use crate::models::{Monitor, Probe, Tag};

/// The monitors to act on: those picked one by one, or everything a filter shows.
#[laravel::input]
pub struct Selection {
    #[validate(max_items(5000))]
    monitor_ids: Option<Vec<Uuid>>,
    filter: Option<MonitorFilter>,
    /// The monitors the filter showed to whoever chose them all.
    #[validate(max_items(50000))]
    shown: Option<Vec<Uuid>>,
}

impl Selection {
    /// The selected monitors by name, which nobody else can change until this transaction ends. One that was picked and
    /// deleted since is skipped.
    pub async fn hold(&self) -> laravel::Result<Vec<Monitor>> {
        let ids = match (&self.monitor_ids, &self.filter) {
            (Some(ids), None) if !ids.is_empty() => ids.clone(),
            (None, Some(filter)) => self.matching(filter).await?,
            _ => invalid!("selection" => "Select at least one monitor."),
        };
        identity::hold_all::<Monitor>(&ids).await?;

        Monitor::query()
            .filter(Monitor::id.is_in(&ids))
            .order_by(Monitor::name.asc())
            .order_by(Monitor::id.asc())
            .get()
            .await
    }

    /// Whoever chose them all agreed to what they saw. As many monitors can still be other ones: one recovers while
    /// another goes down.
    async fn matching(&self, filter: &MonitorFilter) -> laravel::Result<Vec<Uuid>> {
        let ids = ids(&filter.monitors().await?);

        let now: HashSet<&Uuid> = ids.iter().collect();
        let shown: HashSet<&Uuid> = self.shown.iter().flatten().collect();

        if now != shown {
            invalid!("selection" => "Nothing was changed. The list holds other monitors by now. Look it over and try again.");
        }

        Ok(ids)
    }
}

/// Why a monitor was left as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// Its job runs at set moments, so it has no interval.
    Scheduled,
    /// Its checks may take longer than the interval.
    Timeout,
    /// Only a push monitor can wait longer than a day.
    TooLong,
    /// It alerts every channel, so there is no choice of channels to add to or take from.
    AllChannels,
    /// It has as many tags as fit.
    TooManyTags,
}

/// What came of a change to a selection.
#[derive(Default)]
pub struct Outcome {
    pub changed: Vec<Monitor>,
    /// How many already were as asked.
    pub unchanged: usize,
    pub refused: Vec<(Refusal, Monitor)>,
    /// How many alert nobody because of it.
    pub silenced: usize,
}

impl Outcome {
    /// Sorts the monitors by what `judge` says: `Ok(true)` for one to change, `Ok(false)` for one that is right already.
    fn sort(monitors: Vec<Monitor>, judge: impl Fn(&Monitor) -> Result<bool, Refusal>) -> Self {
        let mut outcome = Self::default();

        for monitor in monitors {
            match judge(&monitor) {
                Ok(true) => outcome.changed.push(monitor),
                Ok(false) => outcome.unchanged += 1,
                Err(refusal) => outcome.refused.push((refusal, monitor)),
            }
        }

        outcome
    }

    /// Records what was changed; a change that every monitor already had leaves no trace.
    pub async fn log(&self, entry: Entry) -> laravel::Result<()> {
        if self.changed.is_empty() {
            return Ok(());
        }

        entry
            .with("count", self.changed.len())
            .with("names", names(&self.changed))
            .with("skipped", (!self.refused.is_empty()).then_some(self.refused.len()))
            .await
    }
}

/// Enough names to recognize a selection by in the log, without storing hundreds of them.
pub fn names(monitors: &[Monitor]) -> Vec<&str> {
    monitors.iter().take(20).map(|monitor| monitor.name.as_str()).collect()
}

pub async fn pause(monitors: Vec<Monitor>) -> laravel::Result<Outcome> {
    let everyone = ids(&monitors);
    let outcome = Outcome::sort(monitors, |monitor| Ok(!monitor.paused));

    monitors::pause(&everyone).await?;

    Ok(outcome)
}

/// Checks the paused monitors again, right away. Running ones keep their rhythm.
pub async fn resume(monitors: Vec<Monitor>) -> laravel::Result<Outcome> {
    let outcome = Outcome::sort(monitors, |monitor| Ok(monitor.paused));

    monitors::resume(&ids(&outcome.changed)).await?;

    Ok(outcome)
}

/// Moves the monitors into the group by this name, created when it is new. `None` takes them out of theirs.
pub async fn set_group(monitors: Vec<Monitor>, name: Option<&str>) -> laravel::Result<Outcome> {
    let group_id = groups::resolve(name).await?;
    let outcome = Outcome::sort(monitors, |monitor| Ok(monitor.group_id != group_id));

    update!(Monitor::query().filter(Monitor::id.is_in(ids(&outcome.changed))) { group_id }).await?;

    Ok(outcome)
}

/// Checks the monitors this often. As after any change of what is checked and when, the next check is right away, and
/// the scheduler spreads the ones after it. A push monitor gets its full time from now on.
pub async fn set_interval(monitors: Vec<Monitor>, seconds: i32) -> laravel::Result<Outcome> {
    let outcome = Outcome::sort(monitors, |monitor| {
        refusal_of_interval(monitor, seconds).map_or(Ok(monitor.interval_seconds != seconds), Err)
    });
    let now = laravel::now().timestamp();
    let (push, checked): (Vec<&Monitor>, Vec<&Monitor>) = outcome
        .changed
        .iter()
        .partition(|monitor| Rhythm::of(monitor).is_some());

    update!(Monitor::query().filter(Monitor::id.is_in(ids(checked))) {
        interval_seconds: seconds,
        next_check_at: now,
    })
    .await?;

    update!(Monitor::query().filter(Monitor::id.is_in(ids(push.iter().copied()))) { interval_seconds: seconds })
        .await?;
    let expectations = push.into_iter().filter_map(|monitor| {
        let Probe::Push(probe) = &*monitor.probe else {
            return None;
        };
        let rhythm = Rhythm::new(probe, seconds, monitor.timeout_seconds);
        let next = rhythm.after(now);
        // A job that is running does not start over because a setting changed.
        let deadline = monitor
            .run_started_at
            .map_or(next.deadline, |started_at| rhythm.run_deadline(started_at));

        Some((monitor.id, Expectation { deadline, ..next }, monitor.run_started_at))
    });
    heartbeats::expect_all(expectations).await?;

    Ok(outcome)
}

fn refusal_of_interval(monitor: &Monitor, seconds: i32) -> Option<Refusal> {
    match &*monitor.probe {
        Probe::Push(push) if push.schedule.is_some() => Some(Refusal::Scheduled),
        Probe::Push(_) => None,
        _ if !CHECK_INTERVALS.contains(&seconds) => Some(Refusal::TooLong),
        _ => None,
    }
    .or_else(|| (monitor.timeout_seconds >= seconds).then_some(Refusal::Timeout))
}

/// Puts the monitors in the environment by this name, created when it is new. `None` takes them out of theirs.
pub async fn set_environment(monitors: Vec<Monitor>, name: Option<&str>) -> laravel::Result<Outcome> {
    let environment_id = environments::resolve(name).await?;
    let outcome = Outcome::sort(monitors, |monitor| Ok(monitor.environment_id != environment_id));

    update!(Monitor::query().filter(Monitor::id.is_in(ids(&outcome.changed))) { environment_id }).await?;

    Ok(outcome)
}

/// The form and the API take no more tags than this for a monitor.
const MOST_TAGS: usize = 20;

/// Adds a tag and leaves the other tags alone.
pub async fn add_tag(monitors: Vec<Monitor>, tag_id: Uuid) -> laravel::Result<Outcome> {
    let tagged = tagged(&monitors, tag_id).await?;
    let mut counts: HashMap<Uuid, usize> = HashMap::new();
    let rows: Vec<Uuid> = db::table("monitor_tag")
        .filter(db::col("monitor_id").is_in(ids(&monitors)))
        .pluck("monitor_id")
        .await?;
    for id in rows {
        *counts.entry(id).or_default() += 1;
    }
    let outcome = Outcome::sort(monitors, |monitor| match counts.get(&monitor.id) {
        _ if tagged.contains(&monitor.id) => Ok(false),
        Some(count) if *count >= MOST_TAGS => Err(Refusal::TooManyTags),
        _ => Ok(true),
    });
    let ids = ids(&outcome.changed);

    if !ids.is_empty() {
        db::query!(
            "INSERT INTO monitor_tag (monitor_id, tag_id)
             SELECT id, {tag_id} FROM monitors WHERE id IN ({...ids})
             ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }

    Ok(outcome)
}

pub async fn remove_tag(monitors: Vec<Monitor>, tag: &Tag) -> laravel::Result<Outcome> {
    let tagged = tagged(&monitors, tag.id).await?;
    let outcome = Outcome::sort(monitors, |monitor| Ok(tagged.contains(&monitor.id)));

    db::table("monitor_tag")
        .filter(db::col("tag_id").eq(tag.id) & db::col("monitor_id").is_in(ids(&outcome.changed)))
        .delete()
        .await?;

    Ok(outcome)
}

async fn tagged(monitors: &[Monitor], tag_id: Uuid) -> laravel::Result<HashSet<Uuid>> {
    let ids: Vec<Uuid> = db::table("monitor_tag")
        .filter(db::col("tag_id").eq(tag_id) & db::col("monitor_id").is_in(ids(monitors)))
        .pluck("monitor_id")
        .await?;

    Ok(ids.into_iter().collect())
}

/// Alerts these channels too.
pub async fn add_channels(monitors: Vec<Monitor>, channel_ids: &[Uuid]) -> laravel::Result<Outcome> {
    let chosen = chosen_channels(&monitors).await?;
    let outcome = Outcome::sort(monitors, |monitor| {
        let own = own_channels(monitor, &chosen)?;

        Ok(channel_ids.iter().any(|id| !own.contains(id)))
    });
    attach(&ids(&outcome.changed), channel_ids).await?;

    Ok(outcome)
}

/// Stops alerting these channels.
pub async fn remove_channels(monitors: Vec<Monitor>, channel_ids: &[Uuid]) -> laravel::Result<Outcome> {
    let chosen = chosen_channels(&monitors).await?;
    let mut outcome = Outcome::sort(monitors, |monitor| {
        let own = own_channels(monitor, &chosen)?;

        Ok(channel_ids.iter().any(|id| own.contains(id)))
    });
    outcome.silenced = outcome
        .changed
        .iter()
        .filter_map(|monitor| chosen.get(&monitor.id))
        .filter(|own| own.iter().all(|id| channel_ids.contains(id)))
        .count();

    db::table(CHANNELS)
        .filter(
            db::col("monitor_id").is_in(ids(&outcome.changed)) & db::col("notification_channel_id").is_in(channel_ids),
        )
        .delete()
        .await?;

    Ok(outcome)
}

/// Alerts exactly these channels from now on.
pub async fn replace_channels(monitors: Vec<Monitor>, channel_ids: &[Uuid]) -> laravel::Result<Outcome> {
    let chosen = chosen_channels(&monitors).await?;
    let wanted: HashSet<Uuid> = channel_ids.iter().copied().collect();
    let outcome = Outcome::sort(monitors, |monitor| {
        Ok(own_channels(monitor, &chosen).ok() != Some(wanted.clone()))
    });
    let changed = ids(&outcome.changed);

    db::table(CHANNELS)
        .filter(db::col("monitor_id").is_in(&changed) & db::col("notification_channel_id").is_not_in(channel_ids))
        .delete()
        .await?;
    attach(&changed, channel_ids).await?;
    update!(Monitor::query().filter(Monitor::id.is_in(&changed)) { alert_all_channels: false }).await?;

    Ok(outcome)
}

/// Alerts every channel, also those added later.
pub async fn alert_all_channels(monitors: Vec<Monitor>) -> laravel::Result<Outcome> {
    let outcome = Outcome::sort(monitors, |monitor| Ok(!monitor.alert_all_channels));

    update!(Monitor::query().filter(Monitor::id.is_in(ids(&outcome.changed))) { alert_all_channels: true }).await?;

    Ok(outcome)
}

const CHANNELS: &str = "monitor_notification_channel";

/// The channels chosen for each of the monitors that has any.
async fn chosen_channels(monitors: &[Monitor]) -> laravel::Result<HashMap<Uuid, HashSet<Uuid>>> {
    let rows: Vec<(Uuid, Uuid)> = db::table(CHANNELS)
        .select(["monitor_id", "notification_channel_id"])
        .filter(db::col("monitor_id").is_in(ids(monitors)))
        .get()
        .await?;
    let mut chosen: HashMap<Uuid, HashSet<Uuid>> = HashMap::new();

    for (monitor_id, channel_id) in rows {
        chosen.entry(monitor_id).or_default().insert(channel_id);
    }

    Ok(chosen)
}

fn own_channels(monitor: &Monitor, chosen: &HashMap<Uuid, HashSet<Uuid>>) -> Result<HashSet<Uuid>, Refusal> {
    if monitor.alert_all_channels {
        return Err(Refusal::AllChannels);
    }

    Ok(chosen.get(&monitor.id).cloned().unwrap_or_default())
}

async fn attach(monitor_ids: &[Uuid], channel_ids: &[Uuid]) -> laravel::Result<()> {
    if monitor_ids.is_empty() || channel_ids.is_empty() {
        return Ok(());
    }

    db::query!(
        "INSERT INTO monitor_notification_channel (monitor_id, notification_channel_id)
         SELECT monitors.id, notification_channels.id FROM monitors CROSS JOIN notification_channels
         WHERE monitors.id IN ({...monitor_ids}) AND notification_channels.id IN ({...channel_ids})
         ON CONFLICT DO NOTHING"
    )
    .insert()
    .await?;

    Ok(())
}

/// Up to so many monitors are deleted while someone waits. Each takes its results along, a month of which is tens of
/// thousands of rows for one that is checked every minute.
pub const DELETED_AT_ONCE: usize = 10;

/// Deletes the monitors and says whether they are gone already. More than a few are paused and marked now, and deleted
/// by the worker. They give up their key at once, so a script that sends it again makes a new monitor instead of
/// changing one that is about to go.
pub async fn delete(monitors: &[Monitor]) -> laravel::Result<bool> {
    if monitors.len() <= DELETED_AT_ONCE {
        delete_together(&ids(monitors)).await?;

        return Ok(true);
    }

    update!(Monitor::query().filter(Monitor::id.is_in(ids(monitors))) {
        paused: true,
        pruned_at: None,
        deleting: true,
        key: None,
        managed_by: None,
    })
    .await?;
    DeleteMonitors {
        monitor_ids: ids(monitors),
    }
    .dispatch()
    .await?;

    Ok(false)
}

/// Queues the deletion again of monitors that have been waiting for it for long. The job is queued after what marked them is
/// stored, so it is lost when the app stops in between or the queue cannot be reached.
pub async fn delete_forgotten() -> laravel::Result<()> {
    let monitor_ids: Vec<Uuid> = Monitor::query()
        .filter(Monitor::deleting.eq(true) & Monitor::updated_at.lt(laravel::now().minus(1.hour())))
        .pluck(Monitor::id)
        .await?;

    if !monitor_ids.is_empty() {
        DeleteMonitors { monitor_ids }.dispatch().await?;
    }

    Ok(())
}

/// Takes the monitors out of everything that names them, as deleting them would. For those that are to be deleted by the
/// worker and may not be found anywhere until then.
pub async fn take_out(monitors: &[Monitor]) -> laravel::Result<()> {
    for table in [
        "service_role_members",
        "monitor_status_page",
        "maintenance_window_monitor",
    ] {
        db::table(table)
            .filter(db::col("monitor_id").is_in(ids(monitors)))
            .delete()
            .await?;
    }

    Ok(())
}

/// Deletes a few of the marked monitors at a time until this much time has passed, and gives back which are left. One
/// that someone resumed in the meantime has lost its mark and stays.
pub async fn delete_for(monitor_ids: Vec<Uuid>, limit: Duration) -> laravel::Result<Vec<Uuid>> {
    let started_at = Instant::now();
    let mut left = monitor_ids;

    while !left.is_empty() && started_at.elapsed() < limit {
        let rest = left.split_off(left.len().min(DELETED_AT_ONCE));
        db::transaction(async |_| {
            identity::hold_all::<Monitor>(&left).await?;
            let marked = Monitor::query()
                .filter(Monitor::id.is_in(&left) & Monitor::deleting.eq(true))
                .get()
                .await?;

            delete_together(&ids(&marked)).await
        })
        .await?;
        left = rest;
    }

    Ok(left)
}

/// Deletes the monitors now, however many there are.
pub async fn delete_together(ids: &[Uuid]) -> laravel::Result<()> {
    Monitor::query().filter(Monitor::id.is_in(ids)).delete().await?;

    flows::stop_runs_about_any(ids).await
}

fn ids<'a>(monitors: impl IntoIterator<Item = &'a Monitor>) -> Vec<Uuid> {
    monitors.into_iter().map(|monitor| monitor.id).collect()
}
