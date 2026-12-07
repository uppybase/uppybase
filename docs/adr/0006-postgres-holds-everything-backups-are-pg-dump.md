# 0006. PostgreSQL holds all data and a backup is a `pg_dump`

- Status: Accepted
- Date: 2026-12-05

## Context

People who self-host need a backup they can trust and restore without uppybase's help. That is only simple when there is one place the data lives.

## Decision

Everything worth keeping is in PostgreSQL: monitors, history, users, settings and the encrypted secrets. Redis holds only the queue, the cache and sessions, and may be lost.

`pg_dump` was the choice from the start; no export format of our own was considered. A backup is a full `pg_dump` of the database in custom format, made by the queue worker. It is streamed to the local storage disk first and uploaded from there to an S3-compatible bucket when one is configured. Restoring is the `backup:restore` command, which runs `pg_restore --clean --if-exists`; it is not a button in the interface.

## Consequences

- A dump is an ordinary PostgreSQL archive, so `pg_restore` can read it without uppybase.
- The Docker image ships the PostgreSQL client tools. Without Docker they must be installed where the worker runs, in a version not older than the server, and `PG_BIN_DIR` points at them when they are not on the `PATH`.
- PostgreSQL is the only supported database. The backup, the rollup upserts and several queries depend on it.
- New persistent state belongs in the database. A feature that keeps something worth restoring on disk or in Redis would silently fall outside the backup.
- A backup does not include `.env`. Secrets in the dump are encrypted with `APP_KEY`, so a restore needs the old key; the interface can show it as a recovery key.
- A backup is all or nothing: there is no restoring a single monitor from it.