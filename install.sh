#!/bin/sh
# Installs uppybase with Docker Compose:
#
#   curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh
#
# Settings (all optional, as environment variables):
#   UPPYBASE_DIR     where to install                 (default: $HOME/uppybase)
#   UPPYBASE_PORT    host port for the web interface  (default: 8000)
#   UPPYBASE_URL     public URL people open           (default: http://localhost:<port>)
#   UPPYBASE_IMAGE   Docker image to run              (default: ghcr.io/uppybase/uppybase:latest)
#   UPPYBASE_SOURCE  path to a uppybase checkout: build the image from it instead of pulling
#
# To create the first admin without opening /setup (set both; nothing happens once someone has an account):
#   UPPYBASE_ADMIN_EMAIL     the address the admin signs in with
#   UPPYBASE_ADMIN_PASSWORD  their password
#   UPPYBASE_ADMIN_NAME      the name the team sees      (default: Admin)
#
# Moving an existing installation to this server:
#
#   curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh -s -- --move-from https://old.example.com
#
# Prepare the move on the old server first (Settings, Move server); this asks for its pairing code.
# The new server copies everything and stands by until you let it take over.
#
# Running it again upgrades: it keeps your settings, backs up the database, and when something fails it
# says how to go back. Options, after "sh -s --":
#
#   --version 1.2.3  go to this version and stay on it; "latest" follows the newest release again
#   --no-backup      upgrade without the backup

set -eu

REPOSITORY_URL="https://github.com/uppybase/uppybase"
REPOSITORY_RAW_URL="${UPPYBASE_REPOSITORY_RAW_URL:-}"
INSTALL_DIR="${UPPYBASE_DIR:-$HOME/uppybase}"
SOURCE="${UPPYBASE_SOURCE:-}"
MOVE_FROM="${UPPYBASE_MOVE_FROM:-}"
ADMIN_EMAIL="${UPPYBASE_ADMIN_EMAIL:-}"
VERSION=""
WITH_BACKUP=yes

say() { printf '\033[1m==>\033[0m %s\n' "$*"; }
fail() { printf '\033[31mError:\033[0m %s\n' "$*" >&2; exit 1; }

# Prompts read from the terminal because stdin is this script when piped from curl.
ask() {
    if [ -r /dev/tty ] && [ -w /dev/tty ]; then
        printf '%s [%s]: ' "$1" "$2" >/dev/tty
        read -r answer </dev/tty || answer=""
        printf '%s\n' "${answer:-$2}"
    else
        printf '%s\n' "$2"
    fi
}

# The same, without showing what is typed.
ask_secret() {
    [ -r /dev/tty ] && [ -w /dev/tty ] || return 0
    printf '%s: ' "$1" >/dev/tty
    stty -echo </dev/tty 2>/dev/null || true
    read -r answer </dev/tty || answer=""
    stty echo </dev/tty 2>/dev/null || true
    printf '\n' >/dev/tty
    printf '%s\n' "$answer"
}

random_hex() {
    od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'
}

env_value() {
    sed -n "s/^$1=//p" "$INSTALL_DIR/.env" | tail -n 1 | sed 's/^"\(.*\)"$/\1/'
}

image_label() {
    docker image inspect --format "{{ index .Config.Labels \"org.opencontainers.image.$1\" }}" "$IMAGE" 2>/dev/null || true
}

set_image() {
    (umask 077 && { grep -v '^UPPYBASE_IMAGE=' .env || true; printf 'UPPYBASE_IMAGE=%s\n' "$1"; } >.env.new)
    # Written into the same file, which keeps its owner and permissions.
    cat .env.new >.env
    rm -f .env.new
}

# This script may itself be arriving on stdin, so nothing else may read from there.
in_postgres() { docker compose exec -T postgres "$@" </dev/null; }

migrations_run() {
    in_postgres psql -U uppybase -d uppybase -tAc 'SELECT count(*) FROM migrations' 2>/dev/null || true
}

back_up() {
    say "Backing up the database"
    BACKUP="backups/before-upgrade-$(date -u +%Y%m%d-%H%M%S).dump"
    (umask 077 && mkdir -p backups && in_postgres pg_dump -U uppybase -d uppybase -Fc >"$BACKUP.part") || {
        rm -f "$BACKUP.part"
        fail "The backup failed, so nothing was upgraded. The message above says why; --no-backup upgrades without one."
    }
    mv "$BACKUP.part" "$BACKUP"
    say "Saved $INSTALL_DIR/$BACKUP (the last three are kept)"
    find backups -name 'before-upgrade-*.dump' | sort -r | tail -n +4 | while read -r old; do rm -f "$old"; done
}

