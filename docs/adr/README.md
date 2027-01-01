# Architecture decision records

An ADR records one decision that shapes uppybase: what was decided, what led to it, and what follows from it. Read them before changing the area they cover, so a deliberate choice is not undone by accident.

## When to write one

Write an ADR when a choice is expensive to reverse, or when a reasonable person would have done it differently and will wonder why we did not. Storage, data model, security boundaries, deployment and how a number such as uptime is defined all qualify. Interface details and ordinary bug fixes do not.

## How

1. Copy [0000-template.md](0000-template.md) to the next free number, named after the decision: `0012-store-sessions-in-postgres.md`.
2. Keep it short. The context and the reason matter most; the code already shows the rest.
3. Add it to the list below, in the same pull request as the change it describes.

An accepted ADR is not rewritten when the decision changes. Write a new one, and set the old one's status to `Superseded by NNNN`. Fixing a typo or a dead link is fine.

A line marked **To confirm** holds a reason that was reconstructed from the code afterwards and has not been confirmed by whoever made the decision. Replace it with the real reason, or remove the mark once it is confirmed.

## Records

| # | Decision | Status |
|---|---|---|
| [0001](0001-uptime-is-time-outside-incidents.md) | Uptime is the time outside incidents | Accepted |
| [0002](0002-forward-only-migrations.md) | Migrations only go forward | Accepted |
| [0003](0003-daily-rollups-and-pruned-raw-results.md) | Check results are rolled up by day and the raw rows pruned | Accepted |
| [0004](0004-uuid-v7-primary-keys.md) | Primary keys are UUID v7 | Accepted |
| [0005](0005-mail-settings-in-the-app.md) | Outgoing mail is configured in the app | Accepted |
| [0006](0006-postgres-holds-everything-backups-are-pg-dump.md) | PostgreSQL holds all data and a backup is a `pg_dump` | Accepted |
| [0007](0007-custom-domains-behind-the-proxy.md) | Custom status page domains rely on the reverse proxy for TLS | Accepted |
| [0008](0008-web-worker-and-scheduler-processes.md) | Web, queue worker and scheduler are separate processes | Accepted |
| [0009](0009-unprivileged-icmp-for-ping.md) | Ping checks use unprivileged ICMP sockets | Accepted |
| [0010](0010-lenient-defaults-for-new-monitors.md) | New monitors retry before alerting, and the host check fails open | Accepted |
| [0011](0011-imports-convert-to-the-own-format.md) | Imports from other tools convert to the own format first | Accepted |
| [0012](0012-alerts-are-sent-by-automations.md) | Alerts are sent by automations, one recorded delivery per channel | Accepted |
| [0013](0013-services-bundle-monitors-into-roles.md) | A service bundles monitors into roles, and a monitor sits in at most one service | Accepted |
| [0014](0014-services-depend-on-services.md) | A service depends on other services, and its status counts them in | Accepted |
| [0015](0015-service-incidents-are-incidents-at-the-cause.md) | A service incident is an incident at the cause, and a service's uptime comes from those | Accepted |
| [0016](0016-status-pages-show-the-outside-of-a-service.md) | A status page shows the outside of a service, and the inside only by choice | Accepted |
| [0017](0017-services-alert-at-the-cause-beside-their-monitors.md) | A service alerts at the cause, beside the alerts of its monitors | Accepted |
| [0018](0018-muting-a-service-silences-only-the-service.md) | Muting a service silences only what is said about the service itself | Accepted |
| [0019](0019-people-report-incidents-through-the-status-of-a-service.md) | People report incidents through the status of a service | Accepted |
| [0020](0020-an-installation-is-active-on-standby-or-retired.md) | An installation is active, on standby or retired | Accepted |
| [0021](0021-a-move-pairs-two-servers-with-a-one-time-code.md) | A move pairs two servers with a one-time code | Accepted |
| [0022](0022-a-server-that-copies-keeps-the-move-in-files.md) | A server that copies another keeps the state of the move in files | Accepted |
| [0023](0023-a-server-that-was-left-passes-on-what-still-reaches-it.md) | A server that was left passes on what still reaches it | Accepted |
| [0024](0024-subscribers-hear-what-the-page-shows.md) | Subscribers hear only what the page shows, and of outages only when the page says so | Accepted |
| [0025](0025-push-monitors-have-a-schedule-and-alert-at-once.md) | A push monitor has a schedule and a grace period, and alerts at the first failure | Accepted |
| [0026](0026-common-services-get-a-channel-the-rest-goes-through-apprise.md) | Common services get a channel of their own, the rest goes through Apprise | Accepted |
| [0027](0027-every-email-is-in-one-log-with-optional-webhooks.md) | Every email is in one log, and a provider may report what became of it | Accepted |
| [0028](0028-alert-email-keeps-trying-beside-the-backup-channel.md) | Alert email keeps trying beside the backup channel | Accepted |
| [0029](0029-releases-come-from-main-and-are-tried-first.md) | Releases come from `main` and are tried before they are published | Accepted |
| [0030](0030-a-monitor-is-queued-once-and-crowds-are-spread.md) | A monitor is on the queue once, and monitors that line up are spread out | Accepted |
| [0031](0031-alerts-have-a-worker-of-their-own.md) | Alerts have a worker of their own, which the worker for checks starts | Accepted |
| [0032](0032-scripts-name-records-by-a-key-of-their-own.md) | Scripts name records by a key of their own | Accepted |
| [0033](0033-managed-by-is-a-note-not-a-lock.md) | `managed_by` is a note, not a lock | Accepted |
| [0034](0034-main-is-published-as-edge-and-a-branch-can-have-a-preview.md) | `main` is published as `edge`, and a branch can have a preview | Accepted |
| [0035](0035-maintenance-follows-labels-and-starts-with-a-duration.md) | Maintenance follows labels, and a deploy starts it with a duration | Accepted |
| [0036](0036-a-key-for-deploys-does-maintenance-and-nothing-else.md) | A key for deploys does maintenance and nothing else | Accepted |
| [0037](0037-stored-secrets-stay-with-their-server.md) | Stored secrets stay with their server | Accepted |
| [0038](0038-an-announcement-on-many-pages-is-a-copy-on-each.md) | An announcement on many pages is a copy on each | Accepted |
| [0039](0039-a-client-is-a-group-and-leaves-in-two-steps.md) | A client is a group, and leaves in two steps | Accepted |
| [0040](0040-a-configuration-is-applied-as-one-document.md) | A configuration is applied as one document | Accepted |
| [0041](0041-uppy-is-a-thin-client-in-a-crate-of-its-own.md) | uppy is a thin client in a crate of its own | Accepted |
| [0042](0042-tools-around-uppybase-have-a-repository-and-version-of-their-own.md) | Tools around uppybase have a repository and version of their own | Accepted |
| [0043](0043-two-factor-stays-the-apps-own.md) | Two-factor stays the app's own | Accepted |
