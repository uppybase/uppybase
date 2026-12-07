# 0002. Migrations only go forward

- Status: Accepted
- Date: 2026-12-04

## Context

Before the first release candidate, columns were added by editing the existing create-table migrations, and at one point the separate "add" migrations were folded into them. That was fine while every database was rebuilt from scratch.

Once 0.1.0-rc.1 was installed on a test server it stopped being fine. The installed database had already run those files and did not run them again, so columns added to them for rc.2 never arrived. The upgrade from rc.1 to rc.2 failed with a 500.

## Decision

A migration that is on `main` is never edited or deleted. Every schema change is a new file in `database/migrations/`, even for one column on a table created the day before. Migrations are not folded or squashed by hand.

## Consequences

- An installation can upgrade from any released version by running the pending migrations.
- The migrations directory grows and shows history rather than a tidy current schema.
- Going back to an older version is only possible when the newer one did not change the database; otherwise a backup from before the upgrade must be restored. The README says so under "Upgrading".
- The rule is repeated in `AGENTS.md`, `CONTRIBUTING.md` and the pull request checklist, because breaking it is invisible locally and in tests, which both start from an empty database.