# Says what went wrong and, after an upgrade, how to return to the version that worked.
not_working() {
    docker compose ps --all
    docker compose logs --tail 50
    [ -n "$PREVIOUS_IMAGE" ] || fail "$1 The logs above should say why; run 'docker compose logs' in $INSTALL_DIR for more."

    after="$(migrations_run)"
    {
        printf '\nTo go back to the version you had, in %s:\n\n' "$INSTALL_DIR"
        printf '  1. Set this in .env:\n       UPPYBASE_IMAGE=%s\n' "$PREVIOUS_IMAGE"
        printf '  2. Run:\n'
        [ -z "$COMPOSE_CHANGED" ] || printf '       cp compose.yaml.bak compose.yaml\n'
        if [ -n "$after" ] && [ "$after" = "$MIGRATIONS_BEFORE" ]; then
            printf '       docker compose up -d\n\nThe upgrade did not change the database, so you lose nothing.\n\n'
        elif [ -n "$BACKUP" ]; then
            printf '       docker compose stop app worker scheduler\n'
            printf '       docker compose exec -T postgres dropdb -U uppybase --force uppybase\n'
            printf '       docker compose exec -T postgres createdb -U uppybase uppybase\n'
            printf '       docker compose exec -T postgres pg_restore -U uppybase -d uppybase <%s\n' "$BACKUP"
            printf '       docker compose up -d\n\n'
            printf 'The upgrade changed the database, so this puts back the backup from before it.\nWhat was recorded since then is lost.\n\n'
        else
            printf '       docker compose up -d\n\n'
            printf 'The upgrade changed the database and there is no backup from this run, so the old\nversion may not work. Restore a backup of your own if you have one.\n\n'
        fi
    } >&2
    fail "$1 The logs above should say why."
}

while [ $# -gt 0 ]; do
    case "$1" in
        --move-from)
            [ $# -ge 2 ] || fail "--move-from needs the address of the old server."
            MOVE_FROM="$2"
            shift 2
            ;;
        --move-from=*)
            MOVE_FROM="${1#--move-from=}"
            shift
            ;;
        --version)
            [ $# -ge 2 ] || fail "--version needs a version, such as 1.2.3."
            VERSION="$2"
            shift 2
            ;;
        --version=*)
            VERSION="${1#--version=}"
            [ -n "$VERSION" ] || fail "--version needs a version, such as 1.2.3."
            shift
            ;;
        --no-backup)
            WITH_BACKUP=""
            shift
            ;;
        *) fail "Unknown option: $1" ;;
    esac
done
MOVE_FROM="${MOVE_FROM%/}"
case "$MOVE_FROM" in '' | http://?* | https://?*) ;; *) fail "The address of the old server must start with http:// or https://." ;; esac

[ -z "$ADMIN_EMAIL" ] || [ -n "${UPPYBASE_ADMIN_PASSWORD:-}" ] || fail "UPPYBASE_ADMIN_EMAIL needs UPPYBASE_ADMIN_PASSWORD too."
VERSION="${VERSION#v}"
case "$VERSION" in *[!A-Za-z0-9._-]*) fail "'$VERSION' is not a version. Give one such as 1.2.3." ;; esac
[ -z "$VERSION" ] || [ -z "$SOURCE" ] || fail "--version and UPPYBASE_SOURCE do not go together: a checkout is a version of its own."

command -v docker >/dev/null 2>&1 || fail "Docker is not installed. See https://docs.docker.com/engine/install/"
docker compose version >/dev/null 2>&1 || fail "Docker Compose v2 is not available (the 'docker compose' command). See https://docs.docker.com/compose/install/"
docker info >/dev/null 2>&1 || fail "Cannot talk to the Docker daemon. Is it running, and may this user use it (try sudo, or add the user to the docker group)?"
command -v curl >/dev/null 2>&1 || fail "curl is required."

mkdir -p "$INSTALL_DIR"
cd "$INSTALL_DIR"
say "Installing uppybase in $INSTALL_DIR"

# A move replaces everything on this server, so it only goes to one that holds nothing yet.
if [ -n "$MOVE_FROM" ] && [ -f .env ]; then
    fail "$INSTALL_DIR already holds an installation. Move to an empty directory (set UPPYBASE_DIR), or remove this installation first."
fi

if [ -f .env ]; then
    say "Keeping the existing .env"
    IMAGE="$(env_value UPPYBASE_IMAGE)"
else
    IMAGE="${UPPYBASE_IMAGE:-}"
