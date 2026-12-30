<!-- The title becomes a line in the release notes: say what changes for someone who runs uppybase. -->

## What changes

<!-- What this does and why. Link the issue it belongs to, such as "Closes #12". -->

## How it was tested

<!-- The tests you added or the steps you took by hand. -->

## Checklist

- [ ] `cargo fmt`, `cargo clippy --all-targets` and `cargo test` pass
- [ ] `npm run check` and `npm run types:check` pass
- [ ] A schema change is a new file in `database/migrations/`; no existing migration is edited
- [ ] The README or `resources/openapi.json` is updated if behaviour or the API changed
