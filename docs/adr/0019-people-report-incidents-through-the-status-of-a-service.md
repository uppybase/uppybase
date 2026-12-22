# 0019. People report incidents through the status of a service

- Status: Accepted
- Date: 2026-12-22

## Context

Checks do not see everything. When payments are declined while every check passes, the service reads as up, nobody is alerted and the uptime stays at 100%. The team could only post an announcement, on each status page separately.

## Decision

**An admin reports an incident at a service as down or degraded, and that becomes part of how the service reads.** `services.reported_status` holds it until they close the incident. The worse of what was reported and what the monitors say counts. The record of [0015](0015-service-incidents-are-incidents-at-the-cause.md) compares that status as it always did, so the event, the alerts, the services dragged along and the uptime follow without a path of their own.

- **It is a row in `incidents`** with `reported_as` and the name of who reported it.
- **Reported as down counts against the uptime. Reported as degraded does not**, as being degraded never does. It is the only incident that is no downtime. `Incident::is_downtime()` leaves it out where time or outages are counted.
- **Only what a person reported can be closed by a person.** What the checks opened, only the checks close, so nobody can make the figures look better.
- **Closing takes back what was reported, not what the monitors say.** If they say the service is down by then, the incident goes on until they recover.
- **A service has one open incident to report on.** Where one is open already, the team posts updates to it. That also works for incidents the checks opened.
- **Text is for the team unless someone ticks that visitors may read it**, per message. A public message shows on every status page with that service while the incident is open. A page that only shows a service dragged along gets the status but not the text, as that would name a service the page keeps to itself ([0016](0016-status-pages-show-the-outside-of-a-service.md)).

## Consequences

- Whoever reads `incidents` for downtime must leave out those reported as degraded. API clients see them in the list with `reported_as`.
- Monitors that go down while a service is reported as degraded open an incident of their own beside it. A pause or maintenance leaves that one open, although the service reads as degraded meanwhile.
- Nobody is alerted about a report at a muted service ([0018](0018-muting-a-service-silences-only-the-service.md)), also not by its monitors, as those see nothing. The form says so.
- Reporting a service as degraded that already reads as degraded sends no alert, as nothing changes.
- A report in a pause or maintenance counts and alerts, as someone chose to make it.
- An incident reported by mistake can be closed but not removed. The minutes it was open count.
- Announcements stay, for what is not about a service on the page.

## Alternatives considered

- **A table of its own for reports, without an incident for degraded.** It keeps `incidents` pure downtime, but hides what someone reported from the list where people look for it.
- **Opening an incident without touching the status.** The service would read as up with an open incident, and every consequence would need its own code.
- **Turning a public message into an announcement on each page.** The copies would have to be kept in step with the incident.
