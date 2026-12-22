# 0017. A service alerts at the cause, beside the alerts of its monitors

- Status: Accepted
- Date: 2026-12-22

## Context

Services have incidents (0015), but nobody was told of them. Alerts are sent by automations (0012), which only knew monitors. When a database takes the webshop down, people got a message per failing monitor and had to work out themselves what it meant.

## Decision

- **Four new events start automations**: a service goes down, recovers, is degraded or is at risk. They are recorded in the transaction that notices the change, like those of monitors.
- **An outage is told once, at the service that caused it**, and the message names the services it drags along. A flow that watches only the webshop also starts when the database takes it down.
- **They come beside the alerts of the monitors.** Nothing is held back because a service tells the same story. That is a decision of its own, which needs people to trust these alerts first.
- **Degraded and at risk are warnings, with their own events, colour and severity.** Nobody should get out of bed for them.
- **They have no incident, so a run follows the events**: the trouble an event opened ends at the next event of that service. Down does the same, as its incident reopens within five minutes, and each time is told.
- **A run about a service is unique per event**, where one about a monitor is unique per incident.
- **Trouble that returns within five minutes keeps the time it already waited.** Otherwise a part that fails every few minutes would never outlast the wait of an at risk warning. The time counts from the last warning, so it does not warn at every failure either.
- **A service has no channels or reminder interval.** "The monitor's own channels" are those of all its monitors together, and the interval is the shortest among them.
- **Four default flows arrive with a migration.** They start turned off where the default alerts for monitors were turned off or archived, as that team routes its alerts another way.

## Consequences

- Installations that already have services get extra alerts after the upgrade. Each default flow can be turned off.
- A service at risk only because of a pause or planned work sends nothing.
- Admins are not warned that a service alerts nobody. Its failing monitors already give that warning.
- The names of the events and triggers are stored in published flows and cannot change.

## Alternatives considered

- **An alert for every affected service.** One broken database would send as many messages as there are services on it, all with the same cause.
- **Replacing the alerts of monitors in a service at once.** A mistake in how a service is set up would then silence a real outage.
- **An incident for degraded and at risk.** Incidents count as downtime (0001), which these are not.
