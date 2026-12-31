//! Push monitors: what a job reports about itself, and when its silence counts as a failure.

use std::collections::HashMap;

use laravel::model::update;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::actions::probes::Outcome;
use crate::actions::{maintenance, monitors};
use crate::models::{CronSchedule, Monitor, Probe, PushProbe};

/// The longest interval a push monitor may have, enough for a monthly job.
pub const LONGEST_INTERVAL: i32 = 31 * 24 * 60 * 60;
/// How long a job may be late, in seconds.
pub const GRACE: std::ops::RangeInclusive<i32> = 60..=24 * 60 * 60;
/// How long a job may take, in seconds.
pub const MAX_RUN: std::ops::RangeInclusive<i32> = 60..=7 * 24 * 60 * 60;

/// What a job that maintenance excused before gets at least after another window, in seconds. It is short, or windows that
/// follow each other within the grace period would put off the alert for ever.
const TIME_TO_REPORT: i64 = 5 * 60;

/// How often a job is expected to report, and how late it may be.
#[derive(PartialEq)]
pub struct Rhythm {
    schedule: Option<CronSchedule>,
    interval_seconds: i32,
    grace_seconds: i32,
    max_run_seconds: i32,
}

/// The next moment a job should report, and the deadline after which its silence counts as a failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Expectation {
    pub expected_at: Timestamp,
    pub deadline: Timestamp,
}

impl Rhythm {
    pub fn new(push: &PushProbe, interval_seconds: i32, timeout_seconds: i32) -> Self {
        // Monitors from before the grace period was a setting of its own used the timeout for it.
        let grace_seconds = push.grace_seconds.unwrap_or(timeout_seconds);

        Self {
            schedule: push.schedule.clone(),
            interval_seconds,
            grace_seconds,
            max_run_seconds: push.max_run_seconds.unwrap_or(grace_seconds),
        }
    }

    /// The rhythm of a push monitor; `None` for one that is checked from here.
    pub fn of(monitor: &Monitor) -> Option<Self> {
        match &*monitor.probe {
            Probe::Push(push) => Some(Self::new(push, monitor.interval_seconds, monitor.timeout_seconds)),
            _ => None,
        }
    }

    pub fn schedule(&self) -> Option<&CronSchedule> {
        self.schedule.as_ref()
    }

    pub fn grace_seconds(&self) -> i32 {
        self.grace_seconds
    }

    pub fn max_run_seconds(&self) -> i32 {
        self.max_run_seconds
    }

    /// When a job that started at this moment should be done.
    pub fn run_deadline(&self, started_at: Timestamp) -> Timestamp {
        started_at.plus(self.max_run_seconds.seconds())
    }

    /// What to expect of a job that was last heard of, or first waited for, at this moment.
    pub fn after(&self, moment: Timestamp) -> Expectation {
        let expected_at = self
            .schedule
            .as_ref()
            .and_then(|schedule| schedule.next(moment))
            .unwrap_or_else(|| moment.plus(self.interval_seconds.seconds()));

        Expectation {
            expected_at,
            deadline: expected_at.plus(self.grace_seconds.seconds()),
        }
    }

    /// What to expect once these settings replace `stored`. A job that still runs at the same moments is expected when it
    /// was, or saving the monitor again and again would hide that it never reports.
    pub fn after_a_change(&self, stored: &Monitor) -> Expectation {
        let is_same_pace = Rhythm::of(stored).is_some_and(|current| {
            current.schedule == self.schedule
                && (self.schedule.is_some() || current.interval_seconds == self.interval_seconds)
        });

        match stored.expected_at.filter(|_| is_same_pace) {
            Some(expected_at) => Expectation {
                expected_at,
                deadline: expected_at.plus(self.grace_seconds.seconds()),
            },
            None => self.after(laravel::now().timestamp()),
        }
    }

