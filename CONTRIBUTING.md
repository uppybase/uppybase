# Contributing to uppybase

Bug reports, feature requests and questions are welcome in the [issues](https://github.com/uppybase/uppybase/issues). For a larger change, open an issue first so we can agree on the approach before you write the code.

Please do not report a security problem in a public issue. Report it privately through [GitHub's security advisories](https://github.com/uppybase/uppybase/security/advisories/new) instead.

It can take a while before you get an answer. After two weeks without one, a reminder is welcome.

## Finding something to do

You don't have to write code: trying a release candidate, answering a question or improving the README helps as much. These labels say where an issue stands:

| Label | Meaning |
| --- | --- |
| `good first issue` | Small and clearly described, for a first contribution |
| `help wanted` | Agreed on, and free for anyone to pick up |
| `bug` | Something doesn't work as it should |
| `enhancement` | An idea for something new. Ask before you build it |
| `question` | Someone wants to know something. Answers are welcome from everybody |

Say in the issue that you are working on it, so nobody does the same work twice.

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

The command-line client in `cli/` is a crate of its own. After a change there, or to `resources/openapi.json`, run `cargo fmt`, `cargo clippy --all-targets` and `cargo test` in that directory too.

[AGENTS.md](AGENTS.md) describes the layout of the code and its conventions. One of them matters more than the rest: never edit a migration that is already on `main`. A schema change is always a new file in `database/migrations/`, because installed databases have run the existing files and will not run them again. CI refuses a pull request that does. If an edit leaves the schema exactly as it was, such as a renamed type after a framework upgrade, end a commit message with `Changes-migrations: <why>`.

The reasons behind the larger choices are written down in [docs/adr](docs/adr/README.md). If your change makes or reverses one of those, add a record there.

The title of your pull request becomes the commit on `main` and a line in the release notes. Write it for someone who runs uppybase, starting with a verb: "Show when a certificate expires" rather than "Fix #12" or "Update monitor.rs".

That is all a pull request needs. Leave the version in `Cargo.toml` alone: the maintainers decide when a release goes out and what number it gets.

A change to the Docker image, `compose.yaml` or `install.sh` can be tried the way CI does it, with Docker running. This installs the image in a temporary directory, checks that it works and removes it again:

```shell
docker build -t localhost:5001/uppybase:try .
docker run -d --name registry -p 5001:5000 registry:3
docker push localhost:5001/uppybase:try
export UPPYBASE_REPOSITORY_RAW_URL="file://$PWD"
.github/scripts/try-install.sh localhost:5001/uppybase:try          # a new installation
.github/scripts/try-install.sh localhost:5001/uppybase:try v0.9.3   # an upgrade of 0.9.3
.github/scripts/try-browser.sh localhost:5001/uppybase:try          # the browser tests
```

The browser tests in `tests/browser` follow one story: set up, sign in, add a monitor, see an outage, publish a status page, open every page. Keep them that small and test details in Rust. They need a browser: run `npx playwright install chromium` once, or set `BROWSER_CHANNEL=chrome` to use the one you have.

## Branches

Everything goes to `main` through a pull request from a short branch, and is squashed into one commit there. A name such as `feature/mail-log`, `fix/ping-timeout` or `docs/backups` says what to expect, but any name will do. Keep `main` ready to release: what is not finished stays in its pull request.

## Releasing

This part is for maintainers. [ADR 0029](docs/adr/0029-releases-come-from-main-and-are-tried-first.md) says why it works like this.

**Pick the number.** Until 1.0, the middle number goes up for new features, a change to the database or anything people have to do by hand. The last number goes up for fixes and updated libraries.

**Start with a release candidate**, such as `1.3.0-rc.1`, when the release changes the database, `compose.yaml` or `install.sh`, or brings a large feature. Try it with a copy of real data first, with [`try.sh`](README.md#trying-a-version-first). Then let it run on a real server for at least a day, and a week for a large feature. From then on only fixes go in. Other releases can go out directly.

1. Open a pull request that sets the version in `Cargo.toml` and `cli/Cargo.toml`, with `cargo check` in both directories so that each `Cargo.lock` follows, and adds the notes as `docs/releases/1.3.0.md`. [The template](docs/releases/README.md) says what belongs in them. A candidate can do without notes.
2. Merge it, then tag that commit on `main`:

    ```shell
    git switch main && git pull
    git tag v1.3.0
    git push origin v1.3.0
    ```

3. Follow the [release workflow](.github/workflows/release.yml). It waits for CI, builds the image and the Linux builds, installs and upgrades them, and only then publishes the image and the GitHub release. A candidate becomes a pre-release and leaves `latest` alone.
4. Upgrade a server of your own and look at it before you tell others.

To try all this without publishing anything, start the workflow by hand from the Actions tab.

**To try something without a release**, use the image `edge`, which follows `main`. For work that is not merged yet, start the [Edge workflow](.github/workflows/edge.yml) on its branch: `feature/mail-log` becomes the image `preview-feature-mail-log`. Its migrations can still change, so only run it on a server you can do without.

**When a step fails**, nothing was published before "Image tags". Run the failed jobs again if the cause was outside uppybase, such as a download. Otherwise fix it on `main` and release the next number. Never move a tag or replace a published version.

**An urgent fix while `main` already holds work for the next version** gets a branch from the last release:

```shell
git push origin 'v1.2.3^{commit}:refs/heads/release/1.2'
git fetch origin
git switch -c fix/for-1.2 origin/release/1.2
git cherry-pick <the fix on main>
```

Set the version and add the notes there too, and open a pull request to `release/1.2`: like `main`, it takes nothing else. Then tag the merged commit on `release/1.2`. `latest` stays with the highest version. Add the notes to `main` as well.
