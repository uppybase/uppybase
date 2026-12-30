#!/usr/bin/env bash
# Refuses an image with a serious vulnerability that an update would solve: .github/scripts/scan-image.sh <image>
#
# Debian has many reports without a fix. Those are left out, since nobody can act on them.
set -euo pipefail

# The scanner runs in a container without the job's token, and is pinned to what this tag held on 2026-12-30.
trivy=aquasec/trivy:0.77.0@sha256:6c905f47039ccead7e05e9c452b9a880e02d5a410d7eb6b70fa71fd9f7f54a36

# Without a platform the scanner looks for amd64, also on arm64.
docker run --rm --network host "$trivy" image --quiet --scanners vuln --ignore-unfixed \
    --platform "linux/$(docker version --format '{{.Server.Arch}}')" \
    --severity HIGH,CRITICAL --exit-code 1 "$1"
echo "No serious vulnerability in $1 that an update would solve."
