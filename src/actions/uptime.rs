use std::collections::HashMap;

use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::ToSpan;
use serde::{Deserialize, Serialize};

use crate::models::{AffectedService, Incident, Monitor, Service, ServiceStatus};

const DAY: i64 = 24 * 60 * 60;

/// One slice of a monitor's history, aligned to the clock so polling never shifts the bars.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bucket {
    /// Unix seconds at which the bucket starts.
    pub starts_at: i64,
    pub checks: i64,
    pub failures: i64,
    pub avg_response_ms: Option<i64>,
    pub min_response_ms: Option<i64>,
    pub max_response_ms: Option<i64>,
}

#[derive(db::FromRow)]
struct BucketRow {
    monitor_id: Uuid,
    bucket: i64,
    checks: i64,
    failures: i64,
    avg_ms: Option<f64>,
    min_ms: Option<i64>,
    max_ms: Option<i64>,
}

/// The last `count` buckets of `bucket_seconds` each, for every given monitor.
pub async fn history(
    monitor_ids: &[Uuid],
    bucket_seconds: i64,
    count: i64,
) -> laravel::Result<HashMap<Uuid, Vec<Bucket>>> {
    let newest = laravel::now().timestamp().as_second().div_euclid(bucket_seconds);
    let oldest = newest - count + 1;
    let since = Timestamp::from_second(oldest * bucket_seconds)?;

    if monitor_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = db::query!(
        "SELECT monitor_id,
                floor(extract(epoch from checked_at) / {bucket_seconds})::bigint AS bucket,
                count(*) AS checks,
                count(*) FILTER (WHERE NOT up) AS failures,
                avg(response_time_ms)::float8 AS avg_ms,
                min(response_time_ms)::bigint AS min_ms,
                max(response_time_ms)::bigint AS max_ms
         FROM check_results
         WHERE checked_at >= {since} AND monitor_id IN ({...monitor_ids})
         GROUP BY 1, 2"
    )
    .select_as::<BucketRow>()
    .await?;

    Ok(into_history(monitor_ids, rows, oldest, count, bucket_seconds))
}

/// The last `days` UTC days for every given monitor. Finished days come from their rollups, which outlive
/// pruned raw results; today is still filling up, so it is aggregated from raw results like `history` does.
pub async fn daily_history(monitor_ids: &[Uuid], days: i64) -> laravel::Result<HashMap<Uuid, Vec<Bucket>>> {
    let now = laravel::now();
    let today = now.timestamp().as_second().div_euclid(DAY);
    let oldest = today - days + 1;
    let today_starts_at = Timestamp::from_second(today * DAY)?;
    let today_date = now.date();
    let first_day = today_date.checked_sub((days - 1).days())?;

    if monitor_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = db::query!(
        "SELECT monitor_id,
                (day - DATE '1970-01-01')::bigint AS bucket,
                checks,
                failures,
                response_sum_ms::float8 / nullif(response_count, 0) AS avg_ms,
                min_response_ms::bigint AS min_ms,
                max_response_ms::bigint AS max_ms
         FROM check_rollups
         WHERE monitor_id IN ({...monitor_ids}) AND day >= {first_day} AND day < {today_date}
         UNION ALL
         SELECT monitor_id,
                floor(extract(epoch from checked_at) / {DAY})::bigint AS bucket,
                count(*) AS checks,
                count(*) FILTER (WHERE NOT up) AS failures,
                avg(response_time_ms)::float8 AS avg_ms,
                min(response_time_ms)::bigint AS min_ms,
                max(response_time_ms)::bigint AS max_ms
         FROM check_results
         WHERE checked_at >= {today_starts_at} AND monitor_id IN ({...monitor_ids})
         GROUP BY 1, 2"
    )
    .select_as::<BucketRow>()
    .await?;

    Ok(into_history(monitor_ids, rows, oldest, days, DAY))
}

/// How a monitor's passing checks were spread, and where their time went.
#[derive(Clone, Debug, Default, Serialize, db::FromRow)]
pub struct Timings {
    pub p50_ms: Option<i64>,
    pub p95_ms: Option<i64>,
    pub p99_ms: Option<i64>,
    /// Averages of the connection steps, over the checks that measured them.
    pub dns_ms: Option<i64>,
    pub connect_ms: Option<i64>,
    pub tls_ms: Option<i64>,
    /// The average request of those same checks, so the steps and the request compare like for like.
    pub request_ms: Option<i64>,
}

