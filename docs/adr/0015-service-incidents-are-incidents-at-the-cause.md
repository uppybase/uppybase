# 0015. A service incident is an incident at the cause, and a service's uptime comes from those

- Status: Accepted
- Date: 2026-12-21

## Context

A service's status is worked out when it is read ([0013](0013-services-bundle-monitors-into-roles.md)), so nothing knew when a service went down, for how long, or how often. Averaging the uptime of its monitors says nothing: two web servers at 99% each can make a service of 100% or 98%.

One failing part also hits several services at once ([0014](0014-services-depend-on-services.md)). An incident for each would tell one story five times.

## Decision

**A service incident is a row in `incidents`**, with a `service_id` instead of a `monitor_id`. It opens when the service's own roles take it down. A service that is only dragged along gets no incident.

- **The incidents of its monitors point to it** through `parent_incident_id`, and are listed under it.
- **Who was dragged along is stored**, in `affected_services`, as stretches with a start, an end and whether it read as down or degraded. Dependencies change; what an outage did at the time should not change with them.
- **A service's uptime is the time outside its own incidents and outside the stretches in which another's took it down.** Time covered by both counts once. Being degraded costs no uptime. This extends [0001](0001-uptime-is-time-outside-incidents.md); a monitor's uptime still counts only its own incidents.
- **Uptime starts at `measured_since`**: when the service was created, or when this version was installed. Nothing is calculated for the time before.
- **A service that goes down within five minutes of recovering continues its incident.** The time in between then counts as down.
- **A pause or maintenance leaves an open incident open**, as it does for a monitor.

The record is kept by comparing. `actions::service_incidents::reconcile` looks at how every service reads, compares that with `recorded_status`, and writes the difference: the incident, the affected services and an event (`service.down`, `service.up`, `service.degraded`, `service.at_risk`). It runs in the transaction of a check that changes a monitor in a service, and with every tick of the scheduler for what no check reports: pauses, maintenance and edits.

## Consequences

- Anything that reads incidents must expect one without a monitor.
- `recorded_status` is what was last written down, not what people see. Pages keep working the status out.
- A change without a check, such as removing a broken monitor from a service, is recorded up to five seconds later.
- Reconciling takes an advisory lock, so two monitors of one service that fail at the same moment each see the other. The lock must be taken before the transaction writes to incidents, or two checks can wait for each other forever.
- Event names are permanent once a flow is published on them. No flow starts on these yet: alerts are still per monitor.
- Deleting a service deletes its incidents, as with a monitor. The services it dragged along keep that downtime.

## Alternatives considered

- **A table of its own for service incidents.** Runs, reminders, deliveries and the timeline all hang on `incident_id`; each would have needed a second variant.
- **An incident for every affected service.** It makes uptime a single query, but shows one outage as many, and would later alert as many times.
- **Working out who was affected from today's dependencies.** No table needed, but removing a dependency would rewrite the uptime of the past.
- **Updating at every place that can change a service.** Immediate, but one forgotten place leaves an incident open for good. Comparing repairs itself.
