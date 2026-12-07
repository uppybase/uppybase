# 0003. Check results are rolled up by day and the raw rows pruned

- Status: Accepted
- Date: 2026-12-02

## Context

Every check writes a row to `check_results`. A status page shows 90 days of history per monitor, and reading that from raw rows meant scanning up to 90 days of them on a public, unauthenticated page. Left alone, the table also grows without bound on an installation nobody tends.

## Decision

Each recorded check also increments its monitor's row in `check_rollups`, one row per monitor per UTC day, in the same transaction as the raw insert.

- Finished days are read from rollups; today, which is still filling up, is aggregated from raw results.
- Raw results are pruned hourly once they are older than `CHECK_RESULTS_RETENTION_DAYS` whole UTC days (default 31, enough for the monitor page's 30-day range).
- Rollups are kept for `CHECK_ROLLUPS_RETENTION_DAYS` (default 400).
- `rollups:rebuild` recomputes rollups from raw results.

## Consequences

- Long-range history is cheap and survives the pruning of raw rows.
- Anything that needs per-check detail, such as the response-time chart or the list of checks, reaches back at most as far as raw retention.
- Rollups can only be rebuilt for days that still have all their raw results. Rebuilding an older day would overwrite good totals with partial ones.
- Days are UTC days. History is not bucketed in the viewer's time zone.
- A new figure that should be shown over a long range needs a column in `check_rollups`, filled from the moment it is added.
- The rollup is updated on the write path, so a check costs one extra upsert, and concurrent checks of one monitor queue on its rollup row.
