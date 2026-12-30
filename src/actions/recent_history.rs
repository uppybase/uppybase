use std::collections::HashMap;
use std::sync::Arc;

use laravel::container::singleton;
use laravel::str::Uuid;
use laravel::task;
use tokio::sync::Mutex;

use crate::actions::uptime::{self, Bucket};
use crate::models::Monitor;

pub const BUCKET_SECONDS: i64 = 30 * 60;
const BUCKETS: i64 = 48;
/// How long a reading is served before the half-hour in progress is read again.
const FRESH_SECONDS: i64 = 30;
/// A check is written just after the moment it carries, so a half-hour is final only a little after it ends.
const SETTLE_SECONDS: i64 = 60;
/// How long finished half-hours are trusted. They don't change, unless the database is replaced by a move.
const TRUST_SECONDS: i64 = 6 * 60 * 60;

/// Every monitor's buckets, oldest first.
pub type History = HashMap<Uuid, Vec<Bucket>>;

/// The last day of every monitor in half-hours, shared by everyone with the overview or the dashboard open.
/// Aggregating a day of raw results takes seconds with thousands of monitors, so only the half-hours that can
/// still change are read again.
#[derive(Default)]
pub struct RecentHistory {
    // Held while reading, so pages that ask at the same time wait for one query instead of each running it...
    reading: Mutex<Option<Reading>>,
}

struct Reading {
    history: Arc<History>,
    read_at: i64,
    /// When the whole day was last read.
    trusted_since: i64,
    /// The half-hours that start before this moment are final.
    final_until: i64,
}

#[singleton]
async fn recent_history() -> laravel::Result<RecentHistory> {
    Ok(RecentHistory::default())
}

/// The last day of every monitor, at most half a minute old.
pub async fn all() -> laravel::Result<Arc<History>> {
    let recent = laravel::resolve::<RecentHistory>().await?;

    // On a task of its own, so a first reading that outlasts its request is finished for the next one...
    task::spawn(async move { recent.get().await }).await?
}

/// When the last day begins, as a Unix time.
pub fn starts_at() -> i64 {
    (laravel::now().timestamp().as_second().div_euclid(BUCKET_SECONDS) - BUCKETS + 1) * BUCKET_SECONDS
}

impl RecentHistory {
    async fn get(&self) -> laravel::Result<Arc<History>> {
        let mut reading = self.reading.lock().await;
        let now = laravel::now().timestamp().as_second();
        let starts_at = starts_at();

        if let Some(reading) = &*reading
            && (0..FRESH_SECONDS).contains(&(now - reading.read_at))
        {
            return Ok(reading.history.clone());
        }

        let previous = reading
            .as_ref()
            .filter(|reading| (0..TRUST_SECONDS).contains(&(now - reading.trusted_since)));
        let read_from = previous.map_or(starts_at, |previous| previous.final_until.max(starts_at));

        let ids = Monitor::query().pluck(Monitor::id).await?;
        let count = (now - read_from).div_euclid(BUCKET_SECONDS) + 1;
        let mut history = uptime::history(&ids, BUCKET_SECONDS, count).await?;

        if let Some(previous) = previous {
            for (id, buckets) in &mut history {
                let known = previous.history.get(id).into_iter().flatten();
                let mut day = uptime::empty(starts_at / BUCKET_SECONDS, BUCKETS - count, BUCKET_SECONDS);

                for bucket in known.filter(|bucket| (starts_at..read_from).contains(&bucket.starts_at)) {
                    day[((bucket.starts_at - starts_at) / BUCKET_SECONDS) as usize] = bucket.clone();
                }

                day.append(buckets);
                *buckets = day;
            }
        }

        let history = Arc::new(history);
        let trusted_since = previous.map_or(now, |previous| previous.trusted_since);
        *reading = Some(Reading {
            history: history.clone(),
            read_at: now,
            trusted_since,
            final_until: (now - SETTLE_SECONDS).div_euclid(BUCKET_SECONDS) * BUCKET_SECONDS,
        });

        Ok(history)
    }
}