    /// What to expect after maintenance that ended at this moment, and whether that excuses the job from what it was
    /// expected to do. A job that did not have to report before the end keeps its deadline. One that did gets its full
    /// time again, but only once: from then on until it is heard of, maintenance leaves it just the time to report.
    fn after_maintenance(&self, monitor: &Monitor, ended_at: Timestamp) -> (Expectation, bool) {
        let stored = monitor.expected_at.zip(self.deadline_of(monitor));
        let is_still_to_come = |expected_at: Timestamp| monitor.run_started_at.is_none() && expected_at >= ended_at;

        match stored {
            Some((expected_at, deadline)) if monitor.excused => {
                let time_to_report = i64::from(self.interval_seconds)
                    .saturating_add(self.grace_seconds.into())
                    .min(TIME_TO_REPORT);

                (
                    Expectation {
                        expected_at,
                        deadline: deadline.max(ended_at.plus(time_to_report.seconds())),
                    },
                    true,
                )
            }
            Some((expected_at, deadline)) if is_still_to_come(expected_at) => {
                (Expectation { expected_at, deadline }, false)
            }
            _ => (self.after(ended_at), true),
        }
    }

    /// The deadline the monitor has when nothing gets in between, if its next run is known.
    fn deadline_of(&self, monitor: &Monitor) -> Option<Timestamp> {
        match monitor.run_started_at {
            Some(started_at) => Some(self.run_deadline(started_at)),
            None => monitor
                .expected_at
                .map(|expected_at| expected_at.plus(self.grace_seconds.seconds())),
        }
    }

    /// What to expect after a run that was heard of at this moment. A clock that runs a little ahead makes a job on a
    /// schedule report just before its time, and then it is not expected again a moment later.
    fn after_a_run(&self, expected_at: Option<Timestamp>, moment: Timestamp) -> Expectation {
        match expected_at.filter(|expected_at| self.is_just_ahead_of(*expected_at, moment)) {
            Some(expected_at) => self.after(expected_at),
            None => self.after(moment),
        }
    }

    fn is_just_ahead_of(&self, expected_at: Timestamp, moment: Timestamp) -> bool {
        let Some(following) = self.schedule.as_ref().and_then(|schedule| schedule.next(expected_at)) else {
            return false;
        };
        let ahead = expected_at.as_second() - moment.as_second();
        let half_way = (following.as_second() - expected_at.as_second()) / 2;

        moment < expected_at && ahead <= half_way.min(self.grace_seconds.into())
    }

    /// What to expect once a deadline was missed. Counting from the missed moment, or from when the run began that did
    /// not finish, keeps a job on its rhythm, unless nothing was looked at for so long that the next one is behind us
    /// too.
    fn after_a_miss(
        &self,
        expected_at: Option<Timestamp>,
        run_started_at: Option<Timestamp>,
        now: Timestamp,
    ) -> Expectation {
        let next = match (run_started_at, expected_at) {
            (Some(started_at), _) => Some(self.after_a_run(expected_at, started_at)),
            (None, Some(missed)) => Some(self.after(missed)),
            (None, None) => None,
        };

        next.filter(|next| next.deadline > now)
            .unwrap_or_else(|| self.after(now))
    }

    /// The time on the clock the job runs by, for a message.
    fn clock(&self, moment: Timestamp) -> String {
        let zone = self
            .schedule
            .as_ref()
            .and_then(|schedule| TimeZone::get(&schedule.timezone).ok())
            .unwrap_or(TimeZone::UTC);

        moment.to_zoned_datetime(zone).strftime("%H:%M %Z").to_string()
    }
}

/// Why these settings of a push monitor cannot be used.
pub fn problem(push: &PushProbe) -> Option<&'static str> {
    if push.grace_seconds.is_some_and(|seconds| !GRACE.contains(&seconds)) {
        return Some("The probe grace_seconds must be between 60 and 86400.");
    }

    if push.max_run_seconds.is_some_and(|seconds| !MAX_RUN.contains(&seconds)) {
        return Some("The probe max_run_seconds must be between 60 and 604800.");
    }

    push.schedule.as_ref().and_then(CronSchedule::problem)
}

/// What a job says about itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    #[default]
    Succeeded,
    Started,
    Failed,
}

