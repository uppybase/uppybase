# 0020. An installation is active, on standby or retired

- Status: Accepted
- Date: 2026-12-22

## Context

Moving to another server means restoring a backup on the new one while the old one still runs. A backup holds everything ([0006](0006-postgres-holds-everything-backups-are-pg-dump.md)), so from that moment two servers have the same monitors, channels and automations. Both check, and every alert goes out twice. The only way to avoid that was to leave the worker and the scheduler of one server switched off, which also takes away the interface people need to see whether the copy is any good.

## Decision

An installation has a role, kept in the one row of the `installation` table:

- **Active** checks, alerts and backs up. A new installation is active.
- **Standby** holds a copy of another server's data and waits to take over.
- **Retired** handed its work to another server and keeps its data to be looked at.

Standby and retired behave the same; they differ in what the interface says and in where a move stands. On both, the web interface works and all three processes ([0008](0008-web-worker-and-scheduler-processes.md)) keep running, but:

- the scheduler queues no checks, starts no scheduled backup, sends no summaries of held alerts and no reminders about API keys, and does not recover workflow runs;
- `SendAlert` delivers nothing, marks its delivery as failed with the reason, and logs that it withheld the alert.

`actions::installation::is_active()` is the only place that decides this. What a person asks for still happens: a backup made by hand, a test notification, an invitation, a password reset.

The role is in the database, so a dump carries the role of the server it was made on. `backup:restore --standby` sets standby after restoring, and a dump made on a retired server restores as retired. Only `installation:activate` makes a server active again, and it asks whether the other one has stopped.

Activating gives every heartbeat monitor one full interval plus its grace period from that moment, because heartbeats sent while no server listened here are lost. Other monitors are simply due and are checked at once.

## Consequences

- A copy can be opened and tried without sending anything, which is what a move needs first.
- Anything new that the app does of its own accord (a scheduled task, a job that sends something outward) must ask `installation::is_active()`. Forgetting it gives duplicates during a move, and nothing will fail to point that out.
- The scheduler keeps reporting its heartbeat on a server that is not active, so the overview does not tell people to start a process that runs.
- The time between retiring one server and activating the other has no checks. Uptime is the time outside incidents ([0001](0001-uptime-is-time-outside-incidents.md)), so that gap is not downtime, and it is not visible as a gap either.
- A check started by hand, or one that was already queued in a dump of a database-backed queue, still runs on a server that is not active, and can open an incident there. Its alerts are withheld.
- An alert withheld on a standby server is not sent later. A reminder of a run that was restored mid-way is lost if its turn comes before the server is activated.
- Restoring a backup for disaster recovery is unchanged: without `--standby` the server comes up in the role the dump has, which is active unless the dump was made during a move.

## Alternatives considered

- **Leave the worker and scheduler off on the copy.** No code, but nothing in the app knows it is a copy: starting the stack the usual way sends duplicates, and mail that people ask for does not go out either.
- **A setting in `.env`.** It survives a restore without help, but it cannot be changed without a restart and a later step of a move, taking over from the interface, could not flip it.
