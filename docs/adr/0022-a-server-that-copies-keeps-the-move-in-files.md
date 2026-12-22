# 0022. A server that copies another keeps the state of the move in files

- Status: Accepted
- Date: 2026-12-22

## Context

During a move ([0021](0021-a-move-pairs-two-servers-with-a-one-time-code.md)) the new server restores a dump of the old one, more than once: a first copy, any number of fresh copies, and the last one when it takes over. Each restore replaces every table. Anything the new server knows about the move itself (where it copies from, the pairing code, how far the copy is) would be replaced along with it if it lived in the database, where everything else lives ([0006](0006-postgres-holds-everything-backups-are-pg-dump.md)). And between the moment the dump is in place and the moment the role is set to standby, the database says what the old server was: active.

## Decision

The server that copies keeps three small files under `storage/app/private/move/`:

- `link.json`: the address it copies from and the pairing code, encrypted with its own `APP_KEY`.
- `progress.json`: the step a copy or takeover is at and how much has arrived, which the progress screens read through `/api/move/progress` without signing in, because sessions are among the tables being replaced.
- `hold`: a marker written before the restore and removed once the role is set. While it exists, `installation::role()` answers standby whatever the database says, and the web process answers 503 to everything but the health check and the progress route.

The old server keeps its side in the database as usual (`server_moves`); the rows that arrive in a copy are removed on the new server, where they describe someone else's move.

## Consequences

- A copy that dies half way leaves a server that stays quiet: the marker is still there. Copying again or `installation:activate` clears it.
- The state does not travel in a backup and is not shared between several web processes on different machines. A move is something one server does once; running the new server on more than one machine during a move is not supported.
- The private storage directory must be writable and survive a restart, as it already must for local backups.
- The progress route tells anyone who asks that a copy is running and how far it is, and nothing else.

## Alternatives considered

- **A table that the restore skips.** `pg_restore --clean` of a whole dump has no clean way to leave one table alone, and the hold has to work exactly when the database cannot be trusted.
- **Settings in `.env`.** The application does not write its own `.env`, and in Docker it cannot.
- **The cache.** It lives in the same database by default, and is emptied by the restore.
