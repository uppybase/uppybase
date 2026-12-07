# 0010. New monitors retry before alerting, and the host check fails open

- Status: Accepted
- Date: 2026-12-04

## Context

Two things went wrong for people adding monitors. One failed check marked a monitor down, so a single network hiccup sent an alert. And a mistyped address was only discovered when the first check failed.

An alert that turns out to be nothing teaches people to ignore alerts, which is the worst outcome for a monitoring tool. A form that refuses a valid monitor is not far behind.

## Decision

- **Retries by default.** A new monitor starts with two retries, fifteen seconds apart: the form is filled in that way, and the REST API uses the same values when `retries` is left out. A monitor is marked down, and its incident opened, only when the retries are used up.
- **Host check on save.** Saving a monitor in the dashboard looks its host up and rejects a name that DNS says does not exist. Only that answer counts: a lookup that times out or fails in any other way lets the monitor through. A monitor that already points at the host stays editable. `VERIFY_MONITOR_HOSTS=false` turns the lookup off.

## Consequences

- With the defaults, an outage is reported about half a minute later than it could be. Someone who wants the alert at the first failure sets the retries to zero.
- A blip that recovers within the retries shows in the bars and the check counts but is no incident and costs no uptime; see [0001](0001-uptime-is-time-outside-incidents.md).
- The API reads a missing `retries` as two on an update as well, since `PUT` replaces a monitor's settings. A client that wants none must send `0`.
- In the API the fifteen seconds come with the default retries only. With `retries` given and no `retry_interval_seconds`, a retry waits the normal interval.
- An imported monitor carries the value in its file.
- A host that is merely unreachable, or that only exists on an internal resolver the app cannot see, can still be saved, at the cost of not catching every typo.
- Saving a monitor makes a DNS lookup, so it can take a moment longer.
