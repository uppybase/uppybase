# Laravel for Rust Application

This is a full-stack Laravel for Rust application with an Inertia + React + TypeScript + Tailwind frontend.

## Project Layout

- `src/app.rs` — Application configuration (`Application::configure()`), migrations, auth, routing, and middleware.
- `src/routes/` — Route definitions (`web.rs`, `api.rs`, `channels.rs`).
- `src/http/handlers/` — Request handlers organized by resource.
- `src/http/middleware/` — Application middleware (including `HandleInertiaRequests`).
- `src/models/` — Database models and factories.
- `src/config/` — Application configuration structs.
- `src/console/` — Console commands.
- `src/events/` & `src/listeners/` — Application events and listeners.
- `database/migrations/` — SQL migrations.
- `resources/js/pages/` — Inertia React page components.
- `cli/` — `uppy`, the command-line client: a crate of its own with its own lockfile, so run its cargo commands there.
- `tests/` — Feature and direct component tests (`#[laravel::test]`).
- `docs/adr/` — Architecture decision records: what was decided, why, and what follows from it.
- `docs/releases/` — Release notes per version, written before the release (see `CONTRIBUTING.md`, "Releasing").

## Commands

- Run tests: `cargo test` (filter by name, e.g. `cargo test posts`)
- Run app commands: `laravel <command>` (e.g. `laravel route:list`, `laravel list`, `laravel migrate`), or `cargo run -- <command>` if the `laravel` CLI is not installed
- Lint Rust: `cargo clippy --all-targets`
- Format Rust: `cargo fmt`
- Typecheck frontend: `npm run types:check`
- Lint/format frontend: `npm run check` / `npm run check:fix`
- Browser tests against a Docker image: `.github/scripts/try-browser.sh <image>`
- Build frontend assets: `npm run build` (or `npm run build:ssr` for SSR)

## Conventions

- Check the installed framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version.
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Read the decision records in `docs/adr/` before changing an area they cover, and do not undo a recorded decision in passing. When a change makes or reverses a choice that is expensive to undo (storage, data model, security boundaries, deployment, how a figure such as uptime is defined), add a new ADR in the same change as described in `docs/adr/README.md`; never rewrite an accepted one.
- API keys and two-factor are the app's own, not the framework's. API keys are `models::ApiKey` behind the `ApiKeys` request guard, because a team key belongs to no user and a maintenance key has its own access (ADR 0036); the framework's personal access tokens (`PersonalAccessToken`, `auth.tokens()`, `RequireScopes`) always belong to a user and cannot replace them. Two-factor is `support::two_factor` with the `two_factor_*` columns on `users` (ADR 0043); do not add the framework's `two_factor` field or `TwoFactor<User>`. The `auth-and-authorization` skill describes the framework's versions of both: do not follow it there.
- Never edit or delete a migration that is already on `main`. A schema change is always a new file in `database/migrations/`, even for one column on a table created yesterday: installed databases have run the existing files and will not run them again, so a column added to an old migration never reaches them and the upgrade fails with a 500. Do not fold or squash migrations by hand either.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Log what people do and what the app notices. An action, a change to the setup or an important event gets a variant in `actions::logs::Event`, one `logs::record(..)` call where it happens, and a sentence under `logs.events` in the locale file; `tests/logs.rs` fails when the sentence is missing. Things the app does itself say `.by_system()`. Never pass a whole model or request to `.with(..)`, only plain facts, and do not log reads or single checks.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `database-and-models` — Models, typed queries, relationships, forward-only migrations, schema builder, and factories.
- `validation-and-input` — Typed request bodies (`Valid<T>`), query structs (`Query<T>`), authorization hooks, and custom rules.
- `auth-and-authorization` — Session/request authentication, auth pages, two-factor authentication, personal access tokens, password confirmation, `#[policy]` structs, and permission checks.
- `queues-and-workflows` — Queued jobs, durable workflows, events, listeners, and scheduled tasks.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
- `inertia-frontend` — Building Inertia v3 + React + TypeScript pages, forms, shared props, and Vite Plus assets.
- `upgrading-laravel-rust` — Upgrading `laravel-rust` to a newer release: reading the bundled upgrade guide, applying the breaking changes, and verifying.
- `ai-sdk` — Agents, tools, structured output, streaming, embeddings, and classification with `laravel::ai`; the `ai` feature is not enabled in this app.