/// A signal with everything the job sent along. Every field may be missing: a server that passes heartbeats on after
/// a move may run a version that knows fewer of them, and a bare heartbeat means that the job succeeded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub signal: Signal,
    pub exit_code: Option<u8>,
    pub message: Option<String>,
    /// How long the job says it took, for one that does not report its start.
    pub took_ms: Option<i64>,
    /// The end of what the job printed. It can hold secrets, so only admins get to see it.
    pub output: Option<String>,
}

impl Report {
    pub fn of(signal: Signal) -> Self {
        Self {
            signal,
            ..Self::default()
        }
    }

    pub fn exited(code: u8) -> Self {
        Self {
            exit_code: Some(code),
            ..Self::of(if code == 0 { Signal::Succeeded } else { Signal::Failed })
        }
    }

    /// The report that belongs to the part of the address after the token; `None` for one that means nothing.
    pub fn named(name: Option<&str>) -> Option<Self> {
        match name {
            None => Some(Self::of(Signal::Succeeded)),
            Some("start") => Some(Self::of(Signal::Started)),
            Some("fail") => Some(Self::of(Signal::Failed)),
            Some(code) => code.parse().ok().map(Self::exited),
        }
    }

    fn cause(&self) -> String {
        match (&self.message, self.exit_code) {
            (Some(message), _) => message.clone(),
            (None, Some(code)) => format!("Reported a failure (exit code {code})"),
            (None, None) => "Reported a failure".into(),
        }
    }
}

/// Takes in what the job behind a push monitor reports.
pub async fn receive(monitor: Monitor, report: Report) -> laravel::Result<()> {
    let Some(rhythm) = Rhythm::of(&monitor) else {
        return Ok(());
    };

    if maintenance::is_over(monitor.id).await? {
        return match report.signal {
            Signal::Started => Ok(()),
            Signal::Succeeded | Signal::Failed => note(monitor, &rhythm).await,
        };
    }

    match report.signal {
        // Nobody waits for a paused monitor, so its trouble does not count either.
        Signal::Started | Signal::Failed if monitor.paused => Ok(()),
        Signal::Started => start(monitor, &rhythm).await,
        Signal::Succeeded | Signal::Failed => finish(monitor, &rhythm, report).await,
    }
}

/// The job is running and gets its maximum run time to finish. One that starts again without having finished is on a
/// new run.
async fn start(mut monitor: Monitor, rhythm: &Rhythm) -> laravel::Result<()> {
    let now = laravel::now().timestamp();

    update!(monitor {
        run_started_at: Some(now),
        next_check_at: rhythm.run_deadline(now),
    })
    .await
}

/// Remembers that the job reported during maintenance, which counts for nothing else. The monitor stays due, as
/// everything under maintenance does, and is looked at when the window ends.
async fn note(mut monitor: Monitor, rhythm: &Rhythm) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let next = rhythm.after_a_run(monitor.expected_at, now);

    update!(monitor {
        expected_at: Some(next.expected_at),
        next_check_at: now,
        run_started_at: None::<Timestamp>,
        excused: false,
    })
    .await
}

async fn finish(mut monitor: Monitor, rhythm: &Rhythm, report: Report) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let run_ms = monitor
        .run_started_at
        .map(|started_at| (now.as_millisecond() - started_at.as_millisecond()).max(0))
        .or(report.took_ms);
    let outcome = match report.signal {
        Signal::Failed => Outcome::down(report.cause()),
        _ => Outcome::up(None, report.message),
    };

    let next = rhythm.after_a_run(monitor.expected_at, now);
    expect(&mut monitor, next).await?;
    monitors::record(
        monitor,
        Outcome {
            run_ms,
            response: report.output,
            ..outcome
        },
    )
    .await?;

    Ok(())
}

