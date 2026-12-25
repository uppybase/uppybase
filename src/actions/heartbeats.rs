//! Push monitors: what a job reports about itself, and when its silence counts as a failure.

use laravel::cache;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::actions::probes::Outcome;
use crate::actions::{maintenance, monitors};
use crate::models::{Monitor, Probe, PushProbe};

/// The longest interval a push monitor may have, enough for a monthly job.
pub const LONGEST_INTERVAL: i32 = 31 * 24 * 60 * 60;
/// How long a job may be late, in seconds.
pub const GRACE: std::ops::RangeInclusive<i32> = 60..=24 * 60 * 60;
/// How long a job may take, in seconds.
pub const MAX_RUN: std::ops::RangeInclusive<i32> = 60..=7 * 24 * 60 * 60;

/// How often a job is expected to report, and how late it may be.
pub struct Rhythm {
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
        self.expecting(moment.plus(self.interval_seconds.seconds()))
    }

    /// What to expect once a deadline was missed. Counting from the missed moment keeps a job on its rhythm, unless
    /// nothing was looked at for so long that the next one is behind us too.
    fn after_a_miss(&self, missed: Option<Timestamp>, now: Timestamp) -> Expectation {
        missed
            .map(|missed| self.after(missed))
            .filter(|next| next.deadline > now)
            .unwrap_or_else(|| self.after(now))
    }

    fn expecting(&self, expected_at: Timestamp) -> Expectation {
        Expectation {
            expected_at,
            deadline: expected_at.plus(self.grace_seconds.seconds()),
        }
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

    None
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

    if maintenance::current().await?.covers(monitor.id) {
        return Ok(());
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

    expect(&mut monitor, rhythm.after(now)).await?;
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
pub async fn check(mut monitor: Monitor) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let Some(rhythm) = Rhythm::of(&monitor).filter(|_| monitor.next_check_at <= now) else {
        return Ok(());
    };
    let maintained_until = maintenance::ended_within(monitor.id, 366.days()).await?;
    // Of a run that began before the maintenance was over, the end may have gone unheard.
    let run_started_at = monitor
        .run_started_at
        .filter(|started_at| maintained_until.is_none_or(|ended_at| *started_at >= ended_at));

    // A job cannot be expected to report during maintenance either, so its silence only counts from the window's end.
    if let Some(ended_at) = maintained_until.filter(|_| run_started_at.is_none()) {
        let next = rhythm.after(ended_at);

        if next.deadline > now {
            return expect(&mut monitor, next).await;
        }
    }

    let next = rhythm.after_a_miss(run_started_at.or(monitor.expected_at), now);
    // A heartbeat that came in meanwhile moved the deadline, and then nothing was missed...
    let missed = update!(Monitor::query().filter(
        Monitor::id.eq(monitor.id) & Monitor::next_check_at.eq(monitor.next_check_at)
    ) {
        expected_at: next.expected_at,
        next_check_at: next.deadline,
        run_started_at: None::<Timestamp>,
    })
    .await?;

    if missed == 1 {
        let cause = match run_started_at {
            Some(started_at) => format!("Started at {} UTC but did not finish", started_at.strftime("%H:%M")),
            None => "No heartbeat received".into(),
        };

        monitors::record(monitor, Outcome::down(cause)).await?;
    }

    Ok(())
}

/// Gives every push monitor among these its full time from now on, for after a stretch in which nobody listened.
pub async fn wait_afresh(monitors: Vec<Monitor>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();

    for mut monitor in monitors {
        let Some(rhythm) = Rhythm::of(&monitor) else {
            continue;
        };
        let next = rhythm.after(now);

        if monitor.next_check_at < next.deadline || monitor.run_started_at.is_some() {
            expect(&mut monitor, next).await?;
        }
    }

    Ok(())
}

/// Whether this scheduler run is the one to have the missed deadline looked at. The deadline itself stays until that
/// has happened, so a heartbeat that arrives first still counts; a job that got lost is sent again after a while.
pub async fn claim(monitor: &Monitor) -> laravel::Result<bool> {
    let key = format!("heartbeat-due:{}:{}", monitor.id, monitor.next_check_at);

    cache::add(&key, true, 5.minutes()).await
}

async fn expect(monitor: &mut Monitor, next: Expectation) -> laravel::Result<()> {
    update!(monitor {
        expected_at: Some(next.expected_at),
        next_check_at: next.deadline,
        run_started_at: None::<Timestamp>,
    })
    .await
}
