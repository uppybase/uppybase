# 0032. Scripts name records by a key of their own

- Status: Accepted
- Date: 2026-12-30

## Context

A script that keeps a thousand sites in uppybase had to remember the id of everything it made. A request that timed out could not be sent again without making a second monitor, and names are no way out: people rename monitors, and two may share a name. An update wrote everything anew even when nothing differed, so a tool that applies its configuration every hour moved every next check, extended the deadline of every push monitor and filled the log.

## Decision

- Monitors, services, status pages, notification channels and maintenance windows have an optional `key`, chosen by whoever makes them and unique per kind. It is case-sensitive, holds letters, digits and `. _ : -`, and starts with a letter or digit, so it fits in an address without encoding.
- `PUT /api/v1/<resource>/by-key/{key}` creates or updates. A request for a key waits for a Postgres advisory lock on that key until its transaction ends, so of two at the same moment the second finds what the first made. The unique index is the backstop.
- A key that belongs to something else is a `409` with the id of what has it, never a silent update of the other record.
- Saving compares first. What does not differ is not written, not logged and not rescheduled, for the forms as well as the API. The next check moves only when what is checked, the interval or the timeout changes. For a push monitor that is its schedule, and a longer grace period moves only the deadline.
- Everything one save writes is in one transaction. Rows are locked in the order key, record, names.
- Names of tags, groups and environments stay unique regardless of case by means of one advisory lock. The database does not enforce it, because installations may already hold names that differ only in case, and a migration that failed on those would block the upgrade.
- A one-off window that was finished early remembers its planned end, so sending the plan again does not start the work anew.

## Consequences

- A tool needs no state to be safe, and can run as often as it likes.
- A field that a save writes has to go through the model's `update!`, which only touches `updated_at` when a column differs: that is how a save knows whether anything changed. Relations have to say it themselves.
- Creating two things with new tag names at once happens one after the other. That costs milliseconds, and only when a name is new.
- Someone who wants to reopen a finished window has to give it another end.

## Alternatives considered

- An `Idempotency-Key` header, as payment providers have. It makes one request safe to retry, but not the next run of the same script, and needs storage that expires.
- Upserting by name. Renaming would make a second monitor, and names are not unique.
- A unique index on `lower(name)` for tags, groups and environments. It needs the doubles to be merged first, which is a choice for the admin.
