# 0014. A service depends on other services, and its status counts them in

- Status: Accepted
- Date: 2026-12-18

## Context

A monitor sits in at most one service ([0013](0013-services-bundle-monitors-into-roles.md)), so something several services share, such as a database cluster, is a service of its own. Without a link between them the webshop read as up while its database was down, and nothing said that five red services had one cause.

## Decision

A service can depend on other services. The link is kept with the service that depends, in `service_dependencies`, and says what the other being down means: critical (this service is down too) or supporting (this service is degraded).

- **The status counts the dependencies in.** A service reads as the worse of what its own roles say and what its dependencies pass on. Its own reading stays available next to it.
- **Only trouble visitors notice travels.** Down and degraded are passed on. At risk, paused, maintenance and pending are not.
- **Chains work over any number of steps, and the lightest link decides.** A degraded service degrades at most, however critical the link to it.
- **The cause is the start of the chain.** A service that reads worse than its own roles names the service where the trouble began, not the step in between. A service whose own roles are just as bad names no cause.
- **A circle is refused when a service is saved.** The rule itself leaves out the link that would close a circle, so a circle that exists anyway silences nobody.
- **Still worked out when read.** Nothing about a dependency's effect is stored.

The rule lives in `actions::services::readings`, which takes plain values and is tested without a database.

## Consequences

- Every place that shows a service's status needs all services, not one. `actions::services::overview` loads them once and answers for each.
- The circle check runs in `actions::services`, not in the database. Code that writes `service_dependencies` some other way must go through `set_dependencies`.
- Deleting a service removes its links in both directions; the services that needed it simply stop needing it.
- Maintenance on a needed service does not show on the services that need it. That is a choice to revisit once service incidents exist and can say "planned".
- Incidents, uptime and alerts do not know about dependencies yet. One incident at the cause with the affected services on it comes with service incidents.

## Alternatives considered

- **Passing every status on,** including at risk. A database that lost one replica would have made every service on it read as at risk, which is noise for people who can do nothing about it.
- **Showing the nearest cause** instead of the start of the chain. It is simpler, but sends someone to a service that is itself only a victim.
- **Dependencies between roles of different services.** More precise, but far more to set up, and a service that is its own unit already says what the others need to know.
