# 0043. Two-factor stays the app's own

- Status: Accepted
- Date: 2027-01-01

## Context

Two-factor was built in the app when the framework had none: codes from an authenticator app, recovery codes, and an admin who can turn it off for someone who lost their device. Since `laravel-rust` 0.6.0 the framework has two-factor of its own, and its `Authenticatable` derive treats a field named `two_factor` as the place where it keeps the secret and the recovery codes.

The two do not store the same thing. The app has four columns on `users`: the secret, the recovery codes, when it was confirmed and the last time step that was used. The framework has one encrypted column that holds everything.

More than signing in leans on the app's own version:

- A move to another server sends the secret and the recovery codes along, and the new server encrypts them again with its own key.
- Downloading the recovery key of a backup asks for a code.
- An admin can reset someone's two-factor, and that is in the log.

## Decision

Two-factor stays `support::two_factor` with the `two_factor_*` columns on `users`. The app does not add the framework's `two_factor` field and does not use `TwoFactor<User>` or the `two_factor_challenge` page of the framework.

**To confirm:** the reason is that switching gains nothing a person would notice, and costs a migration of every stored secret plus new code for moves, backups and the reset by an admin.

## Consequences

- No field on `User` may be named `two_factor`, because the framework would take it for its own.
- A code is checked through `User::redeem_two_factor_code`, which locks the row and uses the code up. New places that ask for a code call it and do not check a code themselves.
- The app keeps its own implementation of RFC 6238 and has to keep it correct itself. `tests/two_factor.rs` covers the codes, a code that is used twice and the recovery codes.
- What the framework adds to its two-factor later does not reach the app by itself.
- The `auth-and-authorization` skill describes the framework's two-factor. `AGENTS.md` says not to follow it there.

## Alternatives considered

- Moving to the framework's two-factor. Every secret would have to be read, joined with its recovery codes and encrypted again into one column, on every server at its upgrade. A move between a server before and one after that change would need to know both forms.
- Using both side by side, the framework's for signing in and the app's for the rest. Two places would then decide whether a code was already used.
