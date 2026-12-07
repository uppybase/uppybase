# 0001. Uptime is the time outside incidents

- Status: Accepted
- Date: 2026-12-04

## Context

Uptime was first the share of checks that passed. A single failed check that recovered on a retry already lowered the figure, even though the monitor was never marked down and nobody was alerted. The percentage then disagreed with the incidents list next to it.

## Decision

Uptime is the share of time a monitor was not down. Downtime runs from the check that marked the monitor down, which is when its incident opens after the retries are used up, to its recovery. The figure is computed from incidents in `src/actions/uptime.rs`, not from check counts.

A monitor younger than the period is measured from its creation, so the time before it existed does not count as uptime.

## Consequences

- The uptime percentage, the incidents and the alerts tell the same story.
- A failed check that recovers within its retries costs no uptime. The bars and the check counts still show every failed check, so it stays visible.
- Uptime depends on incidents being opened and closed correctly. A change to when an incident opens or resolves changes every uptime figure.
- Uptime cannot be derived from the daily rollups alone, which count checks and failures.

## Alternatives considered

- **Share of passing checks.** Simple and computable from rollups, but it punishes blips that never became an outage and depends on the check interval.