fi
[ -z "$VERSION" ] || IMAGE="ghcr.io/uppybase/uppybase:$VERSION"
if [ -z "$IMAGE" ]; then
    if [ -n "$SOURCE" ]; then IMAGE="uppybase:local"; else IMAGE="ghcr.io/uppybase/uppybase:latest"; fi
fi

if [ -n "$SOURCE" ]; then
    [ -f "$SOURCE/compose.yaml" ] || fail "UPPYBASE_SOURCE=$SOURCE is not a uppybase checkout."
    say "Building $IMAGE from $SOURCE (the first build takes a while)"
    docker build -t "$IMAGE" "$SOURCE"
else
    say "Pulling $IMAGE"
    docker pull "$IMAGE"
fi

# What runs now, to back up before it changes and to go back to.
PREVIOUS_IMAGE=""
PREVIOUS_VERSION=""
MIGRATIONS_BEFORE=""
BACKUP=""
COMPOSE_CHANGED=""
RUNNING=""
if [ -f .env ] && [ -f compose.yaml ]; then RUNNING="$(docker compose ps --all --quiet app | head -n 1)"; fi
if [ -n "$RUNNING" ]; then
    RUNNING="$(docker inspect --format '{{.Image}}' "$RUNNING")"
    if [ "$RUNNING" = "$(docker image inspect --format '{{.Id}}' "$IMAGE")" ]; then
        say "This is the version you already have"
    else
        # A tag such as latest already means the new image, so the old one goes by its digest.
        PREVIOUS_IMAGE="$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$RUNNING" 2>/dev/null | head -n 1)"
        PREVIOUS_IMAGE="${PREVIOUS_IMAGE:-$RUNNING}"
        PREVIOUS_VERSION="$(docker image inspect --format '{{ index .Config.Labels "org.opencontainers.image.version" }}' "$RUNNING" 2>/dev/null || true)"
        [ -n "$(docker compose ps --quiet postgres)" ] || docker compose up -d --wait postgres
        MIGRATIONS_BEFORE="$(migrations_run)"
        [ -z "$WITH_BACKUP" ] || back_up
    fi
fi

if [ -n "$SOURCE" ]; then
    cp "$SOURCE/compose.yaml" compose.yaml.new
else
    # compose.yaml belongs to one version, so it comes from the commit the image was built from. An image
    # that does not say so, such as one you built yourself, gets the newest.
    if [ -z "$REPOSITORY_RAW_URL" ]; then
        COMMIT="$(image_label revision)"
        [ "$(image_label source)" = "$REPOSITORY_URL" ] && [ -n "$COMMIT" ] || COMMIT=main
        REPOSITORY_RAW_URL="https://raw.githubusercontent.com/uppybase/uppybase/$COMMIT"
    fi
    curl -fsSL "$REPOSITORY_RAW_URL/compose.yaml" -o compose.yaml.new || fail "Could not download compose.yaml."
fi
if [ -f compose.yaml ] && ! cmp -s compose.yaml compose.yaml.new; then
    cp compose.yaml compose.yaml.bak
    COMPOSE_CHANGED=yes
    say "Updated compose.yaml (previous version saved as compose.yaml.bak)"
fi
mv compose.yaml.new compose.yaml
if [ -n "$VERSION" ] && [ -f .env ]; then set_image "$IMAGE"; fi

if [ ! -f .env ]; then
    PORT="${UPPYBASE_PORT:-$(ask 'Port for the web interface' 8000)}"
    case "$PORT" in '' | *[!0-9]*) fail "Port must be a number, got '$PORT'." ;; esac
    if [ -n "$MOVE_FROM" ]; then
        # The name of the installation still points to the old server, which must reach this one some other way.
        URL="${UPPYBASE_URL:-$(ask 'Address of this server for now, such as http://203.0.113.5:8000 (not the name that still points to the old server)' "http://localhost:$PORT")}"
    else
        URL="${UPPYBASE_URL:-$(ask 'Public URL' "http://localhost:$PORT")}"
    fi
    URL="${URL%/}"

    umask 077
    if [ -n "$MOVE_FROM" ]; then
        UPPYBASE_MOVE_CODE="${UPPYBASE_MOVE_CODE:-$(ask_secret 'Pairing code from the old server')}"
        [ -n "$UPPYBASE_MOVE_CODE" ] || fail "A move needs the pairing code. Prepare the move on the old server (Settings, Move server) and run this again."
        export UPPYBASE_MOVE_CODE

        say "Asking $MOVE_FROM for its settings"
        # The old server answers with its encryption key and the settings that move along, as lines for .env.
        MOVED="$(docker run --rm -e UPPYBASE_MOVE_CODE --entrypoint uppybase "$IMAGE" move:start --from "$MOVE_FROM")" \
            || fail "The old server did not hand over its settings. The message above says why."
        case "$MOVED" in APP_KEY=*) ;; *) fail "The old server answered with something unexpected." ;; esac

        cat >.env <<EOF
