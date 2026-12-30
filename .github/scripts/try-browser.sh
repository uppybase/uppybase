#!/usr/bin/env bash
# Installs an image with install.sh and runs the browser tests against it: .github/scripts/try-browser.sh <image>
#
# Set UPPYBASE_REPOSITORY_RAW_URL for an image without labels, as with try-install.sh. It runs in a temporary
# directory under a Compose project of its own and removes both afterwards.
set -euo pipefail

image="${1:?Pass the image to try, such as ghcr.io/uppybase/uppybase:1.2.3}"

checkout="$(cd "$(dirname "$0")/../.." && pwd)"
directory="$(mktemp -d)"
export COMPOSE_PROJECT_NAME=uppybase-browser
export UPPYBASE_DIR="$directory/uppybase"
export UPPYBASE_PORT="${UPPYBASE_PORT:-18998}"
export UPPYBASE_URL="http://localhost:$UPPYBASE_PORT"

clean_up() {
    status=$?
    if [ -f "$UPPYBASE_DIR/compose.yaml" ]; then
        [ "$status" -eq 0 ] || docker compose --project-directory "$UPPYBASE_DIR" logs --tail 60 app worker scheduler || true
        docker compose --project-directory "$UPPYBASE_DIR" down --volumes --remove-orphans >/dev/null 2>&1 || true
    fi
    rm -rf "$directory"
    exit "$status"
}
trap clean_up EXIT

UPPYBASE_IMAGE="$image" sh "$checkout/install.sh"
cd "$checkout"
npx playwright test
