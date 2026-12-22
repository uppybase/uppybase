# 0016. A status page shows the outside of a service, and the inside only by choice

- Status: Accepted
- Date: 2026-12-22

## Context

Visitors care about "Webshop", not about the monitors behind it, so services belong on status pages. But a service also holds what outsiders should not learn: which databases, queues and suppliers there are, how many servers, and what broke. A status page is public, so anything it receives can be read, also when it is not drawn on screen.

## Decision

- **A service is on a page only when someone puts it there**, like a monitor. Nothing appears by itself.
- **Visitors get its name, state, uptime and outages.** Not its monitors, counts, own cause, or a service it depends on. When a hidden database takes the webshop down, the page says the webshop is down and nothing more.
- **Roles are hidden until shown one by one.** A shown role gives its name and state. There is no switch to show them all, as that would also publish the role someone adds next year.
- **Services and roles can have a public name** per page. Without one, visitors read the internal name.
- **At risk is never public, and neither is slowness**, as with monitors. A paused part is left out unless everything is paused.
- **Planned work inside a service shows only when visitors would notice it, and without its title and description.** Those are written for the team and may name what is hidden. When the work is also on a monitor that is on the page itself, they are shown as before.
- **A monitor that was put on the page itself stays there**, also when its service is on the page too.

The rules live in `actions::page_services`, and what is hidden never leaves the server.

## Consequences

- The page is honest about an outage but not about its cause. Explaining it is up to the team, in an announcement.
- A new role is hidden on every page until someone shows it.
- A field added to `PublicService` is public. `tests/page_services.rs` checks that internal names are nowhere in the response.
- A service without a public name does publish its internal name. The form says so.

## Alternatives considered

- **One switch per page for all parts.** Less to click, but showing "Checkout" would also show "Redis".
- **Showing a service's monitors.** That is what putting the monitors on the page already does.
- **Leaving a monitor out when its service is on the page.** It would vanish without notice when the parts are hidden.