# uppybase settings. Apply changes with: docker compose up -d
APP_URL=$URL
APP_PORT=$PORT
POSTGRES_PASSWORD=$(random_hex 24)
UPPYBASE_IMAGE=$IMAGE
# Moved from $MOVE_FROM:
$MOVED
EOF
    else
        APP_KEY="$(docker run --rm --entrypoint uppybase "$IMAGE" key:generate --show | tail -n 1 | tr -d '\r')"
        case "$APP_KEY" in base64:?*) ;; *) fail "Could not generate an application key." ;; esac

        cat >.env <<EOF
# uppybase settings. Apply changes with: docker compose up -d
APP_URL=$URL
APP_PORT=$PORT
APP_KEY=$APP_KEY
POSTGRES_PASSWORD=$(random_hex 24)
UPPYBASE_IMAGE=$IMAGE
EOF
    fi
    say "Wrote .env (keep it safe: it holds your encryption key and database password)"

    if [ -n "$MOVE_FROM" ]; then
        say "Copying the installation from $MOVE_FROM (this can take a while)"
        # Starts the database and runs the migrations first, then puts the copy in place of what they made.
        docker compose run --rm -e UPPYBASE_MOVE_CODE app move:pull --from "$MOVE_FROM" \
            || fail "The copy failed. Nothing changed on the old server. Fix what the message above names, then run 'docker compose down -v' and remove $INSTALL_DIR/.env before you try again."
    fi
fi

PORT="$(env_value APP_PORT)"
URL="$(env_value APP_URL)"

# Before the app listens, so nobody else can get to /setup first. A move brings its own accounts.
if [ -n "$ADMIN_EMAIL" ] && [ -z "$MOVE_FROM" ]; then
    say "Creating the first admin, unless someone has an account already"
    export UPPYBASE_ADMIN_PASSWORD
    # Without </dev/null this would read the rest of the script when it is piped from curl.
    docker compose run --rm -T -e UPPYBASE_ADMIN_PASSWORD app \
        admin:create --first --email "$ADMIN_EMAIL" --name "${UPPYBASE_ADMIN_NAME:-Admin}" </dev/null \
        || not_working "Could not create the admin."
fi

say "Starting uppybase"
docker compose up -d --remove-orphans || not_working "uppybase did not start."

say "Waiting for uppybase to respond on port ${PORT:-8000}"
attempts=0
until curl -fsS -o /dev/null "http://127.0.0.1:${PORT:-8000}/up" 2>/dev/null; do
    attempts=$((attempts + 1))
    if [ "$attempts" -ge 90 ]; then
        not_working "uppybase did not come up."
    fi
    sleep 2
done

# The web interface can work while nothing is being checked.
if [ -n "$PREVIOUS_IMAGE" ]; then
    sleep 5
    for service in worker scheduler; do
        state="$(docker compose ps --all --quiet "$service" | head -n 1 | xargs docker inspect --format '{{.State.Status}} {{.RestartCount}}' 2>/dev/null || true)"
        [ "$state" = "running 0" ] || not_working "The $service does not keep running."
    done

    cat <<EOF

uppybase is upgraded${PREVIOUS_VERSION:+ from $PREVIOUS_VERSION} to $(image_label version) and running at $URL

EOF
    exit 0
fi

if [ -n "$MOVE_FROM" ]; then
    cat <<EOF

uppybase is running at $URL, on standby: it holds a copy of $MOVE_FROM
and checks nothing until you let it take over.

  1. Open $URL and sign in with your account from the old server.
  2. Take over there, or run this in $INSTALL_DIR:
       docker compose exec app uppybase move:finish
  3. Point your DNS at this server. Then set APP_URL in $INSTALL_DIR/.env to
     $MOVE_FROM and run: docker compose up -d

  Changed your mind? docker compose exec app uppybase move:cancel

EOF
    exit 0
fi

if [ -n "$ADMIN_EMAIL" ]; then
    NEXT="Open $URL and sign in."
else
    NEXT="First time? Open $URL/setup to create your admin account."
fi

cat <<EOF

uppybase is running at $URL

  $NEXT
  Opening it on another address, such as a server IP or a domain? Set APP_URL in
  $INSTALL_DIR/.env to that address and run: docker compose up -d

  Manage it from $INSTALL_DIR:
    docker compose logs -f     follow the logs
    docker compose down        stop it (your data stays in Docker volumes)
    re-run the install command to upgrade

EOF