/// The timings of every passing check since the given Unix second.
pub async fn timings(monitor_id: Uuid, since: i64) -> laravel::Result<Timings> {
    let since = Timestamp::from_second(since)?;

    let rows = db::query!(
        "SELECT (percentile_cont(0.5) WITHIN GROUP (ORDER BY response_time_ms))::bigint AS p50_ms,
                (percentile_cont(0.95) WITHIN GROUP (ORDER BY response_time_ms))::bigint AS p95_ms,
                (percentile_cont(0.99) WITHIN GROUP (ORDER BY response_time_ms))::bigint AS p99_ms,
                avg(dns_ms)::bigint AS dns_ms,
                avg(connect_ms)::bigint AS connect_ms,
                avg(tls_ms)::bigint AS tls_ms,
                (avg(response_time_ms) FILTER (WHERE dns_ms IS NOT NULL))::bigint AS request_ms
         FROM check_results
         WHERE monitor_id = {monitor_id} AND checked_at >= {since} AND up AND response_time_ms IS NOT NULL"
    )
    .select_as::<Timings>()
    .await?;

    Ok(rows.into_iter().next().unwrap_or_default())
}

/// What a run of buckets adds up to.
pub struct Totals {
    pub checks: i64,
    pub failures: i64,
    /// The average response time of the passing checks.
    pub avg_response_ms: Option<i64>,
}

pub fn totals(buckets: &[Bucket]) -> Totals {
    let checks: i64 = buckets.iter().map(|bucket| bucket.checks).sum();
    let failures: i64 = buckets.iter().map(|bucket| bucket.failures).sum();

    let timed: Vec<&Bucket> = buckets
        .iter()
        .filter(|bucket| bucket.avg_response_ms.is_some())
        .collect();
    let timed_checks: i64 = timed.iter().map(|bucket| bucket.checks - bucket.failures).sum();
    let total_ms: i64 = timed
        .iter()
        .map(|bucket| bucket.avg_response_ms.unwrap_or(0) * (bucket.checks - bucket.failures))
        .sum();

    Totals {
        checks,
        failures,
        avg_response_ms: (timed_checks > 0).then(|| total_ms / timed_checks),
    }
}

/// Seconds each monitor spent down since `since`, a Unix time, counted from its incidents.
///
/// An incident opens once the retries are used up, so a failed check that recovers in time is not downtime.
pub async fn downtime(monitor_ids: &[Uuid], since: i64) -> laravel::Result<HashMap<Uuid, i64>> {
    if monitor_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let now = laravel::now().timestamp().as_second();
    let incidents = Incident::query()
        .filter(
            Incident::monitor_id.is_in(monitor_ids.to_vec())
                & (Incident::resolved_at.is_null() | Incident::resolved_at.gt(Timestamp::from_second(since)?)),
        )
        .get()
        .await?;

    let mut downtime: HashMap<Uuid, i64> = HashMap::new();

    for incident in incidents {
        let Some(monitor_id) = incident.monitor_id else {
            continue;
        };
        let started_at = incident.started_at.as_second().max(since);
        let ended_at = incident.resolved_at.map_or(now, |resolved_at| resolved_at.as_second());

        *downtime.entry(monitor_id).or_default() += (ended_at - started_at).max(0);
    }

    Ok(downtime)
}

/// Downtime of one monitor over the time its buckets cover.
pub async fn downtime_of(monitor: &Monitor, buckets: &[Bucket]) -> laravel::Result<i64> {
    let Some(first) = buckets.first() else {
        return Ok(0);
    };

    Ok(downtime(&[monitor.id], first.starts_at)
        .await?
        .remove(&monitor.id)
        .unwrap_or(0))
}

