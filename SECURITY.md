# Security policy

## Supported versions

uppybase is in beta. Security fixes go into the newest release only, so upgrade to it before you report a problem.

## Reporting a vulnerability

Please do not report a security problem in a public issue. Report it privately through [GitHub's security advisories](https://github.com/uppybase/uppybase/security/advisories/new).

Say which version you run, how to reproduce the problem and what someone could do with it. You get an answer within a week. Once a fix is released, the advisory is published and credits you, unless you would rather stay unnamed.

## Checking a release

Releases after 0.10.0 are signed by the workflow that built them. With the [GitHub CLI](https://cli.github.com) you can check that an image or a Linux build comes from this repository:

```bash
gh attestation verify oci://ghcr.io/uppybase/uppybase:latest --repo uppybase/uppybase
gh attestation verify uppybase-*-linux-x86_64.tar.gz --repo uppybase/uppybase
```

The image also comes with a list of the system packages in it, the SBOM: `docker buildx imagetools inspect ghcr.io/uppybase/uppybase:latest --format '{{ json .SBOM }}'`. The crates and npm packages are in `Cargo.lock` and `package-lock.json`.
