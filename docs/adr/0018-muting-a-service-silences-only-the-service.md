# 0018. Muting a service silences only what is said about the service itself

- Status: Accepted
- Date: 2026-12-22

## Context

Services send alerts of their own (0017). While someone works on a service, or knows it is unreliable, those can be in the way. Pausing was the only way to stop them, but that stops the checks too, so nobody sees how the service is doing and its uptime has a hole.

## Decision

- **A muted service sends nothing about itself**: no outage, warning, reminder or recovery. Its checks, status, incidents and uptime go on.
- **Its monitors still alert.** Muting never hides an outage completely, also when someone forgets about it.
- **An alert about trouble that is still going on is postponed, not dropped**, as with a pause. After unmuting it is sent when the trouble is still there. A recovery is dropped, as it is of no use later.
- **An outage at another service is still told there.** It names the muted service as affected, but does not start an automation that listens only to the muted one.
- **It has no end date.** The overview and the page of the service say that it is muted, and the page since when.

## Consequences

- An incident that was opened in PagerDuty before the service was muted is not resolved by its recovery. Someone closes it there.
- A postponed alert looks again every five minutes, so it can come that much later after unmuting.
- Anything new that is sent about a service must check whether it is muted.

## Alternatives considered

- **Muting the monitors too.** That is close to pausing, and a forgotten mute would then hide a real outage.
- **Not starting automations for a muted service.** Trouble that began while it was muted would then never be told, also when it outlasts the mute.
