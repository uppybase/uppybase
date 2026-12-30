#!/usr/bin/env bash
# Installs an image the way people do, with install.sh, and checks that uppybase really works:
#
#   .github/scripts/try-install.sh <image>            a new installation
#   .github/scripts/try-install.sh <image> v1.2.3     an upgrade of that release, with data in it
#
# compose.yaml comes from the commit the image was built from. For an image without that label, set
# UPPYBASE_REPOSITORY_RAW_URL, such as to file://$PWD for the one in this checkout.
#
# It runs in a temporary directory under a Compose project of its own and removes both afterwards.
set -euo pipefail

image="${1:?Pass the image to try, such as ghcr.io/uppybase/uppybase:1.2.3}"
from="${2:-}"

checkout="$(cd "$(dirname "$0")/../.." && pwd)"
directory="$(mktemp -d)"
export COMPOSE_PROJECT_NAME=uppybase-try
export UPPYBASE_DIR="$directory/uppybase"
export UPPYBASE_PORT="${UPPYBASE_PORT:-18999}"
export UPPYBASE_URL="http://localhost:$UPPYBASE_PORT"

say() { printf '\n\033[1m--- %s\033[0m\n' "$*"; }
fail() { printf '\033[31mFailed:\033[0m %s\n' "$*" >&2; exit 1; }
compose() { docker compose --project-directory "$UPPYBASE_DIR" "$@"; }
sql() { compose exec -T postgres psql -U uppybase -d uppybase -tAc "$1"; }

clean_up() {
    status=$?
    if [ -f "$UPPYBASE_DIR/compose.yaml" ]; then
        if [ "$status" -ne 0 ]; then
            compose ps --all || true
            compose logs --tail 60 app worker scheduler migrate || true
        fi
        compose down --volumes --remove-orphans >/dev/null 2>&1 || true
    fi
    rm -rf "$directory"
    exit "$status"
}
trap clean_up EXIT

# The page itself, and the scripts it loads: without those the page stays blank.
check_page() {
    local html script scripts
    html="$(curl -fsS -b "$directory/cookies" -c "$directory/cookies" "$UPPYBASE_URL$1")" || fail "$1 does not load."
    # Inertia puts the page in the HTML as JSON, which writes / as \/. 134 is the backslash.
    tr -d '\134' <<<"$html" | grep -F "$2" >/dev/null || fail "$1 does not show $2."
    scripts="$(grep -oE '/build/assets/[^"]+\.js' <<<"$html" | sort -u)" || fail "$1 loads no scripts."
    for script in $scripts; do
        curl -fsS -o /dev/null "$UPPYBASE_URL$script" || fail "$1 loads $script, which is not there."
    done
}

sign_in() {
    local token
    rm -f "$directory/cookies"
    curl -fsS -o /dev/null -c "$directory/cookies" "$UPPYBASE_URL/login"
    token="$(awk '$6 == "XSRF-TOKEN" { print $7 }' "$directory/cookies" | sed 's/%3D/=/g; s/%2B/+/g; s/%2F/\//g')"
    curl -fsS -o /dev/null -b "$directory/cookies" -c "$directory/cookies" -H "X-XSRF-TOKEN: $token" \
        --data-urlencode email=test@example.com --data-urlencode password=password "$UPPYBASE_URL/login" \
        || fail "Signing in does not work."
}

add_data() {
    compose exec -T app uppybase db:seed --force
    compose exec -T app uppybase db:seed demo --force
}

# A new result needs the scheduler, the queue, the worker and the database, so it proves all four.
wait_for_a_check() {
    local since
    since="$(sql 'SELECT now()')"
    for _ in $(seq 60); do
        [ "$(sql "SELECT count(*) FROM check_results WHERE checked_at > ('$since'::timestamptz AT TIME ZONE 'UTC')")" -gt 0 ] && return
        sleep 3
    done
    fail "No monitor was checked within three minutes."
}

if [ -n "$from" ]; then
    say "Installing $from"
    release="https://raw.githubusercontent.com/uppybase/uppybase/$from"
    curl -fsSL "$release/install.sh" -o "$directory/install.sh"
    UPPYBASE_REPOSITORY_RAW_URL="$release" UPPYBASE_IMAGE="ghcr.io/uppybase/uppybase:${from#v}" sh "$directory/install.sh"
    add_data
    # Upgrading must not depend on the monitors standing still, so only what was there before is counted.
    counts="SELECT (SELECT count(*) FROM users), (SELECT count(*) FROM monitors), (SELECT count(*) FROM check_rollups WHERE day < current_date - 1), (SELECT count(*) FROM status_pages)"
    before="$(sql "$counts")"

    say "Upgrading to $image"
    sed -i.bak "s|^UPPYBASE_IMAGE=.*|UPPYBASE_IMAGE=$image|" "$UPPYBASE_DIR/.env"
    sh "$checkout/install.sh"
    backup="$(find "$UPPYBASE_DIR/backups" -name 'before-upgrade-*.dump' | head -n 1)"
    [ -n "$backup" ] || fail "The upgrade made no backup."
    compose exec -T postgres pg_restore --list <"$backup" | grep -F 'TABLE DATA public monitors' >/dev/null \
        || fail "The backup from before the upgrade does not hold the monitors."
    after="$(sql "$counts")"
    [ "$before" = "$after" ] || fail "The upgrade changed the data: users, monitors, days of history and pages were $before and are $after."
else
    say "Installing $image"
    UPPYBASE_IMAGE="$image" sh "$checkout/install.sh"
    check_page /setup auth/Setup
    add_data
fi

say "Checking that it works"
check_page /login auth/Login
sign_in
check_page /monitors "Marketing site"
check_page /status/demo "Example status"
wait_for_a_check

say "Works: ${from:+upgrade from $from to }$image"
