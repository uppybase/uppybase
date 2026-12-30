# 0029. Alerts have a worker of their own, which the worker for checks starts

- Status: Accepted
- Date: 2026-12-30

## Context

Checks, the matching of events to automations, the runs of those automations and the sending of alerts all went through the queue `default`, worked by one process with a fixed number of places. A check of a site that does not answer holds a place until its timeout. When 300 of 1000 sites fail at once, the checks fill every place, and the alerts about it wait behind them. Alerts were slowest exactly when they mattered.

A queue of its own is the obvious answer, but a queue that nobody works is worse than a slow one. `docker compose pull && docker compose up -d` is a documented way to upgrade. It brings a new image and leaves `compose.yaml` as it was, with a worker that runs `queue:work --queue=default,subscribers`. The same happened when `subscribers` was added, and there it was bearable that nothing left until someone noticed. An installation that silently stops alerting is not.

## Decision

Everything between noticing trouble and telling of it goes on the queue `alerts`: matching, the runs of automations, sending alerts, email that keeps trying (0028), and the emails to admins about alerting itself.

A worker that is started for anything other than only `alerts` starts a second process beside itself, `queue:work --queue=alerts`, from the same binary. It passes on its output, starts it again when it ends, and stops it when it stops itself. So the place for alerts comes with the image, whatever `compose.yaml`, systemd unit or development script started the worker. `ALERT_WORKER_CONCURRENCY` sets how many alerts it handles side by side.

The two halves report separately that they are alive, and the dashboard warns when either is silent.

## Consequences

- The worker container holds two processes, each with its own database pool and some memory. Every pool counts towards the connections PostgreSQL allows.
- Naming `alerts` among the queues of a worker does no harm, but does not replace the second process, as checks could still take every place there. Someone who wants to run the worker for alerts separately can start `queue:work --queue=alerts` as well; the two share the work.
- Runs of automations that were started before the upgrade stay on `default`, where the worker still finds them.
- Going back to an image from before this decision leaves alerts that were still waiting on a queue that image does not know.
- When the worker stops, it first finishes its checks and only then stops the worker for alerts, so what those checks find can still go out. The worker for alerts then has a minute for what it is sending, and `SERVER_SHUTDOWN_TIMEOUT` is 65 seconds by default to leave room for that. A lower value can break off an alert, which another worker then sends again.
- The worker for checks has to keep running. With `--stop-when-empty` it leaves as soon as the checks are done, and its worker for alerts with it.
- A worker that is killed outright cannot stop its second process. A container or systemd cleans that up; anywhere else it keeps sending alerts, with the version it was started from, until someone stops it.

## Alternatives considered

- **A `worker-alerts` service in `compose.yaml`.** The usual way, but installations that keep their old file would send no alerts at all.
- **Moving the checks to a new queue and leaving alerts on `default`.** The same problem the other way around: the old file would run no checks.
- **`alerts` before `default` in one worker.** Alerts would be next in line, but still wait for a place, and an old `compose.yaml` would not have it.
- **Using `alerts` only when a worker for it has reported itself.** Nothing would go missing at first, but the choice is made when a job is queued or a run starts, and a run keeps its queue for its whole life. A worker that stops later would strand it.
- **Running it from the scheduler or the web app.** These always run too, but someone looking for a stuck alert looks at the worker.
