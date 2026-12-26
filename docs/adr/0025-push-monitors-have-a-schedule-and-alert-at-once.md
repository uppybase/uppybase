# 0025. A push monitor has a schedule and a grace period, and alerts at the first failure

- Status: Accepted
- Date: 2026-12-25

## Context

A push monitor took over the settings of the monitors that check something themselves. New monitors retry twice before they alert ([0010](0010-lenient-defaults-for-new-monitors.md)), and so did a push monitor, without its form saying so. For a check, a retry follows seconds later. For a job, the next chance is its next run, so a daily backup that did not run raised the alarm on the third day.

There was also no way to say that a job runs at three at night rather than every 24 hours, that it may be an hour late, or that it ran and failed. Silence was the only signal of trouble.

## Decision

- **An expected moment and a grace period.** A push monitor expects its job at a moment and allows it to be late. The moment is one interval after the last report, or follows from a cron expression with a time zone. When it passes with the grace period, that is a failure.
- **The first failure alerts.** `retries` is 0 for a push monitor, in the form as "Alert after 1 failure in a row". Someone may choose more. Monitors that existed were set to 0 when this came in. The two retries of 0010 stay for every other kind.
- **A job may say how it ended.** `/start`, `/fail` and an exit code after the push URL, and the `status`, `msg` and `ping` of Uptime Kuma. A reported failure counts like silence and at once. A run that began must end within its maximum run time, or else within the grace period.
- **A changing clock does not cause a false alarm.** A schedule that names the time of day expects one run a day: at the change when the time is skipped, and the first time when it comes twice. A schedule that repeats through the day follows the clock as it really goes.
- **What a job printed is for admins.** The last 10 kB are kept with the check, for as long as the check is. They are never in an alert, on a status page or in the log, and the API gives them only to a key that may write.

## Consequences

- A missed job is noticed one grace period after it was due. Someone whose job fails now and then without harm raises the number of failures.
- In the API, `retries` left out is read as 0 for a push monitor and as two for every other kind.
- `expected_at` and `next_check_at` are two things for a push monitor: when the job is due, and when silence becomes a failure. Anything that moves one must move the other, so both are only set through `heartbeats::Rhythm`.
- The schedule is part of the encrypted probe and cannot be queried; what the scheduler needs is in `next_check_at`.
- A job on a clock that runs ahead reports just before its time. That counts for the run it is early for, up to the grace period and never more than half the time to the run after it.
- Anyone who shows `check_results.response` somewhere new must check who is looking, as it may hold what a script printed. It is stored as plain text, like the response of a failed HTTP check, so a job should not print secrets.
- What a job sends in `msg` does reach alerts and incidents: it is a message meant for people, not output.

## Alternatives considered

- **Keep the retries and say so in the form.** The honest version of the old behavior still finds a missing daily backup two days late.
- **Schedules in UTC only.** Simple and without clock changes, but the crontab of most servers is not in UTC, and every job would seem an hour off for half the year.
- **Expect a skipped or repeated time exactly as a cron library computes it.** Libraries differ from cron itself here, and the difference is an alert in the middle of the night, twice a year.