/// The share of the last `days` days that each service was not down, from 0 to 1. A service is down during its own
/// incidents and while an incident elsewhere takes it down; time covered by both counts once. It is measured from
/// when its incidents were first recorded.
pub async fn of_services(services: &[Service], days: i64) -> laravel::Result<HashMap<Uuid, f64>> {
    if services.is_empty() {
        return Ok(HashMap::new());
    }

    let now = laravel::now().timestamp().as_second();
    let since = now - days * DAY;
    let since_at = Timestamp::from_second(since)?;
    let ids: Vec<Uuid> = services.iter().map(|service| service.id).collect();

    let incidents = Incident::query()
        .filter(
            Incident::service_id.is_in(ids.clone())
                & (Incident::resolved_at.is_null() | Incident::resolved_at.gt(since_at)),
        )
        .get()
        .await?;
    let affected = AffectedService::query()
        .filter(
            AffectedService::service_id.is_in(ids)
                & AffectedService::status.eq(ServiceStatus::Down)
                & (AffectedService::ended_at.is_null() | AffectedService::ended_at.gt(since_at)),
        )
        .get()
        .await?;

    let mut stretches: HashMap<Uuid, Vec<(i64, i64)>> = HashMap::new();
    let ends = |at: Option<Timestamp>| at.map_or(now, |at| at.as_second());

    for incident in &incidents {
        if let Some(id) = incident.service_id {
            let stretch = (incident.started_at.as_second(), ends(incident.resolved_at));
            stretches.entry(id).or_default().push(stretch);
        }
    }
    for row in &affected {
        let stretch = (row.started_at.as_second(), ends(row.ended_at));
        stretches.entry(row.service_id).or_default().push(stretch);
    }

    Ok(services
        .iter()
        .map(|service| {
            let since = since.max(service.measured_since.as_second());
            let observed = (now - since).max(1);
            let down = covered(stretches.remove(&service.id).unwrap_or_default(), since);

            (service.id, 1.0 - down.min(observed) as f64 / observed as f64)
        })
        .collect())
}

/// How many seconds from `since` on fall within any of these stretches, given as start and end.
pub fn covered(mut stretches: Vec<(i64, i64)>, since: i64) -> i64 {
    stretches.sort_unstable();

    let mut seconds = 0;
    let mut reached = since;

    for (started_at, ended_at) in stretches {
        seconds += (ended_at - started_at.max(reached)).max(0);
        reached = reached.max(ended_at);
    }

    seconds
}

/// When the buckets of a history begin, as a Unix time. Every monitor's buckets cover the same stretch.
pub fn starts_at(history: &HashMap<Uuid, Vec<Bucket>>) -> i64 {
    history
        .values()
        .find_map(|buckets| buckets.first())
        .map_or(0, |bucket| bucket.starts_at)
}

/// The share of the buckets' time that a monitor was not down, from 0 to 1, or `None` without checks.
///
/// A monitor younger than the buckets is measured from its creation, so the time before it existed
/// does not count as uptime.
pub fn share(monitor: &Monitor, buckets: &[Bucket], down_seconds: i64) -> Option<f64> {
    if buckets.iter().all(|bucket| bucket.checks == 0) {
        return None;
    }

    let since = buckets.first()?.starts_at.max(monitor.created_at.as_second());
    let observed = (laravel::now().timestamp().as_second() - since).max(1);

    Some(1.0 - down_seconds.min(observed) as f64 / observed as f64)
}

fn into_history(
    monitor_ids: &[Uuid],
    rows: Vec<BucketRow>,
    oldest: i64,
    count: i64,
    bucket_seconds: i64,
) -> HashMap<Uuid, Vec<Bucket>> {
    let mut history: HashMap<Uuid, Vec<Bucket>> = monitor_ids
        .iter()
        .map(|id| (*id, empty(oldest, count, bucket_seconds)))
        .collect();

    for row in rows {
        let slot = usize::try_from(row.bucket - oldest).ok();

        if let Some(bucket) = history
            .get_mut(&row.monitor_id)
            .and_then(|buckets| buckets.get_mut(slot?))
        {
            bucket.checks = row.checks;
            bucket.failures = row.failures;
            bucket.avg_response_ms = row.avg_ms.map(|ms| ms.round() as i64);
            bucket.min_response_ms = row.min_ms;
            bucket.max_response_ms = row.max_ms;
        }
    }

    history
}

fn empty(oldest: i64, count: i64, bucket_seconds: i64) -> Vec<Bucket> {
    (oldest..oldest + count)
        .map(|index| Bucket {
            starts_at: index * bucket_seconds,
            checks: 0,
            failures: 0,
            avg_response_ms: None,
            min_response_ms: None,
            max_response_ms: None,
        })
        .collect()
}
