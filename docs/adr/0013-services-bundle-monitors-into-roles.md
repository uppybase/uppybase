# 0013. A service bundles monitors into roles, and a monitor sits in at most one service

- Status: Accepted
- Date: 2026-12-10

## Context

A group reads as its most alarming monitor. That is right for "everything of one customer", but wrong for something that is built to survive a failure: one of two web servers going down made the whole group read as down while the site worked. A group also cannot say that the cache matters less than the database, or that three database nodes need two.

## Decision

A service is its own thing next to the group. It has roles, and each role is played by one or more monitors.

- **A role has a kind and a name.** The kind comes from a fixed list (front door, load balancer, front-end, app server, API, database, cache, queue, workers, storage, other) and sets the defaults; the name is free.
- **A role says how many monitors must work.** Redundant (one), quorum (more than half), a chosen number, or all. Every choice comes down to one minimum. A monitor can also be marked primary: without it the role is down however many others work.
- **A role is critical or supporting.** A critical role that is down takes the service down. A supporting role that is down only degrades it.
- **There are two states between up and down.** Degraded means visitors may notice: something is slow or a supporting role is down. At risk means a monitor is out but every role still meets its minimum, so nobody notices yet.
- **Paused and maintenance count as not working.** A role that is short only because of those reads as paused or under maintenance, not as down.
- **A monitor sits in at most one service.** Within it, it may play more than one role. Something several services share becomes a service of its own.
- **The status is worked out when it is read,** from the monitors as they are. Nothing about a service's status is stored.

The rule lives in `actions::services::role_state` and `actions::services::status`, which take plain values and are tested without a database.

## Consequences

- A service says something a group cannot, so both stay. A service can sit in a group; a monitor's own group is left alone.
- "At most one service" is checked when a service is saved, not by the database, because a monitor may hold several roles in the same service. Code that adds role members some other way must run the same check.
- Roles keep their id across an edit when the form sends it back. Later work that points at a role, such as dependencies between roles, relies on that.
- Because the status is not stored, there is no moment at which a service "went down" yet. Service incidents, uptime per service and alerts about a service need that moment and come with their own record.
- The primary mark is set by hand and does not follow a failover. It belongs on the monitor that checks the address writes go to.

## Alternatives considered

- **Extending the group** with roles and minimums. It would have changed what every existing group means, and a group that is a customer has no roles.
- **A monitor in several services.** It makes a shared database cluster easy to draw, but one failure then opens an incident per service. A shared part as a service of its own, which others depend on, keeps one cause in one place.
- **Storing the status.** It would give a moment of change for free, but it is a second source of truth that has to be kept in step with every check, pause and maintenance window. That is worth doing once incidents need it, not before.
