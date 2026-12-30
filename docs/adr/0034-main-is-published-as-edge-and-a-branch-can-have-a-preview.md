# 0034. `main` is published as `edge`, and a branch can have a preview

- Status: Accepted
- Date: 2026-12-30

## Context

[0029](0029-releases-come-from-main-and-are-tried-first.md) allows version tags only on `main` and `release/*`, so a feature branch can no longer be tried on a server as a release candidate. It took for granted that trying a large feature means merging it first. That puts work on `main` before anyone has seen it run, while `main` has to stay ready to release. What is on `main` could not be tried either without making a release.

## Decision

- **Every commit on `main` that passes CI becomes the image `edge`**, unless a newer commit is already there.
- **A maintainer can publish a branch as `preview-<branch>`** by starting the "Edge" workflow on it. It gets no version, no GitHub release and no signature.
- Both take the same road as a release: built for both architectures, scanned, installed and used to upgrade the last release before they get their name.
- `latest` and the version tags stay with releases.

## Consequences

- These images move and carry the version number of the last release, so they are for trying things out and not for a server people depend on.
- A migration in a preview can still change before it is merged. A server that ran it may have to be restored from a backup, so a preview belongs on a server that can be missed. Once `edge` has carried a migration it is on `main` and fixed, see [0002](0002-forward-only-migrations.md).
- Old previews stay in the registry until someone deletes them.
