#!/usr/bin/env bash
# Prints the stable release this commit builds on, which is the one people upgrade from.
#
# A tag exists before its image does, and stays when the release was refused. So this takes the newest tag that
# has an image, and never the tag of the commit itself. Needs the full history and all tags.
set -euo pipefail

for tag in $(git tag --merged HEAD^ --list 'v*' --sort=-version:refname | grep -v -- -); do
    if docker manifest inspect "ghcr.io/uppybase/uppybase:${tag#v}" >/dev/null 2>&1; then
        echo "$tag"
        exit
    fi
done

echo "No published release found before this commit." >&2
exit 1
