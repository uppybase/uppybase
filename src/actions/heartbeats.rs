//! Push monitors: what a job reports about itself, and when its silence counts as a failure.

use laravel::cache;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::actions::probes::Outcome;
use crate::actions::{maintenance, monitors};
use crate::models::{Monitor, Probe, PushProbe};

/// The longest interval a push monitor may have, enough for a monthly job.
pub const LONGEST_INTERVAL: i32 = 31 * 24 * 60 * 60;
/// How long a job may be late, in seconds.
pub const GRACE: std::ops::RangeInclusive<i32> = 60..=24 * 60 * 60;

/// How often a job is expected to report, and how late it may be.
pub struct Rhythm {
    interval_seconds: i32,
    grace_seconds: i32,
}

/// The next moment a job should report, and the deadline after which its silence counts as a failure.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Expectation {
    pub expected_at: Timestamp,
    pub deadline: Timestamp,
}

impl Rhythm {
    pub fn new(push: &PushProbe, interval_seconds: i32, timeout_seconds: i32) -> Self {
        Self {
            interval_seconds,
            // Monitors from before the grace period was a setting of its own used the timeout for it.
            grace_seconds: push.grace_seconds.unwrap_or(timeout_seconds),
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

    None
}

/// Records that the job reported in.
pub async fn record(mut monitor: Monitor) -> laravel::Result<()> {
    let Some(rhythm) = Rhythm::of(&monitor) else {
        return Ok(());
    };

    if maintenance::current().await?.covers(monitor.id) {
        return Ok(());
    }

    expect(&mut monitor, rhythm.after(laravel::now().timestamp())).await?;
    monitors::record(monitor, Outcome::up(None, None)).await?;

    Ok(())
}

/// Records a failure when the deadline passed in silence. Anything else that asks for a check, such as the button on
/// the monitor's page, finds a push monitor that is still within its time and leaves it alone.
pub async fn check(mut monitor: Monitor) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let Some(rhythm) = Rhythm::of(&monitor).filter(|_| monitor.next_check_at <= now) else {
        return Ok(());
    };

    if wait_out_maintenance(&mut monitor, &rhythm).await? {
        return Ok(());
    }

    let next = rhythm.after_a_miss(monitor.expected_at, now);
    // A heartbeat that came in meanwhile moved the deadline, and then nothing was missed...
    let missed = update!(Monitor::query().filter(
        Monitor::id.eq(monitor.id) & Monitor::next_check_at.eq(monitor.next_check_at)
    ) {
        expected_at: next.expected_at,
        next_check_at: next.deadline,
    })
    .await?;

    if missed == 1 {
        monitors::record(monitor, Outcome::down("No heartbeat received")).await?;
    }

    Ok(())
}

/// A job cannot be expected to report during maintenance, so its silence only counts from the window's end.
/// Returns whether the deadline moved.
async fn wait_out_maintenance(monitor: &mut Monitor, rhythm: &Rhythm) -> laravel::Result<bool> {
    let now = laravel::now().timestamp();
    let Some(ended_at) = maintenance::ended_within(monitor.id, 366.days()).await? else {
        return Ok(false);
    };
    let next = rhythm.after(ended_at);

    if next.deadline <= now {
        return Ok(false);
    }

    expect(monitor, next).await?;

    Ok(true)
}

/// Gives every push monitor among these its full time from now on, for after a stretch in which nobody listened.
pub async fn wait_afresh(monitors: Vec<Monitor>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();

    for mut monitor in monitors {
        let Some(rhythm) = Rhythm::of(&monitor) else {
            continue;
        };
        let next = rhythm.after(now);

        if monitor.next_check_at < next.deadline {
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
    })
    .await
}
