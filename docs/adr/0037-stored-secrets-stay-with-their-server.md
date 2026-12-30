# 0037. Stored secrets stay with their server

- Status: Accepted
- Date: 2026-12-30

## Context

The API never returns header values, passwords and tokens, and keeps the stored ones when a request leaves them out. A tool can so send back what it read. It also meant that whoever has a write key, but may not read the secrets, could change the address of a monitor and have its secrets sent to a server of their own.

## Decision

A stored secret is filled in only while it goes where it went before. For a monitor that is the scheme, host and port of its URL, and for a password also the username. For a notification channel it is the address of the server. When that changes, the API answers `422` and names the field to send again. Leaving out the header or login itself drops it.

An address may hide a secret too: a login or query string. The API leaves those out as well, and takes the address it showed to mean the stored one.

The forms in the browser are for admins and hold the secrets, so they always send them.

## Consequences

- A script that moved a monitor to another host without its secrets worked before and gets `422` now.
- Another path on the same server keeps them, so a server shared with others is as far as this goes.
- A login hidden in the address of a channel cannot be taken off by sending the same address without it. Send another address first, or make the channel anew.

## Alternatives considered

- Dropping the secret silently. The monitor would then go down, or worse, check a login page, and nothing says why.
- Returning the secrets to write keys. Every state file and log of every tool would then hold them.
