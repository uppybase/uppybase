# 0042. Tools around uppybase have a repository and version of their own

- Status: Accepted
- Date: 2026-12-31

## Context

Besides `uppy` there is an Ansible collection and a GitHub Action that installs `uppy`, and a Terraform provider may follow. Each could live in this repository or in one of its own. The places they are found in have a say in that: Ansible Galaxy wants the collection at the top of a checkout of a set name, GitHub reads an action from the tags of its own repository, and the Terraform registry wants one repository per provider, with tags such as `v1.2.3`. Here such a tag is a release of the server.

## Decision

- **`uppy` stays in `cli/`** and has the version of the server, as [0041](0041-uppy-is-a-thin-client-in-a-crate-of-its-own.md) says. Its schema and tests come from the same commit as the API.
- **Everything else gets a repository of its own**: `ansible-collection-uppybase` and `setup-uppy`.
- **Each has a version of its own**, by semantic versioning. A fix in a playbook module does not need a release of the server, and a release of the server does not need one of the tools.
- **They speak to the server through `/api/v1` only** and pass on what they do not know. The server compares and judges, and names its version when it refuses a field, see [0040](0040-a-configuration-is-applied-as-one-document.md). So there is no table of versions that belong together, only the oldest server a tool works with.
- **The collection is GPL-3.0-or-later**, as Ansible asks of its modules. That is one more reason to keep it out of this repository, which is MIT.
- **`setup-uppy` has no `latest`.** A workflow names the version of `uppy` it wants, as one that changes monitors should not change by itself. The action checks the checksum and that the release workflow of this repository built the file. The tag `v1` follows its newest 1.x release.

## Consequences

- A change to `/api/v1` can break a tool without a test here failing. Treat what the tools use as a promise, and run their tests against the new version before a release that touches it.
- `setup-uppy` depends on the names of the files in a release and on `checksums.txt`. Renaming them is a breaking change for the action.
- A release of the server comes first when a tool needs something new from it.
- Issues, security reports, dependency updates and branch rules have to be set up in each repository.

## Alternatives considered

- One repository for all. A change across the API and a tool would be one pull request, but the registries need mirrors, and tags of tools and server would get in each other's way.
- One version number for everything. It is easy to explain, but gives every tool a release in which nothing changed.
