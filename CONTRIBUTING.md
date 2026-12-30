# Contributing to uppybase

Bug reports and feature requests are welcome in the [issues](https://github.com/uppybase/uppybase/issues). For a larger change, open an issue first so we can agree on the approach before you write the code.

Please do not report a security problem in a public issue. Report it privately through [GitHub's security advisories](https://github.com/uppybase/uppybase/security/advisories/new) instead.

## Running it locally

You need Rust 1.99 or newer, Node.js and PostgreSQL. With the defaults in `.env.example` the queue, cache and sessions use the database, so Redis is optional.

```shell
cp .env.example .env        # then set the database settings
cargo run -- key:generate
cargo run -- migrate
npm install
npm run dev
```

`npm run dev` starts the server, the queue worker, the scheduler and Vite together, and restarts them when the code changes. Open `<APP_URL>/setup` to create the admin account.

To get monitors with 30 days of history to look at instead, run `cargo run -- db:seed` and `cargo run -- db:seed demo`.

## Before you open a pull request

```shell
cargo fmt
cargo clippy --all-targets
cargo test
npm run check
npm run types:check
```

[AGENTS.md](AGENTS.md) describes the layout of the code and its conventions. One of them matters more than the rest: never edit a migration that is already on `main`. A schema change is always a new file in `database/migrations/`, because installed databases have run the existing files and will not run them again. CI refuses a pull request that does. If an edit leaves the schema exactly as it was, such as a renamed type after a framework upgrade, end a commit message with `Changes-migrations: <why>`.

The reasons behind the larger choices are written down in [docs/adr](docs/adr/README.md). If your change makes or reverses one of those, add a record there.

That is all a pull request needs. Leave the version in `Cargo.toml` alone: the maintainers decide when a release goes out and what number it gets.

## Releasing

This part is for maintainers. Set the new version in `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, commit, and push a tag with the same number:

```shell
git tag v1.2.3
git push origin v1.2.3
```

The [release workflow](.github/workflows/release.yml) builds the image for amd64 and arm64, publishes it, and creates the GitHub release with the Linux builds and generated notes. A tag with a suffix, such as `v1.3.0-rc.1`, becomes a pre-release and leaves `:latest` alone.
