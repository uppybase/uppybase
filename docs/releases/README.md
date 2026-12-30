# Release notes

One file per stable release, named after its version: `0.10.0.md`. The release workflow puts it above GitHub's list of pull requests and refuses a stable release without it. Notes of 0.9.3 and older are on the [releases page](https://github.com/uppybase/uppybase/releases).

Write for the people who run uppybase, not for those who build it. Say what someone notices and what they have to do. Leave out sections with nothing in them.

```markdown
One or two sentences: what this version brings.

## Before you upgrade

- Whether it changes the database, and so whether going back needs a backup.
- Whether to re-run the install command, because `compose.yaml` changed.
- What to change by hand without Docker, for API clients or in settings.

## Security

## New

## Changed

## Fixed
```

A link needs its full address, because the text is also shown outside the repository.
