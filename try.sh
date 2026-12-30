#!/bin/sh
# Tries a version of uppybase on your own computer, next to anything you already run:
#
#   curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/try.sh | sh -s -- 1.3.0-rc.1
#
#   try.sh <version>                         with example data; a version is 1.2.3, latest, edge or preview-<branch>
#   try.sh <version> --backup uppybase.dump  with a copy of your own data
#   try.sh --remove                          remove it again, data included
#
# A copy of your data only shows itself: nothing is checked, sent or backed up from it. It needs the recovery
# key of the installation the backup came from (Settings, Backups) and asks for it.
#
# Only this computer can open it, on port 8787. UPPYBASE_TRY_PORT picks another one.

set -eu

# Docker Compose would put these before the settings below.
unset COMPOSE_FILE COMPOSE_PROFILES UPPYBASE_IMAGE APP_PORT POSTGRES_PASSWORD

PROJECT=uppybase-try
DIR="$HOME/.uppybase-try"
PORT="${UPPYBASE_TRY_PORT:-8787}"
URL="http://localhost:$PORT"
VERSION=""
BACKUP=""
REMOVE=""

say() { printf '\033[1m==>\033[0m %s\n' "$*"; }
fail() { printf '\033[31mError:\033[0m %s\n' "$*" >&2; exit 1; }

# This script may itself be arriving on stdin, so nothing else may read from there unless it is told to.
compose() { docker compose --project-name "$PROJECT" --project-directory "$DIR" "$@"; }
sql() { compose exec -T postgres psql -U uppybase -d uppybase -v ON_ERROR_STOP=1 -qtAc "$1" </dev/null; }

remove() {
    [ -d "$DIR" ] || return 0
    [ ! -f "$DIR/compose.yaml" ] || compose down --volumes --remove-orphans </dev/null
    rm -f "$DIR/compose.yaml" "$DIR/.env"
    rmdir "$DIR"
}

not_working() {
    compose logs --tail 50 </dev/null || true
    fail "$1 The logs above should say why. 'try.sh --remove' cleans up."
}

while [ $# -gt 0 ]; do
    case "$1" in
        --backup)
            [ $# -ge 2 ] || fail "--backup needs a file."
            BACKUP="$2"
            shift 2
            ;;
        --remove)
            REMOVE=yes
            shift
            ;;
        -*) fail "Unknown option: $1" ;;
        *)
            [ -z "$VERSION" ] || fail "Give one version."
            VERSION="${1#v}"
            shift
            ;;
    esac
done

command -v docker >/dev/null 2>&1 || fail "Docker is not installed. See https://docs.docker.com/get-started/get-docker/"
docker compose version >/dev/null 2>&1 || fail "Docker Compose v2 is not available (the 'docker compose' command)."
docker info >/dev/null 2>&1 || fail "Cannot talk to Docker. Is it running?"

if [ -n "$REMOVE" ]; then
    remove
    say "Removed"
    exit 0
fi

case "$VERSION" in
    '') fail "Which version? Give one such as 1.3.0-rc.1, or edge for the newest commit." ;;
    *[!A-Za-z0-9._-]*) fail "'$VERSION' is not a version. Give one such as 1.3.0-rc.1." ;;
esac
case "$PORT" in '' | *[!0-9]*) fail "Port must be a number, got '$PORT'." ;; esac

KEY=""
if [ -n "$BACKUP" ]; then
    [ -r "$BACKUP" ] || fail "Cannot read $BACKUP."
    [ "$(head -c 5 "$BACKUP")" = PGDMP ] || fail "$BACKUP is not a backup made by uppybase or pg_dump --format=custom."
    KEY="${UPPYBASE_TRY_KEY:-}"
    if [ -z "$KEY" ] && [ -r /dev/tty ] && [ -w /dev/tty ]; then
        printf 'Recovery key of the installation this backup came from: ' >/dev/tty
        stty -echo </dev/tty 2>/dev/null || true
        read -r KEY </dev/tty || KEY=""
        stty echo </dev/tty 2>/dev/null || true
        printf '\n' >/dev/tty
    fi
    case "$KEY" in base64:?*) ;; *) fail "A backup needs its recovery key, which starts with base64:. Find it under Settings, Backups." ;; esac
fi

IMAGE="ghcr.io/uppybase/uppybase:$VERSION"
say "Pulling $IMAGE"
docker pull "$IMAGE" </dev/null

remove
mkdir -p "$DIR"
COMMIT="$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.revision" }}' "$IMAGE")"
curl -fsSL "https://raw.githubusercontent.com/uppybase/uppybase/$COMMIT/compose.yaml" -o "$DIR/compose.yaml" \
    || fail "Could not download compose.yaml."

[ -n "$KEY" ] || KEY="$(docker run --rm "$IMAGE" key:generate --show </dev/null | tail -n 1 | tr -d '\r')"
(
    umask 077
    cat >"$DIR/.env" <<EOF
# Without this name, docker compose would act on the real installation on this computer.
COMPOSE_PROJECT_NAME=$PROJECT
APP_URL=$URL
APP_PORT=127.0.0.1:$PORT
APP_KEY=$KEY
POSTGRES_PASSWORD=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
UPPYBASE_IMAGE=$IMAGE
EOF
)

if [ -n "$BACKUP" ]; then
    say "Restoring the backup"
    compose up -d --wait postgres </dev/null
    compose exec -T postgres pg_restore -U uppybase -d uppybase --no-owner --no-privileges <"$BACKUP" \
        || fail "The backup could not be restored. 'try.sh --remove' cleans up."
    say "Bringing the data to this version"
    compose run --rm migrate </dev/null || not_working "This version could not update your data."
    # The backup says it belongs to the server that does the work. That is still the other one.
    sql "UPDATE installation SET role = 'standby'"
    [ "$(sql "SELECT count(*) FROM installation WHERE role <> 'standby'")" = 0 ] || fail "Could not put the copy on standby."
    # Only the web interface: without a worker and a scheduler nothing can leave this computer by itself.
    compose up -d app </dev/null || not_working "uppybase did not start."
else
    say "Starting uppybase"
    compose up -d </dev/null || not_working "uppybase did not start."
fi

attempts=0
until curl -fsS -o /dev/null "$URL/up" 2>/dev/null; do
    attempts=$((attempts + 1))
    [ "$attempts" -lt 90 ] || not_working "uppybase did not come up."
    sleep 2
done

if [ -n "$BACKUP" ]; then
    SIGN_IN="Sign in with your own account. This is a copy on standby: it checks and sends nothing."
else
    say "Adding example data"
    compose exec -T app uppybase db:seed --force </dev/null >/dev/null
    compose exec -T app uppybase db:seed demo --force </dev/null >/dev/null
    SIGN_IN="Sign in as test@example.com with the password: password"
fi

cat <<EOF

uppybase $VERSION is running at $URL

  $SIGN_IN

  Found something? https://github.com/uppybase/uppybase/issues
  Done with it?    curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/try.sh | sh -s -- --remove

EOF