/// Records a failure when the deadline passed in silence. Anything else that asks for a check, such as the button on
/// the monitor's page, finds a push monitor that is still within its time and leaves it alone.
pub async fn check(monitor: Monitor) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let Some(rhythm) = Rhythm::of(&monitor).filter(|_| monitor.next_check_at <= now) else {
        return Ok(());
    };
    let maintained_until = maintained_until(&monitor, &rhythm, now).await?;
    // Whatever happens below, a heartbeat that came in meanwhile moved the deadline and goes first...
    let as_it_was =
        Monitor::query().filter(Monitor::id.eq(monitor.id) & Monitor::next_check_at.eq(monitor.next_check_at));
    let is_before = |ended_at: &Timestamp| monitor.run_started_at.is_none_or(|started_at| started_at < *ended_at);

    // A job cannot be expected to report during maintenance, so its silence only counts from the window's end. Its run
    // may have broken off as well.
    if let Some(ended_at) = maintained_until.filter(is_before) {
        let (next, excused) = rhythm.after_maintenance(&monitor, ended_at);

        if next.deadline > now {
            update!(as_it_was {
                expected_at: Some(next.expected_at),
                next_check_at: next.deadline,
                run_started_at: monitor.run_started_at.filter(|_| monitor.excused),
                excused,
            })
            .await?;

            return Ok(());
        }
    }

    let run_started_at = monitor.run_started_at;
    let next = rhythm.after_a_miss(monitor.expected_at, run_started_at, now);
    let missed = update!(as_it_was {
        expected_at: next.expected_at,
        next_check_at: next.deadline,
        run_started_at: None::<Timestamp>,
    })
    .await?;

    if missed == 1 {
        let cause = match run_started_at {
            Some(started_at) => format!("Started at {} but did not finish", rhythm.clock(started_at)),
            None => "No heartbeat received".into(),
        };

        monitors::record(monitor, Outcome::down(cause)).await?;
    }

    Ok(())
}

/// When maintenance over the monitor ended last. One that left its window, by losing a tag or because the window was
/// deleted, finds no window that says so. Its deadline does: the scheduler brings that forward during maintenance.
async fn maintained_until(monitor: &Monitor, rhythm: &Rhythm, now: Timestamp) -> laravel::Result<Option<Timestamp>> {
    let ended_at = maintenance::ended_within(monitor.id, 366.days()).await?;
    let was_held = rhythm
        .deadline_of(monitor)
        .is_some_and(|deadline| monitor.next_check_at < deadline);
    let has_left = was_held && ended_at.is_none_or(|ended_at| ended_at < monitor.next_check_at);

    Ok(if has_left { Some(now) } else { ended_at })
}

/// Gives every push monitor among these its full time from now on, for after a stretch in which nobody listened.
pub async fn wait_afresh(monitors: Vec<Monitor>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let expectations = monitors.iter().filter_map(|monitor| {
        let next = Rhythm::of(monitor)?.after(now);
        let is_afresh = monitor.next_check_at < next.deadline || monitor.run_started_at.is_some();

        is_afresh.then_some((monitor.id, next, None))
    });

    expect_all(expectations).await
}

/// Sets what is expected of many monitors, and since when their jobs run. Those that keep the same pace share a
/// statement, and most of them do.
pub async fn expect_all(
    expectations: impl IntoIterator<Item = (Uuid, Expectation, Option<Timestamp>)>,
) -> laravel::Result<()> {
    let mut alike: HashMap<(Timestamp, Timestamp, Option<Timestamp>), Vec<Uuid>> = HashMap::new();

    for (id, next, run_started_at) in expectations {
        alike
            .entry((next.expected_at, next.deadline, run_started_at))
            .or_default()
            .push(id);
    }

    for ((expected_at, deadline, run_started_at), ids) in alike {
        update!(Monitor::query().filter(Monitor::id.is_in(&ids)) {
            expected_at: Some(expected_at),
            next_check_at: deadline,
            run_started_at,
        })
        .await?;
    }

    Ok(())
}

async fn expect(monitor: &mut Monitor, next: Expectation) -> laravel::Result<()> {
    update!(monitor {
        expected_at: Some(next.expected_at),
        next_check_at: next.deadline,
        run_started_at: None::<Timestamp>,
        excused: false,
    })
    .await
}
