# 0029. Releases come from `main` and are tried before they are published

- Status: Accepted
- Date: 2026-12-30

## Context

A pushed tag was all a release needed. Nobody checked whether CI had passed, and the Docker image was started for the first time by the people who installed it. The first two candidates of 0.10.0 were tagged on a feature branch on which CI had never run. Upgrades were not tested either, although [0002](0002-forward-only-migrations.md) already noted that a broken upgrade is invisible in tests, which start from an empty database.

People who self-host upgrade to `latest` without looking, and a version that changed the database cannot simply be undone. A bad release therefore costs more than a late one.

## Decision

- **There is one long-lived branch, `main`**, and it can always be released. Work reaches it through short branches and pull requests. There is no `develop`: with few maintainers it only means merging everything twice.
- **A `release/0.9` branch exists only when it is needed**, for an urgent fix to a version while `main` already holds work for the next. The fix lands on `main` first and is cherry-picked.
- **A tag belongs on `main` or a `release/*` branch**, pre-releases included, on a commit that passed CI.
- **The release workflow installs and upgrades before it publishes.** The image exists only by its digest until a new installation and an upgrade of the last release, with data in it, have worked on both architectures.
- **`latest` is the highest stable version**, not the one released last.
- **People write the release notes**, in `docs/releases`, before the release. Tools such as release-please derive them from commits, which say what was changed and not what someone has to do before upgrading.
- **A published version is never replaced.** When it is broken, the next patch fixes it.

## Consequences

- Trying out a large feature on a real server means merging it first. What is not ready for that stays in its pull request.
- A migration is fixed as soon as a pre-release has carried it, because someone may have installed it.
- A release takes longer, as it waits for CI and for the trial installations.
- When a trial fails, the tag exists and the release does not. Run the workflow again if the cause was outside uppybase; otherwise fix it and use the next number.
- Only the upgrade from the last stable release is tried, not from every older one.
- The installer takes `compose.yaml` from the commit the image was built from, so `main` can move on between releases.
