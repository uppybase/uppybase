#!/usr/bin/env bash
# Installs an image with install.sh and manages it with uppy: .github/scripts/try-uppy.sh <image> <uppy>
#
# The tests of uppy use a server that is made up; this shows that it and the real one understand each other.
# Set UPPYBASE_REPOSITORY_RAW_URL for an image without labels, as with try-install.sh. It runs in a temporary
# directory under a Compose project of its own and removes both afterwards.
set -euo pipefail

image="${1:?Pass the image to try, such as ghcr.io/uppybase/uppybase:1.2.3}"
uppy="$(realpath "${2:?Pass the uppy to try, such as cli/target/release/uppy}")"

checkout="$(cd "$(dirname "$0")/../.." && pwd)"
directory="$(mktemp -d)"
export COMPOSE_PROJECT_NAME=uppybase-uppy
export UPPYBASE_DIR="$directory/uppybase"
export UPPYBASE_PORT="${UPPYBASE_PORT:-18997}"
export UPPYBASE_URL="http://localhost:$UPPYBASE_PORT"

say() { printf '\n\033[1m--- %s\033[0m\n' "$*"; }
fail() { printf '\033[31mFailed:\033[0m %s\n' "$*" >&2; exit 1; }
compose() { docker compose --project-directory "$UPPYBASE_DIR" "$@"; }

clean_up() {
    status=$?
    if [ -f "$UPPYBASE_DIR/compose.yaml" ]; then
        [ "$status" -eq 0 ] || compose logs --tail 60 app worker scheduler || true
        compose down --volumes --remove-orphans >/dev/null 2>&1 || true
    fi
    rm -rf "$directory"
    exit "$status"
}
trap clean_up EXIT

# Runs uppy, shows what it says and checks how it ends: 1 for an error, 2 for changes, 3 for a conflict.
expect() {
    local wanted="$1" ended=0
    shift
    "$uppy" "$@" >"$directory/said" 2>&1 || ended=$?
    cat "$directory/said"
    [ "$ended" -eq "$wanted" ] || fail "uppy $* ended with $ended instead of $wanted."
}
says() { grep -F -- "$1" "$directory/said" >/dev/null || fail "uppy does not say: $1"; }
no_changes() { expect 0 plan --detailed-exitcode -f "$1" "${@:2}"; }

say "Installing $image"
UPPYBASE_ADMIN_EMAIL=test@example.com UPPYBASE_ADMIN_PASSWORD=password UPPYBASE_IMAGE="$image" \
    sh "$checkout/install.sh"
UPPYBASE_API_KEY="$(compose exec -T app uppybase api-key:create uppy --access write --lifetime 30_days </dev/null)"
export UPPYBASE_API_KEY WEBHOOK=https://hooks.example.com/planted-secret
expect 0 version
says "$UPPYBASE_URL"

say "Setting it up from files"
mkdir "$directory/files"
cat >"$directory/files/uppy.yaml" <<'YAML'
version: 1
scope: production
notification_channels:
  - { key: chat, name: Chat, kind: slack, webhook_url: "${env:WEBHOOK}" }
maintenance_windows:
  - key: backup
    title: Backup
    selector: { tags: [database] }
    recurrence: { frequency: daily, start_time: "02:00", duration_minutes: 30, timezone: Europe/Amsterdam }
YAML
cat >"$directory/files/shop.yaml" <<'YAML'
version: 1
monitors:
  - { key: shop, name: Shop, group: Shop, tags: [web], probe: { type: http, url: "http://app:8000/up" } }
  - { key: database, name: Database, tags: [database], probe: { type: tcp, host: postgres, port: 5432 } }
services:
  - { key: webshop, name: Webshop, roles: [{ kind: front_door, monitors: [{ key: shop }] }] }
status_pages:
  - { key: status, name: Status, slug: status, published: true, services: [{ key: webshop }] }
YAML
expect 0 validate -f "$directory/files"
expect 2 plan --detailed-exitcode -f "$directory/files"
expect 0 apply --yes -f "$directory/files"
no_changes "$directory/files"

say "Writing it down again"
expect 0 export --scope production
if grep -F planted-secret "$directory/said"; then fail "The export has a secret in it."; fi

say "Changing one thing and leaving one out"
sed -i.bak -e 's/name: Database/name: Main database/' "$directory/files/shop.yaml"
sed -i.bak -e '/key: status,/d' -e 's/^status_pages:/status_pages: []/' "$directory/files/shop.yaml"
rm "$directory/files/shop.yaml.bak"
expect 3 apply --yes --prune=delete -f "$directory/files"
says "allow-empty"
expect 0 apply --yes --prune=delete --allow-empty status_pages -f "$directory/files"
says "Main database"
says "1 pruned"
no_changes "$directory/files"

say "Refusing what the server does not know"
sed -i.bak -e 's/key: shop,/key: shop, regions: [eu],/' "$directory/files/shop.yaml"
rm "$directory/files/shop.yaml.bak"
expect 1 plan -f "$directory/files"
says "regions: Unknown field."
says "This is uppybase"

say "Holding alerts back around a command"
expect 0 maintenance run --tag web -- echo deployed
says "deployed"
expect 7 maintenance run --tag web -- sh -c 'exit 7'

say "uppy and $image understand each other"
