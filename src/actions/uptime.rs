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

/// The checks, failures and average response time of a bucket. A page that shows thousands of buckets sends these,
/// without names and with only the start of the first, so its data stays small.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Slice(i64, i64, Option<i64>);

impl From<&Bucket> for Slice {
    fn from(bucket: &Bucket) -> Self {
        Self(bucket.checks, bucket.failures, bucket.avg_response_ms)
    }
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

/// Which time of a check the figures are about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measure {
    /// How long the target took to answer.
    Response,
    /// How long the job behind a push monitor ran. Kept apart, so a long backup does not pass for a slow site.
    /// A run that failed says nothing about how long the job takes, so only the others count.
    Run,
}

/// The last `count` buckets of `bucket_seconds` each, for every given monitor.
pub async fn history(
    monitor_ids: &[Uuid],
    bucket_seconds: i64,
    count: i64,
) -> laravel::Result<HashMap<Uuid, Vec<Bucket>>> {
    history_of(Measure::Response, monitor_ids, bucket_seconds, count).await
}

/// The same buckets, with the times of this measure in them.
pub async fn history_of(
    measure: Measure,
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

    let of_runs = measure == Measure::Run;
    let rows = db::query!(
        "SELECT monitor_id,
                floor(extract(epoch from checked_at) / {bucket_seconds})::bigint AS bucket,
                count(*) AS checks,
                count(*) FILTER (WHERE NOT up) AS failures,
                avg(took_ms)::float8 AS avg_ms,
                min(took_ms)::bigint AS min_ms,
                max(took_ms)::bigint AS max_ms
         FROM (
             SELECT monitor_id, checked_at, up,
                    CASE WHEN NOT {of_runs} THEN response_time_ms WHEN up THEN run_ms END AS took_ms
             FROM check_results
             WHERE checked_at >= {since} AND monitor_id IN ({...monitor_ids})
         ) AS results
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
pub async fn timings(measure: Measure, monitor_id: Uuid, since: i64) -> laravel::Result<Timings> {
    let since = Timestamp::from_second(since)?;
    let of_runs = measure == Measure::Run;

    let rows = db::query!(
        "SELECT (percentile_cont(0.5) WITHIN GROUP (ORDER BY took_ms))::bigint AS p50_ms,
                (percentile_cont(0.95) WITHIN GROUP (ORDER BY took_ms))::bigint AS p95_ms,
                (percentile_cont(0.99) WITHIN GROUP (ORDER BY took_ms))::bigint AS p99_ms,
                avg(dns_ms)::bigint AS dns_ms,
                avg(connect_ms)::bigint AS connect_ms,
                avg(tls_ms)::bigint AS tls_ms,
                (avg(took_ms) FILTER (WHERE dns_ms IS NOT NULL))::bigint AS request_ms
         FROM (
             SELECT dns_ms, connect_ms, tls_ms,
                    CASE WHEN {of_runs} THEN run_ms ELSE response_time_ms END AS took_ms
             FROM check_results
             WHERE monitor_id = {monitor_id} AND checked_at >= {since} AND up
         ) AS results
         WHERE took_ms IS NOT NULL"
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

pub fn totals<'a>(buckets: impl IntoIterator<Item = &'a Bucket>) -> Totals {
    let buckets: Vec<&Bucket> = buckets.into_iter().collect();
    let checks: i64 = buckets.iter().map(|bucket| bucket.checks).sum();
    let failures: i64 = buckets.iter().map(|bucket| bucket.failures).sum();

    let timed: Vec<&Bucket> = buckets
        .into_iter()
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

/// A stretch in which a service was down, for whatever reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outage {
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

/// One UTC day of a service.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServiceDay {
    /// Unix seconds at which the day starts.
    pub starts_at: i64,
    /// How much of the day the service was measured; none of it before its incidents were first recorded.
    pub measured_seconds: i64,
    pub down_seconds: i64,
}

/// When each service was down since then, oldest first. A service is down during its own incidents and while an
/// incident elsewhere takes it down; where those overlap they are one outage.
pub async fn service_outages(ids: Vec<Uuid>, since: i64) -> laravel::Result<HashMap<Uuid, Vec<Outage>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let since = Timestamp::from_second(since)?;
    let incidents = Incident::query()
        .filter(
            Incident::service_id.is_in(ids.clone())
                & Incident::is_downtime()
                & (Incident::resolved_at.is_null() | Incident::resolved_at.gt(since)),
        )
        .get()
        .await?;
    let affected = AffectedService::query()
        .filter(
            AffectedService::service_id.is_in(ids)
                & AffectedService::status.eq(ServiceStatus::Down)
                & (AffectedService::ended_at.is_null() | AffectedService::ended_at.gt(since)),
        )
        .get()
        .await?;

    let mut outages: HashMap<Uuid, Vec<Outage>> = HashMap::new();

    for incident in &incidents {
        if let Some(id) = incident.service_id {
            outages.entry(id).or_default().push(Outage {
                started_at: incident.started_at,
                ended_at: incident.resolved_at,
            });
        }
    }
    for row in &affected {
        outages.entry(row.service_id).or_default().push(Outage {
            started_at: row.started_at,
            ended_at: row.ended_at,
        });
    }

    Ok(outages.into_iter().map(|(id, outages)| (id, merged(outages))).collect())
}

/// These outages with the ones that touch each other joined, oldest first.
pub fn merged(mut outages: Vec<Outage>) -> Vec<Outage> {
    outages.sort_by_key(|outage| outage.started_at);

    let mut merged: Vec<Outage> = Vec::new();

    for outage in outages {
        match merged.last_mut() {
            Some(last) if last.ended_at.is_none_or(|ended_at| outage.started_at <= ended_at) => {
                last.ended_at = last.ended_at.zip(outage.ended_at).map(|(a, b)| a.max(b));
            }
            _ => merged.push(outage),
        }
    }

    merged
}

/// How many seconds of these merged outages fall between two moments, both Unix times that are not in the future.
fn down_between(outages: &[Outage], from: i64, until: i64) -> i64 {
    outages
        .iter()
        .map(|outage| {
            let ended_at = outage.ended_at.map_or(until, |at| at.as_second().min(until));

            (ended_at - outage.started_at.as_second().max(from)).max(0)
        })
        .sum()
}

/// The share of the last `days` days that each service was not down, from 0 to 1, measured from when its incidents
/// were first recorded.
pub async fn of_services(services: &[&Service], days: i64) -> laravel::Result<HashMap<Uuid, f64>> {
    let now = laravel::now().timestamp().as_second();
    let since = now - days * DAY;
    let outages = service_outages(services.iter().map(|service| service.id).collect(), since).await?;

    Ok(services
        .iter()
        .map(|service| {
            let since = since.max(service.measured_since.as_second());
            let observed = (now - since).max(1);
            let down = outages
                .get(&service.id)
                .map_or(0, |outages| down_between(outages, since, now));

            (service.id, 1.0 - down.min(observed) as f64 / observed as f64)
        })
        .collect())
}

/// The last `days` UTC days of every given service, with today up to now.
pub async fn daily_service_history(
    services: &[&Service],
    days: i64,
) -> laravel::Result<HashMap<Uuid, Vec<ServiceDay>>> {
    let now = laravel::now().timestamp().as_second();
    let oldest = (now.div_euclid(DAY) - days + 1) * DAY;
    let outages = service_outages(services.iter().map(|service| service.id).collect(), oldest).await?;

    Ok(services
        .iter()
        .map(|service| {
            let outages = outages.get(&service.id).map_or(&[][..], Vec::as_slice);
            let history = (0..days)
                .map(|day| {
                    let starts_at = oldest + day * DAY;
                    let from = starts_at.max(service.measured_since.as_second());
                    let until = (starts_at + DAY).min(now);

                    ServiceDay {
                        starts_at,
                        measured_seconds: (until - from).max(0),
                        down_seconds: down_between(outages, from, until),
                    }
                })
                .collect();

            (service.id, history)
        })
        .collect())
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

    Some(share_since(
        monitor.created_at,
        buckets.first()?.starts_at,
        down_seconds,
    ))
}

/// The share of the time since `since`, a Unix time, that a monitor created then was not down, from 0 to 1.
pub fn share_since(created_at: Timestamp, since: i64, down_seconds: i64) -> f64 {
    let since = since.max(created_at.as_second());
    let observed = (laravel::now().timestamp().as_second() - since).max(1);

    1.0 - down_seconds.min(observed) as f64 / observed as f64
}

/// The mean uptime since `since`, a Unix time, of the monitors that were checked since then.
pub async fn average(monitors: &[Monitor], since: i64) -> laravel::Result<Option<f64>> {
    let checked: Vec<&Monitor> = monitors
        .iter()
        .filter(|monitor| monitor.last_checked_at.is_some_and(|at| at.as_second() >= since))
        .collect();
    let ids: Vec<Uuid> = checked.iter().map(|monitor| monitor.id).collect();
    let downtime = downtime(&ids, since).await?;

    let shares: f64 = checked
        .iter()
        .map(|monitor| {
            let down_seconds = downtime.get(&monitor.id).copied().unwrap_or(0);

            share_since(monitor.created_at, since, down_seconds)
        })
        .sum();

    Ok((!checked.is_empty()).then_some(shares / checked.len() as f64))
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

/// Buckets without a single check, from the bucket with this number on.
pub fn empty(oldest: i64, count: i64, bucket_seconds: i64) -> Vec<Bucket> {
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
