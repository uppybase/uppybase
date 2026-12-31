# 0036. A key for deploys does maintenance and nothing else

- Status: Accepted
- Date: 2026-12-30

## Context

The key that starts maintenance is on every machine that deploys. With only read and read & write to choose from, each of those machines could delete every monitor, make a backup and read the addresses and settings of all customers.

## Decision

API keys have a third access, `maintenance`. Such a key starts work with a duration, renews it, finishes it, counts what a selector matches, and reads the windows it made. It cannot plan ahead, repeat, cover all monitors, change a window by its id or delete one. Windows of others do not exist for it, except that a key they hold is taken.

The whole API is closed to it by a middleware on the group, and each route it may use opts out. A test walks every route.

Like a write key, only an admin can make one, and a personal one stops working when its owner is no longer an admin.

## Consequences

- A new route is closed to these keys until someone decides otherwise.
- A window remembers which API key made it. Rotating a key keeps its windows; deleting it leaves them to the admins, and a new key cannot start work under the same `key`. Rotate instead.
- Whoever has the key can silence any monitor they can name or label, for a day at a time and again after that. Each start is in the log. The key is less harmful than a write key, not harmless.
- The errors of the selector tell whether a tag, group or environment exists, and the preview how many monitors carry it.

## Alternatives considered

- Letting it read everything. The addresses, names and errors of all customers are worth more to a thief than the maintenance itself.
- Letting it finish any window. One leaked key could then end the planned work of others and set off their alerts.
- Binding a key to a tag or group. This would be safer still, and can be added to this access later without changing it.
- Permissions per route. That is a lot to choose from for the one job these keys are made for.
