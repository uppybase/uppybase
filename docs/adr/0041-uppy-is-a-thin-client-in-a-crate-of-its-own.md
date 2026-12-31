# 0041. uppy is a thin client in a crate of its own

- Status: Accepted
- Date: 2026-12-31

## Context

People who keep their monitors in files, or deploy from CI, each had to write a script around the API: read a file, find out what changed, wait for the rate limit, keep maintenance going and end it after an error. A client can do that once. It runs on machines that are not ours, with a key that can change everything, and often in the middle of a deploy.

## Decision

**The server compares, uppy sends and shows.** uppy joins the files, fills in secrets and sends one document. It prints the plan the server made, also kinds and actions it does not know, and sends fields it does not know along. Only `uppy validate` judges the content, with a JSON schema that a test derives from `openapi.json`.

**A crate of its own in `cli/`**, with its own lockfile and no code shared with the server. It is not a member of a workspace, because the Docker image is built from the root manifest and `src` alone and should not notice that uppy exists. It has the version of the server, which a test checks.

**Secrets only go where secrets belong.** `${env:NAME}` is filled in after the file is read, and only in the fields that the API never returns. Everything uppy prints passes one place that masks what was filled in, and the API key. The key has no option, does not follow a redirect and is not sent to ask for a version.

**In `uppy maintenance run` the command comes first.** It runs when the server is away, and its exit code is never replaced because of maintenance. What the user got wrong does stop it, before it starts. Maintenance is short and renewed, so an uppy that was killed leaves nothing silenced for long. Maintenance that somebody else finished is not started again.

**A signal reaches the command once.** Ctrl+C goes to everything in the terminal, so uppy does not pass that on, and passes on what was sent to uppy alone. Linux tells the two apart. macOS does not, so there an interrupt counts as typed when uppy is in the foreground of its terminal.

**Exit codes are a promise**: 2 only means changes, so wrong usage is 1, unlike the default of the library for arguments. In `maintenance run` uppy uses 125 to 127, as other programs that run a command do.

## Consequences

- A new field on the server works in uppy without a release of it. Only `validate` and editors need the new schema.
- A change to `openapi.json` can fail a test in `cli/`. Running it with `UPDATE_SCHEMA=1` follows the change, and a new secret field has to be added to the list by hand.
- The version is in two manifests, so a release sets both.
- YAML is read by `serde-saphyr`, pinned to one version, since a change in how it reads a value changes what people have configured. Look at its changelog before an update.
- Dependencies are updated and checked apart from those of the server.

## Alternatives considered

- Comparing in uppy, as Terraform does. The Ansible collection would need the same logic again in another language, and the plan could say something else than what happens.
- A workspace. One lockfile and one build would do, but the image would have to copy the manifest of uppy to build the server.
- `serde_yaml` and its fork `serde_yml`, which are no longer maintained.
- A process group of its own for the command, so that uppy receives Ctrl+C alone. The command could then no longer read from the terminal.
- Not running the command while the server is away. Monitoring would then stop the deploy that has to fix something.
