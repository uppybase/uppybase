# 0004. Primary keys are UUID v7

- Status: Accepted
- Date: 2026-12-02

## Context

The first tables used auto-increment integer ids. Ids appear in dashboard URLs and in the REST API, where a sequential number can be guessed and reveals how many monitors or users an installation has. A random UUID fixes that, but scatters inserts across the primary key index, and `check_results` is by far the largest and most insert-heavy table.

## Decision

Every id and foreign key is a UUID v7, a UUID whose leading bits are a timestamp. The switch was made before the first release, by editing the then-unreleased migrations.

## Consequences

- Ids are not guessable and do not reveal how many monitors or users an installation has.
- New ids sort after older ones, so inserts stay at the end of the primary key index, as they did with integers.
- Ids are 16 bytes instead of 8, in every table and every index that carries one.
- Ids are long in URLs, and an id reveals roughly when its row was created.
- New tables follow suit; mixing integer and UUID keys is not an option anymore.

## Alternatives considered

- **Auto-increment integers.** Smaller and shorter, but guessable, and they leak counts.
- **UUID v4.** Not guessable either, but random, so every insert into `check_results` lands somewhere else in the index.
