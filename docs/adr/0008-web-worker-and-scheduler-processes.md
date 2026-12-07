# 0008. Web, queue worker and scheduler are separate processes

- Status: Accepted
- Date: 2026-12-02

## Context

Monitoring has to keep going regardless of what the web interface is doing, and a check can wait on the network for as long as its timeout.

## Decision

One binary runs in three roles, each its own process (its own container in `compose.yaml`):

- **The web app** serves the interface and the API.
- **The scheduler** (`schedule:work`) runs `dispatch-due-checks` every five seconds, which puts a job on the queue for every monitor that is due. It does not run checks itself.
- **The queue worker** (`queue:work`) runs the checks, sends alerts and makes backups. Checks mostly wait on the network, so one worker process runs several side by side (`WORKER_CONCURRENCY`, default 8).

Five seconds is the tick for two reasons: it is the finest practical step the framework's scheduler offers, and it is fine enough for the shortest interval a monitor may have.

The scheduler's overlap lock expires after a minute, so a lock left by a killed process cannot stop monitoring for long. The scheduler and the worker each report a heartbeat that expires on its own, and the overview warns when either stops.

In the Compose stack the queue, the cache and sessions use Redis. They can all use the database instead, which is the default for local development, so Redis is optional outside Docker.

## Consequences

- A slow or restarting web process does not delay checks, and a slow check does not block a page.
- The shortest useful check interval is bounded by the five-second tick.
- A monitor's rhythm follows its schedule, not the moment its last check finished, so late ticks do not add up to drift.
- An installation without Docker must keep three processes running. Forgetting one gives an app that looks fine but checks nothing, which is what the heartbeat warning is for.
- Settings changed in the app must reach the worker without a restart; see [0005](0005-mail-settings-in-the-app.md).
- More throughput comes from worker concurrency or more workers. Tasks that must run once per installation, such as the scheduled backup, are marked `on_one_runner`.