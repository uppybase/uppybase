#!/usr/bin/env bash
# Unpacks a Linux build and runs it the way the README describes, against the database in DATABASE_URL:
#
#   DATABASE_URL=postgres://... .github/scripts/try-binary.sh uppybase-1.2.3-linux-x86_64.tar.gz
set -euo pipefail

archive="$(realpath "${1:?Pass the archive to try}")"
: "${DATABASE_URL:?Set DATABASE_URL to an empty database}"
export SERVER_PORT="${SERVER_PORT:-18999}"

directory="$(mktemp -d)"
server=
clean_up() {
    [ -z "$server" ] || kill "$server" 2>/dev/null || true
    rm -rf "$directory"
}
trap clean_up EXIT

tar -xzf "$archive" -C "$directory" --strip-components 1
cd "$directory"
cp .env.example .env
APP_KEY="$(./uppybase key:generate --show | tail -n 1)"
export APP_KEY APP_ENV=production APP_DEBUG=false APP_URL="http://localhost:$SERVER_PORT"

./uppybase migrate --force
./uppybase &
server=$!

for _ in $(seq 30); do
    curl -fsS -o /dev/null "$APP_URL/up" 2>/dev/null && break
    sleep 1
done

page="$(curl -fsS "$APP_URL/setup")"
script="$(grep -oE '/build/assets/[^"]+\.js' <<<"$page" | sort -u | sed -n 1p)"
[ -n "$script" ] || { echo "The setup page loads no script." >&2; exit 1; }
curl -fsS -o /dev/null "$APP_URL$script"
echo "Works: $(basename "$archive")"
