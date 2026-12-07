# 0012. Alerts are sent by automations, one recorded delivery per channel

- Status: Accepted
- Date: 2026-12-07

## Context

Monitors used to alert their own channels directly: a fixed path from a status change to a queued job per channel, with reminders on the monitor's interval. People asked for more: escalating to another channel when an outage lasts, waiting out a blip before alerting, different routing per group or tag. Every such wish would have become another setting on the monitor.

Sending more also means sending too much. A flapping monitor or a badly drawn flow must not send thousands of SMS messages or emails, and a channel that is broken must not leave everyone in the dark without anyone noticing.

## Decision

An automation is a flow drawn as a graph: a trigger, then steps such as notify, wait, remind and conditions. Each flow keeps a draft and numbered published versions. A run follows the version that was published when it started and runs as a durable workflow. Its step names are the node ids, so a run survives a restart and picks up where it was.

What happens to a monitor is first written as a recorded event, in the same transaction as the change itself. Flows are matched against that record, so a run never misses a change and never acts on one that was rolled back. The alert routing that existed before became four default flows in a migration, so existing installations kept their behaviour.

Every alert to every channel is one row in `alert_deliveries`. The row is written when the alert is queued, and its status tracks the alert from there: `queued`, then `sent` or `failed`, or `held` when a limit kept it back. The incident timeline reads the same rows. When the channel is deleted, the row keeps the channel's name and kind.

Limits count these rows: across the installation per hour, per channel per window, and per run. A held alert is told in one summary per channel. A recovery may pass the channel and run limits for the channels that heard the down alert; the installation limit still holds it.

A channel that gives up after its retries passes the alert to its backup channel, once. A backup's alert is never passed on again, so a chain of backups cannot loop. The admins get an email at most once per channel per hour.

Limits apply from the moment they are saved. How a flow behaves, such as whether it stops on a resolve, belongs to its version and changes only when a new version is published.

## Consequences

- New alert behaviour is a new node type or a new flow, not a new monitor setting.
- Anything that sends an alert must write its delivery row first and go through the limits. Sending past them is a bug, not a shortcut.
- Node ids are durable step names. Changing how they are made, or reusing one within a flow, breaks runs that are under way.
- `alert_deliveries` is both the audit trail of the incident timeline and the counter for the limits. A change to one use must keep the other right.
- A flow's published graph is stored as JSON. Node types and their config are a compatibility surface: a new version of uppybase must still run versions that were published under an older one.

## Alternatives considered

- **More settings on the monitor and the channel.** This is simple for the first two wishes, but every combination after that becomes a setting, and routing per group or tag does not fit on a monitor at all.
- **Counting the limits in the cache.** This is cheaper per alert, but a cache counts nothing after a restart or flush, and it would not show what was held back or why. The database already had to hold the delivery for the timeline.
