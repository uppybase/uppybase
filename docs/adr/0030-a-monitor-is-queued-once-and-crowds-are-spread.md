# 0030. A monitor is on the queue once, and monitors that line up are spread out

- Status: Accepted
- Date: 2026-12-30

## Context

Every five seconds the scheduler queued a check of each monitor that was due, whether or not its previous check had run. When the worker could not keep up, the queue grew with checks of the same monitors, and stayed behind long after the outage that caused it.

Monitors also lined up. An import, resuming many monitors, or the end of maintenance makes them due in the same second. Each then kept its own rhythm exactly, so they were checked in the same second from then on.

## Decision

**Once on the queue.** `CheckMonitor` is a unique job per monitor. A monitor whose check still waits or runs is passed over and stays due, so its next one is queued within five seconds after the last is out of the way. The lock goes when the job ends, also when its worker was killed and the queue gives up on it, and otherwise after 15 minutes. That last case is for a job that disappeared, such as after the queue was cleared.

The scheduler queues first and moves the deadline after that. A scheduler that dies in between checks a monitor twice. In the old order it would skip a check, which for a daily one is a day.

**Spread after the first check.** A monitor that is due is always checked right away, also after a resume or maintenance. If far more monitors of the same interval are due in one tick than their share, their next check comes at a random moment between half their interval and the whole of it. From then on each keeps its rhythm again. A handful at once is never spread. Push monitors are not touched: their deadline is an agreement with the job that reports to them (0025).

## Consequences

- The queue holds at most one check per monitor. A worker that is too small shows as checks that run late, not as a queue that keeps growing.
- Once after a crowd, monitors are checked somewhat sooner than their interval. They are never checked later because of it.
- The first round after a crowd is still a peak; the worker spreads that by its number of places.
- The locks are in the cache, so the scheduler and the workers must share one. With `CACHE_STORE=memory` each has its own: the worker cannot release the lock the scheduler took, and a monitor is checked only once every 15 minutes. The scheduler and the worker log an error about it when they start. They do not refuse to run, as rare checks are better than none after an upgrade.

## Alternatives considered

- **A column that says a check is on its way.** It needs the same expiry and one more update for every check. The unique jobs of the framework do this already.
- **Spreading the first check as well.** It would flatten the first peak, but someone who resumes a monitor or ends maintenance wants to know now.
- **A little randomness in every deadline.** Simpler, but it also moves monitors that are spread out well already, and graphs would lose their even steps.
