//! When a job that runs on a cron schedule should report in.

use cronexpr::{Crontab, parse_crontab};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;

use crate::models::CronSchedule;

impl CronSchedule {
    /// The first moment after this one at which the schedule calls for a run.
    ///
    /// When the clocks change this does what cron does. A schedule that names the time of day runs once a day: a time
    /// that is skipped comes at the change itself, and one that comes twice counts the first time. A schedule that
    /// repeats through the day, with `*` in front of its minutes or hours, follows the clock as it really goes.
    pub fn next(&self, after: Timestamp) -> Option<Timestamp> {
        let zone = TimeZone::get(&self.timezone).ok()?;

        if self.repeats_through_the_day() {
            return Some(self.crontab(&self.timezone)?.find_next(after).ok()?.timestamp());
        }

        // Reading the schedule in UTC finds the times on a clock that never changes, which are then looked up in the zone.
        let on_the_wall = self.crontab("UTC")?;
        let mut wall = TimeZone::UTC.to_timestamp(zone.to_datetime(after)).ok()?;

        loop {
            wall = on_the_wall.find_next(wall).ok()?.timestamp();
            let moment = moment_at(&zone, wall)?;

            if moment > after {
                return Some(moment);
            }
        }
    }

    /// The next moments the schedule calls for, after this one.
    pub fn upcoming(&self, after: Timestamp, count: usize) -> Vec<Timestamp> {
        std::iter::successors(self.next(after), |moment| self.next(*moment))
            .take(count)
            .collect()
    }

    /// Why the schedule cannot be used.
    pub fn problem(&self) -> Option<&'static str> {
        if TimeZone::get(&self.timezone).is_err() {
            return Some("The time zone of the schedule must be a name such as Europe/Amsterdam.");
        }

        if self.crontab("UTC").is_none() {
            return Some("The schedule must be a cron expression of five fields, such as 0 3 * * *.");
        }

        if self.next(laravel::now().timestamp()).is_none() {
            return Some("The schedule names a moment that never comes.");
        }

        None
    }

    fn repeats_through_the_day(&self) -> bool {
        self.expression
            .split_ascii_whitespace()
            .take(2)
            .any(|field| field.starts_with('*'))
    }

    fn crontab(&self, zone: &str) -> Option<Crontab> {
        // The parser takes the zone as a sixth field, so a sixth field here would pass for one.
        if self.expression.split_ascii_whitespace().count() != 5 {
            return None;
        }

        parse_crontab(&format!("{} {zone}", self.expression)).ok()
    }
}

/// The moment a clock in this zone first shows what a clock in UTC shows at `wall`, or, when it skips that time, the
/// moment it does so.
fn moment_at(zone: &TimeZone, wall: Timestamp) -> Option<Timestamp> {
    let time = TimeZone::UTC.to_datetime(wall);
    let ambiguous = zone.to_ambiguous_timestamp(time);
    let is_skipped = matches!(ambiguous.offset(), laravel::time::tz::AmbiguousOffset::Gap { .. });
    let moment = ambiguous.compatible().ok()?;

    if is_skipped {
        return zone
            .preceding(moment.plus(1.seconds()))
            .next()
            .map(|change| change.timestamp());
    }

    Some(moment)
}
