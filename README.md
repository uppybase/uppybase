<p align="center">
  <img src=".github/assets/hero.png" alt="uppybase: uptime monitoring that runs on your own server. The monitors overview shows each monitor with its last 24 hours, uptime and response time." width="100%">
</p>

# uppybase

Open-source uptime monitoring that runs on your own server. uppybase checks your websites, servers and scheduled jobs, tells you when one of them stops working, and shows the people who depend on them how things stand.

Your monitors, results and credentials stay in your own database. There is no hosted version and no telemetry.

> [!WARNING]
> **uppybase is in beta.** So is Laravel for Rust, the framework it is built on. Expect bugs and changes between versions that need a manual step, and keep a [backup](#backups) before you upgrade. Don't make it the only thing watching a service you can't afford to miss. Please report what breaks in the [issues](https://github.com/uppybase/uppybase/issues).

[Install](#install) · [What you get](#what-you-get) · [Self-hosting](#self-hosting) · [REST API](#rest-api) · [Releases](https://github.com/uppybase/uppybase/releases)

## Install

On a server with Docker and Compose v2:

```shell
curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh
```

The script asks for a port and your public URL, starts uppybase and waits until it responds. Open `<your URL>/setup` to create the admin account. [Self-hosting](#self-hosting) covers the manual install, HTTPS, upgrades, backups and running without Docker.

## What you get

### Monitors

<img src=".github/assets/monitor.png" alt="A monitor's page with its status, uptime, average response time, number of checks and a response time chart." width="100%">

- **Seven kinds of check**: HTTP, TCP, ping, DNS, TLS certificate, domain registration and push (heartbeat), each with its own interval, timeout and retries.
- **Expiry warnings**: a certificate or domain monitor goes down a set number of days before the certificate or registration runs out.
- **Push monitors for scheduled jobs**: your cron job or backup calls a URL when it finishes, and uppybase alerts you when the call doesn't come. It knows cron schedules with their time zone, how late a job may be, how long it took and [how it ended](#push-monitors).
- **Retries before an alert**: a monitor is down only after its retries are used up, so one slow response doesn't wake anyone.
- **Uptime counted from outages**: uptime is the time outside incidents, and a failed check that recovers on a retry doesn't lower it.
- **Inverted monitors** for something that should stay unreachable, such as a closed port or a retired URL.
- **Groups, environments and tags** to keep many monitors in order. A group has a page with everything of one customer or project, and offboarding from there pauses it first, which you can take back, before anything is deleted.

### Services

A service bundles the monitors that keep one thing running, so you see whether the whole still works instead of one red dot among many.

- **Roles**, such as front door, load balancer, app server, database, queue or workers, each played by one or more monitors.
- **Redundancy per role**: one monitor is enough, more than half, a number you choose, or all of them. One of two web servers going down leaves the service up, but **at risk**.
- **Critical or supporting**: a critical role that is down takes the service down, a supporting one only makes it **degraded**.
- **Dependencies between services**: say that the webshop needs the database. When the database goes down, the webshop reads as down *because of* the database, also through several steps, so you see where to look.
- **One place to act**: see which role is in trouble, check every monitor again, pause the service or plan maintenance for it.
- **One incident per outage**: a service that goes down gets one incident, with a timeline of the monitors that failed and the other services it dragged along.
- **One alert per outage**: "Checkout is down" with the part that failed and the services it drags along, next to the alerts of the monitors themselves. A service that is only degraded or at risk sends a warning instead, which looks different from an outage.
- **Report an incident yourself** when customers notice something the checks do not see, such as declined payments. Say whether the service is down or degraded, post updates for your team or for visitors too, and close it when it is over.
- **Mute a service** to stop the messages about it while its checks, incidents and uptime go on, and its monitors still alert.
- **Uptime per service**, counted from those incidents and from outages elsewhere that took it down.

**Many sites on one server?** Make a service of each server, with a monitor on the server itself, such as a ping or a TCP port, as its critical role. Then make the sites or their services depend on it. When the server goes down, everything on it reads as down because of that server. uppybase never guesses this itself: during a large outage the dashboard shows what the monitors that are down have in common, such as a tag, and leaves the conclusion to you. With hundreds of sites, let a script make these services [through the API](#rest-api).

Alerts are still per monitor.

### Alerts

- **Fourteen channels**: email, Slack, Microsoft Teams, Discord, Telegram, Google Chat, Mattermost, Matrix, Pushover, ntfy, Gotify, PagerDuty, a webhook, or your own [Apprise](https://github.com/caronc/apprise-api) server for everything else.
- **Routing per monitor**: alert every channel, or only the ones a monitor picks.
- **Reminders** while a monitor stays down, at an interval you set.
- **Maintenance windows**, once or on a schedule, that pause checks and alerts for all monitors, some of them, or whatever has a tag, group, environment or service. Finish one early when the work is done, or extend it when it takes longer.

### Status pages

<img src=".github/assets/status-page.png" alt="A public status page with the overall state and 90 days of history for each service." width="100%">

- **Public pages** with the current state and 90 days of history for each monitor.
- **Services on a page**: show "Webshop" as one line, under a public name if you like. What is inside stays hidden, except the roles you choose to show.
- **Announcements** for an outage or planned work. When it concerns many pages, write one, pick the pages by hand or by the tag, group or environment of what they show, and later change or resolve it on all of them together. Visitors of a page never see that others got it too.
- **Subscribers**: visitors follow a page by RSS, or by email when you turn that on. They get the announcements and incident updates you choose to email, and outages automatically if you want that for the page.
- **Your own look**: a logo, a theme and a footer text.
- **Your own domain**, such as `status.example.com`.

### Team and API

- **A team** with admin and viewer roles, invitations and two-factor authentication.
- **A REST API** for everything an admin can set up by hand, described in OpenAPI 3.1, with team keys for automations and personal keys for your own scripts.
- **Light and dark** interface.

## How it is built

uppybase is a Rust server, built with Laravel for Rust, with a React interface. It stores its data in PostgreSQL and uses Redis for the queue, the cache and sessions. Releases come as a Docker image for amd64 and arm64 and as Linux builds for x86_64 and aarch64.

## Self-hosting

uppybase runs as five containers: the web app, a queue worker, the scheduler (which starts a check every 5 seconds), PostgreSQL and Redis. A short-lived `migrate` container applies database migrations before the others start. You need Docker with Compose v2.

### Quick install

The [install script](install.sh) installs into `~/uppybase`, asks for the port (default `8000`) and the public URL, writes a `.env` with a fresh `APP_KEY` and a random database password, starts the stack and waits until it responds. Then open `<your URL>/setup` to create the admin account.

To skip the questions, set `UPPYBASE_PORT`, `UPPYBASE_URL` and `UPPYBASE_DIR` (pipe into `sh` with the variables after it: `... | UPPYBASE_PORT=9000 sh`). `UPPYBASE_IMAGE` picks another image, and `UPPYBASE_SOURCE=/path/to/checkout` builds the image from a local checkout instead of pulling it.

### Unattended install

Everything can be set up without a browser, for example from Ansible or cloud-init. Give the install script the first admin, and it creates that account before the app starts to listen, so `/setup` is never open to anyone else:

```shell
export UPPYBASE_PORT=8000 UPPYBASE_URL=https://status.example.com
export UPPYBASE_ADMIN_EMAIL=you@example.com UPPYBASE_ADMIN_PASSWORD='a long password'
curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh
```

Then, in the install directory, make a [team key](#rest-api) and script the rest through the REST API:

```shell
TOKEN="$(docker compose exec -T app uppybase api-key:create Terraform --access write --lifetime 1_year --if-missing)"
```

Only the token goes to standard output, once; everything else goes to standard error. Store it right away in your secret manager.

| Command | What it does |
| --- | --- |
| `admin:create --email <address>` | Creates an admin. `--name` sets their name, and `--first` does nothing once anybody has an account. |
| `api-key:create <name>` | Creates a team key. `--access` is `read`, `write` or `maintenance`, and `--lifetime` is `30_days`, `90_days`, `1_year` or `never`. |

Both are safe to run again. An admin who exists keeps their password, and a viewer is not made an admin. A team key that works is never replaced: the command fails, or with `--if-missing` succeeds and prints nothing. An expired key does not count as existing. `--if-missing` still fails when the key that exists has other access.

The password is read from `UPPYBASE_ADMIN_PASSWORD` or asked for, never taken as an argument. Don't keep it in `.env`, which every container gets. On a server that is on [standby or retired](#moving-to-another-server) both commands refuse to make anything, because it would be lost.

### Manual install

Copy `compose.yaml` of the [newest release](https://github.com/uppybase/uppybase/releases/latest), from its source code, into an empty directory and create a `.env` next to it:

```ini
APP_URL=https://status.example.com
APP_PORT=8000
APP_KEY=           # docker run --rm ghcr.io/uppybase/uppybase key:generate --show
POSTGRES_PASSWORD= # a long random string of letters and digits
```

Then run `docker compose up -d`. To build the image yourself, run `docker build -t uppybase:local .` in a checkout and add `UPPYBASE_IMAGE=uppybase:local` to `.env`.

### Configuration

Every variable in `.env` is passed to the app, so the settings in [`.env.example`](.env.example), such as mail and SMS credentials, work there too. Apply changes with `docker compose up -d`.

| Variable | Purpose |
| --- | --- |
| `APP_URL` | The public URL people use to reach uppybase. |
| `APP_PORT` | The host port the web interface is published on. |
| `APP_KEY` | Encrypts cookies and stored notification-channel and mail secrets. Never change it on an existing install. |
| `POSTGRES_PASSWORD` | The database password. Set once; the database keeps the first value. |
| `UPPYBASE_IMAGE` | The image to run (default `ghcr.io/uppybase/uppybase:latest`). |

Outgoing mail (alert emails, invitations and password resets) is set up in the app: an admin picks SMTP, Resend, Postmark, MailerSend, Mailgun or Shipmail under **Settings > Mail**, enters the sender, and sends a test email. The credentials are stored encrypted with `APP_KEY`. Until something is saved there, mail follows `MAIL_MAILER` and the other `MAIL_*` variables in `.env` (`log` by default, which sends nothing), and removing the saved settings falls back to them.

The database, Redis and driver settings are fixed in `compose.yaml`. The app speaks plain HTTP: put a reverse proxy such as Caddy or nginx in front of it for HTTPS. Then set `TRUSTED_PROXIES` in `.env` to the proxy's address or network (for example `172.16.0.0/12` for a proxy on the same Docker host, or `*` if the proxy overwrites `X-Forwarded-For`), so the app sees the real client address and generates `https://` links.

Ping monitors use unprivileged ICMP sockets, so the containers run with every Linux capability dropped. `compose.yaml` sets `net.ipv4.ping_group_range` for this.

### Many monitors

Checks mostly wait for an answer, so the worker runs several side by side. When many sites stop answering at once, each of those checks lasts until its timeout. With too few places, the other checks then run late. Alerts do not wait for that: the worker starts a second process that handles nothing but alerts.

| Variable | Default | Purpose |
| --- | --- | --- |
| `WORKER_CONCURRENCY` | `128` | How many checks run side by side. Read by `compose.yaml`; without Docker, pass `--concurrency` to `queue:work`. |
| `ALERT_WORKER_CONCURRENCY` | `4` | How many jobs about alerts run side by side, on top of the checks. |
| `DB_MAX_CONNECTIONS` | `20` | The most database connections each process opens. Without Docker the default is 10. |

A check that waits holds no database connection and little memory, so many places cost little. What matters is how many sites can hang at once: with 300 of 1000 sites that stopped answering, a timeout of 10 seconds and a check every minute, 32 places were not enough. Checks ran more than a minute late, and it took over six minutes until all 300 were marked down. With 128 places nothing ran late and all 300 were down in under two and a half. With 4000 sites, of which 400 hung, 128 was still enough, and 512 hardly helped. Held to one processor core and 2 GB of memory in Docker, 128 places also kept up with 1000 sites of which 300 hung. This was measured on a fast laptop with made-up sites on the same machine, so take it as a comparison, not as a promise for your server.

If checks run late, raise `WORKER_CONCURRENCY` first. An older `compose.yaml` runs 8 checks side by side unless `.env` says otherwise; re-run the install command, or set `WORKER_CONCURRENCY=128` yourself. Each check can use two network connections at once, so without Docker the worker needs a limit on open files (`ulimit -n`) well above twice that number.

Four processes use the database: the web app, the worker, its process for alerts and the scheduler. Keep four times `DB_MAX_CONNECTIONS` below the 100 connections PostgreSQL allows by default, with some room for backups and migrations.

The scheduler and the worker have to share one cache. With `CACHE_STORE=memory`, the default when nothing is set, they do not: monitors are then checked only once every 15 minutes, and the scheduler and the worker log an error when they start. `compose.yaml` uses Redis for it; without Docker, set `CACHE_STORE` to `redis` or `database`.

### Custom status page domains

A status page can have its own domain, such as `status.acme.com`, set in its form. That domain then shows the page at `/`, with its feed and the links in subscriber emails, and nothing else: the dashboard, login and API are not reachable on it. `/status/<address>` on your main URL keeps working.

1. **DNS**: add a `CNAME` record for the domain pointing to the host in `APP_URL`, or an `A`/`AAAA` record with your server's IP address.
2. **Reverse proxy and HTTPS**: uppybase doesn't issue certificates, so the proxy in front of it must answer for the domain. With [Caddy](https://caddyserver.com), list it next to your main URL and Caddy fetches the certificates itself:

    ```caddy
    uptime.example.com, status.acme.com {
        reverse_proxy localhost:8000
    }
    ```

    Caddy passes the original `Host` along, which is how uppybase tells the domains apart. Set `TRUSTED_PROXIES` as described above so it also knows the visit used HTTPS.

No extra environment variables are needed. In production uppybase answers only the host in `APP_URL`, its subdomains and the custom domains of status pages, and rejects other hosts with `400 Bad Request`. A domain whose page is unpublished answers `404`. Don't set `SESSION_DOMAIN` to a parent domain that a custom domain shares.

### Mail log and delivery reports

**Settings > Mail log** lists every email the installation sent, to whom, and what became of it, for 30 days. Set `MAIL_LOG_RETENTION_DAYS` in `.env` to change that. The text of an email is never kept.

By itself the log knows whether your provider took an email. Shipmail and MailerSend can also report whether it arrived: **Settings > Mail** shows the webhook address and the events to choose there, and takes the signing secret in return. An alert that bounces then goes to the backup channel. The provider has to be able to reach your `APP_URL`.

"Delivered" means the mail server of the recipient took the email. It can still be in the spam folder.

When mail itself does not work, an alert by email needs another way out. Give each email channel a backup channel that is not email; the dashboard says which ones have none. An alert the provider cannot take for a while goes to that backup within a minute or so, and the email keeps trying for another hour.

### Email to status page subscribers

Turn on **Let visitors subscribe by email** in a status page's form. It needs working mail under **Settings > Mail**. Subscribers confirm their address first, and every email has a link to unsubscribe. Admins see and remove addresses on the page's subscriber list; they are stored as plain text, so [backups](#backups) hold them too.

These emails go through a queue of their own, `subscribers`, so a long list never delays a check or an alert. The worker in the current `compose.yaml` looks after it: re-running the install command brings that file up to date, and `docker compose pull` alone does not. A worker you start yourself needs `queue:work --queue=default,subscribers`, in that order; without it subscribers get nothing, and the subscriber list says so after 15 minutes. At most 60 emails leave per minute. Set `SUBSCRIBER_MAILS_PER_MINUTE` in `.env` when your mail provider allows more or less.

### Upgrading

Re-run the install command. It pulls the image and brings `compose.yaml` to the same version, or keeps both at the version you set in `.env`. Before anything changes it saves the database in `backups/` in the install directory, where the last three stay. Afterwards it checks that the web interface, the worker and the scheduler run, and if not it shows how to go back to the version you had.

To go to one version and stay there, name it. `--version latest` follows the newest release again, and `--no-backup` skips the backup:

```shell
curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh -s -- --version 1.2.3
```

By hand, when the release notes do not ask for a new `compose.yaml`, this from the install directory is enough. It makes no backup:

```shell
docker compose pull
docker compose up -d
```

Migrations run automatically on start.

A `compose.yaml` that stays behind also keeps its old number of checks side by side: 8, where a new one has 128. Set `WORKER_CONCURRENCY=128` in `.env` to have the same without replacing the file. A number you set yourself always stays.

Every release is published as `ghcr.io/uppybase/uppybase:<version>`, such as `:1.2.3`, with `:1.2` following the newest patch release and `:latest` the newest release. To stay on one version, set it in `.env` and run `docker compose up -d`:

```ini
UPPYBASE_IMAGE=ghcr.io/uppybase/uppybase:1.2.3
```

`:edge` is the newest commit on `main` that passed the tests. Use it to try what is coming, not for a server you depend on.

Going back to an older version works the same way, as long as the newer one didn't change the database: migrations only run forward, so restore a [backup](#backups) from before the upgrade otherwise.

### Trying a version first

With Docker on your own computer you can look at any version before you upgrade, release candidates included, without touching a server:

```shell
curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/try.sh | sh -s -- 1.3.0-rc.1
```

It runs with example data at `http://localhost:8787`, which only your own computer can open. To see whether a version can handle your own data, download a [backup](#backups) and add `--backup uppybase.dump`. The script asks for your recovery key and shows a copy that checks nothing and sends nothing. The copy and the key stay on your computer until you run the script with `--remove`.

What you find is welcome as an [issue](https://github.com/uppybase/uppybase/issues). Leave out addresses, keys and names from your own installation.

### Running without Docker

Each [release](https://github.com/uppybase/uppybase/releases) also has Linux builds for x86_64 and aarch64, with a `checksums.txt` to verify them. An archive holds the `uppybase` binary and the `public/`, `resources/views/` and `storage/` directories it reads, so start it from the extracted directory. It needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12) and the system's time zone data, the `tzdata` package, which minimal container images leave out. You bring PostgreSQL and its client tools for [backups](#without-docker), Redis if your `.env` uses it for the queue, cache or sessions, a `.env` based on the included `.env.example`, and a process manager such as systemd that keeps three processes running: `./uppybase`, `./uppybase queue:work --queue=default,subscribers --concurrency=128` and `./uppybase schedule:work`. The worker starts the process for alerts itself and has to keep running: with `--stop-when-empty`, from cron for example, alerts can stay behind. When you stop it, give it two minutes to finish (`TimeoutStopSec=120` and `KillMode=mixed` in systemd). Run `./uppybase migrate --force` on every upgrade before starting them.

### Backups

All data lives in PostgreSQL. A backup is a full dump of that database in `pg_dump`'s custom format. Set backups up under **Settings → Backups**:

- **Schedule**: off, daily or weekly at a time of day, and how many backups each destination keeps. Older ones are deleted after a new backup succeeds.
- **Local disk**: dumps are written to `storage/app/private/backups/`, in the `uppybase_storage` volume with Docker, and can be downloaded from the page. A backup on the same disk as the database does not survive losing that disk, so download them or add a bucket.
- **S3-compatible bucket**: Amazon S3, Cloudflare R2, MinIO, Backblaze B2 and the like. The access keys are stored encrypted. **Test connection** writes a small file to the saved bucket and removes it again.
- **Recovery key**: **Show recovery key** shows the installation's `APP_KEY` after you confirm your password, and a two-factor code if you use one. Keep it in a password manager: a restored backup cannot be read without it.

**Back up now** on that page, `POST /api/v1/backups` and the `backup:run` command make one right away:

```shell
docker compose exec worker uppybase backup:run
```

The queue worker makes the backups, and the page lists each one with its size, or with the reason it failed. When a backup fails, every admin gets an email saying where and why.

> [!IMPORTANT]
> A backup does not include `.env`. Keep a copy of it with your backups: what each monitor checks, notification channel destinations, two-factor secrets and the bucket's access keys are encrypted with its `APP_KEY`, and a restored backup is of little use without it.

#### Restoring

Restoring replaces everything in the database with the contents of a dump, so it is a command, not a button. Stop uppybase first, restore, and start it again. For a backup on the local disk:

```shell
docker compose stop app worker scheduler
docker compose run --rm app backup:restore storage/app/private/backups/uppybase-20260102-020000.dump
docker compose up -d
```

For a dump you downloaded, mount it into the container:

```shell
docker compose run --rm -v "$PWD/uppybase.dump:/tmp/uppybase.dump:ro" app backup:restore /tmp/uppybase.dump
```

The command asks for confirmation; `--force` skips the question in scripts. It runs `pg_restore --clean --if-exists`, and a dump is an ordinary `pg_dump` archive, so `pg_restore` itself can read it too. On a new server, install uppybase with the `.env` of the old one, let it start once so the database exists, and then restore. To move a running installation without sending alerts twice, see [Moving to another server](#moving-to-another-server).

#### Without Docker

The image includes PostgreSQL's client tools. When you [run the binary yourself](#running-without-docker), install `pg_dump` and `pg_restore` where `./uppybase queue:work` runs, in a version that is not older than your PostgreSQL server: `pg_dump` refuses to dump a newer server. On Debian and Ubuntu that is the `postgresql-client-18` package from [apt.postgresql.org](https://wiki.postgresql.org/wiki/Apt) for PostgreSQL 18. When the tools are installed but not on the `PATH`, as with Homebrew's `postgresql@18` or Laravel Herd, set `PG_BIN_DIR` in `.env` to the directory that holds them. Until then a backup fails with a message that says which version is missing. Restore with `./uppybase backup:restore <file>`.

### Moving to another server

To move to a new server, such as one with a newer Ubuntu, set the new one up beside the old one and let it take over once it holds a copy that works. The new server fetches everything from the old one itself. Two servers with the same data would both check and send every alert twice, so the copy starts on **standby**: you can sign in and look around, but it checks nothing, sends no alerts and makes no scheduled backups. A bar at the top of every page says so.

Both servers must run the same version of uppybase, and the new one must be able to reach the old one over HTTP or HTTPS.

1. **Prepare the move on the old server.** Under **Settings > Move server**, choose **Prepare a move** and confirm with your password. You get a pairing code, shown once. Whoever holds it can copy the whole installation, secrets included, so paste it only into the new server. It works for an hour, and for seven days once a server has used it.
2. **Copy to the new server**, in one of two ways:
    - **In the browser.** [Install uppybase](#quick-install) on the new server as usual, open `<its URL>/setup`, choose **I'm moving an existing installation** and enter the address of the old server and the code. The new server keeps its own `APP_KEY`; the stored credentials are sent across and sealed again with that key.
    - **In the terminal.** Run the install command with the address of the old server. It asks for the code, writes a `.env` with the `APP_KEY` and mail settings of the old server, and copies:

        ```shell
        curl -fsSL https://raw.githubusercontent.com/uppybase/uppybase/main/install.sh | sh -s -- --move-from https://status.example.com
        ```

    Either way the old server keeps working, and you sign in on the new one with your account from the old one. Give the new server an address of its own for now, such as its IP address with the port or a temporary name: the name of the installation still points to the old server.
3. **Look before you switch.** On the new server, **Settings > Move server** has **Rehearse**: it checks every monitor once from the new server, records nothing, and lists what fails there. A monitor that is up on the old server and fails here usually has a firewall that lets only the old address in. Send a test email and a test notification, and add your custom status page domains to the new proxy. **Copy again** fetches newer data whenever you like.
4. **Take over.** On the same page, choose **Take over** and check the address of the new server it shows. The old server sends what still reaches it to that address, so it first tries it; when it cannot reach the new server there, nothing is taken over and you are asked for another address. The old server then stops checking, its last data is copied, and the new server starts checking and alerting. Nothing is checked in between, which is as long as that last copy takes: seconds for most installations. That time does not count as downtime. Heartbeat monitors get one full interval, or until their next scheduled time, to report in again.
5. **Point DNS at the new server**, for the address of the installation and for every custom status page domain. Until it has changed everywhere, the old server passes on the heartbeats and status pages that still reach it, so leave it running; its REST API answers that the installation moved. On the new server, **Settings > Move server** shows for each name which server answers there and how long a change takes to be seen. Once the installation's own name points to the new server, set `APP_URL` in its `.env` to that address and restart it (`docker compose up -d`).
6. **Close the move** on that page when every name points to the new server. The old server stops passing things on and can be switched off. A move that nobody closes ends by itself after 30 days.

Until you take over, **Cancel the move** on either server ends it and nothing has happened; the new server can be thrown away. If taking over fails half way, the old server goes back to work by itself. Afterwards the old server is **retired**: it keeps its data as it was and shows where the installation went. To go back, retire the new server and run `installation:activate` on the old one; what was recorded on the new server since is lost.

After a move through the browser the new server has its own `APP_KEY`, so backups made from then on need the recovery key of the new server. Keep the old key for as long as you keep backups of the old server.

The same steps exist as commands, for scripts or when the interface is out of reach: `move:pull --from <address>` copies (add `--own-key` to keep the key the server has), `move:finish` takes over (`--address` says where the old server reaches this one, when that is not `APP_URL`), `move:cancel` calls it off and `move:status` says where things stand, as in `docker compose exec app uppybase move:finish`. The pairing code is read from `UPPYBASE_MOVE_CODE` or asked for.

#### Moving by hand

When the new server cannot reach the old one, carry a backup across yourself:

1. **Copy.** On the old server, make a backup under **Settings > Backups** and download it. Copy that dump and the old `.env` to the new server; put the `.env` in the directory you install into (`~/uppybase` by default) before you install, so the new server has the same `APP_KEY`.
2. **Install and restore on standby.** Run the [install command](#quick-install), which keeps the `.env` it finds, then:

    ```shell
    docker compose stop app worker scheduler
    docker compose run --rm -v "$PWD/uppybase.dump:/tmp/uppybase.dump:ro" app backup:restore /tmp/uppybase.dump --standby
    docker compose up -d
    ```

3. **Look before you switch.** The new server answers only for the name in `APP_URL`, which still points at the old one. Point that name at the new server in the hosts file of your own computer to open it. Send a test email and a test notification, add your custom status page domains to the new proxy, and remember that the new server has another IP address: a firewall that lets the old one through will not let this one check.
4. **Switch.** Retire the old server, so nothing changes there any more, and make the dump that goes across:

    ```shell
    docker compose run --rm app installation:retire
    docker compose run --rm app backup:run
    ```

    Restore that dump on the new server as in step 2, and activate it:

    ```shell
    docker compose run --rm app installation:activate
    ```

    Nothing is checked between retiring and activating, which is as long as the copy and the restore take. That time does not count as downtime. After activating, every monitor is checked at once and heartbeat monitors get one full interval, or until their next scheduled time, to report in again.
5. **Point DNS at the new server**, for `APP_URL` and for every custom status page domain. A heartbeat that still reaches the old server in the meantime is not passed on, so lower the TTL of those records a day ahead.

Until you activate the new server, you can throw it away and nothing has happened. A dump made on a retired server restores as retired, so it never starts working by accident.

Without Docker the commands are the same on the binary: `./uppybase backup:restore <file> --standby`, `./uppybase installation:retire` and `./uppybase installation:activate`.

### Push monitors

A push monitor has a URL that your job calls. Add the exit code and a failure alerts right away, instead of when the next run is overdue:

```shell
0 3 * * * /path/to/backup.sh; curl -fsS -m 10 --retry 3 -o /dev/null https://status.example.com/api/push/<token>/$?
```

| Call | Meaning |
| --- | --- |
| `/api/push/<token>` | The job succeeded. |
| `/api/push/<token>/0` to `/255` | The job ended with this exit code; anything but 0 is a failure. |
| `/api/push/<token>/fail` | The job failed. |
| `/api/push/<token>/start` | The job began. uppybase then shows how long it took and alerts when it does not finish. |

- `GET` and `POST` both work. `?msg=` adds a short message, which is part of an alert.
- What you send as the body is kept as the output of the run: the last 10 kB, readable by admins only and never part of an alert. Send only the end of a long log, as in `tail -c 10000 job.log | curl --data-binary @- …`; a proxy in front of uppybase may refuse a large body.
- Coming from Uptime Kuma, an import keeps the tokens and `?status=&msg=&ping=` works as it did, so your scripts only need the new host.

### REST API

Everything an admin sets up can also be scripted through the REST API at `/api/v1`, with a key from **Settings → API keys**:

- A **team key** belongs to the team, not to a person, so CI, Terraform and other automations keep working when the person who made it leaves. Only admins create and revoke them.
- A **personal key** belongs to you, is deleted with your account and can never do more than your role allows.

Each key is read-only, read & write, or for maintenance only, and expires after 30 days, 90 days, a year, or never. A week before a key expires, the admins (for a team key) or its owner get an email; rotating the key gives it a new token and keeps its name and access. Admins can also revoke a teammate's personal key, for example when it leaked.

[Commands](#unattended-install) make the first team key without a browser.

Each key may make 600 reads and 300 writes per minute, counted apart; `API_READS_PER_MINUTE` and `API_WRITES_PER_MINUTE` in `.env` change that. The whole limit can be used at once, after which room returns evenly, so 1000 single reads take under a minute and 1000 single writes about two and a half. Past the limit the API answers `429` with `Retry-After`. Requests without a valid key are limited by address, which never holds up a valid key from that address. Behind a reverse proxy, set `TRUSTED_PROXIES` so uppybase sees those addresses.

The API reference is linked from that page; the OpenAPI 3.1 document is [`resources/openapi.json`](resources/openapi.json), also served at `/api/v1/openapi.json`.

To keep many sites from a script, give each record a `key` of your own. This creates the monitor the first time and updates it after that, and does nothing when nothing changed, so it is safe to run again:

```bash
curl -X PUT https://uptime.example.com/api/v1/monitors/by-key/shop.production \
  -H "Authorization: Bearer $UPPY_TOKEN" -H "Content-Type: application/json" \
  -d '{"name": "Shop", "probe": {"type": "http", "url": "https://shop.example.com"}, "managed_by": {"tool": "deploy-script"}}'
```

Services, status pages, notification channels and maintenance windows work the same way. `GET /api/v1/monitors?managed_by=deploy-script` lists what a script keeps.

The API never returns secrets, and keeps the stored ones when a request leaves them out. They do stay with the server they were given for: when the scheme, host or port of a monitor's URL changes, send its header values, password or token again, or the API answers `422`. Earlier versions passed them on to the new address.

#### From files or CI with uppy

[`uppy`](cli/README.md) is a command-line client that keeps monitors, services, status pages and channels in YAML files: `uppy plan` shows what would change and `uppy apply` does it. `uppy maintenance run --tag acme -- ./deploy.sh` holds maintenance around a command, which saves you the script below.

#### Many monitors at once

`POST /api/v1/apply` takes all monitors, services, status pages, notification channels and maintenance windows that a script keeps in one document, up to 5000, and changes what differs: all of it or nothing. Send the same document to `/api/v1/apply/preview` to see what that would do first, for which a read key is enough.

```bash
curl https://uptime.example.com/api/v1/apply/preview \
  -H "Authorization: Bearer $UPPY_TOKEN" -H "Content-Type: application/json" \
  -d '{
    "version": 1,
    "managed_by": {"tool": "deploy-script", "scope": "production"},
    "defaults": {"monitors": {"interval_seconds": 300}},
    "monitors": [
      {"key": "shop", "name": "Shop", "probe": {"type": "http", "url": "https://shop.example.com"}},
      {"key": "office", "name": "Office", "probe": {"type": "ping", "host": "office.example.com"}}
    ]
  }'
```

A document is about the records with its `managed_by` and leaves others alone. What it no longer names stays, and is mentioned in the answer; with `"options": {"prune": "pause"}` monitors are paused, channels disabled and status pages taken offline, and with `"delete"` it is deleted. What a monitor leaves out goes back to the default, except for its secrets and whether it is paused.

To start with what is there already, `GET /api/v1/configuration?unmanaged=true` gives everything that no tool keeps as such a document. Add a `managed_by` and `"options": {"adopt": "unmanaged"}`, and applying it gives those records a key and changes nothing else.

#### Maintenance around a deploy

A deploy can silence the monitors it touches without knowing their ids, and without leaving them silenced when it breaks off. Give the machine that deploys a key with **Maintenance** access: it can start, renew and finish its own maintenance and nothing else.

```sh
#!/bin/sh
set -eu

window="https://uptime.example.com/api/v1/maintenance-windows/by-key/deploy-acme"
renewal=""

api() {
    curl -fsS --retry 3 -X "$1" "$window$2" -o /dev/null \
        -H "Authorization: Bearer $UPPYBASE_TOKEN" -H "Content-Type: application/json" -d "$3"
}

finish() {
    [ -z "$renewal" ] || kill "$renewal" 2>/dev/null || true
    api POST /completion '{}' || true
}

trap finish EXIT
trap 'exit 1' INT TERM

# Fifteen minutes from now, for everything of this customer in production.
api PUT "" '{
    "title": "Deploy",
    "duration_minutes": 15,
    "selector": { "tags": ["acme"], "environments": ["production"] }
}'

# Keeps at least fifteen minutes ahead for as long as this script lives.
while sleep 300 && kill -0 $$; do api POST /renewal '{"minutes": 15}' || true; done >/dev/null 2>&1 &
renewal=$!

./deploy.sh
```

When the script ends, for whatever reason, the monitors are checked right away and a site that is still down alerts as usual. When the machine disappears the maintenance runs out by itself. Every deploy can use the same key; two deploys that may run at the same time need one each.

## Contributing

Bug reports and feature requests are welcome in the [issues](https://github.com/uppybase/uppybase/issues). For a larger change, open an issue first so we can agree on the approach before you write the code. [CONTRIBUTING.md](CONTRIBUTING.md) explains how to run uppybase locally and how a release is made.

## Security vulnerabilities

Please do not report a security problem in a public issue. Report it privately through [GitHub's security advisories](https://github.com/uppybase/uppybase/security/advisories/new) instead.

## License

uppybase is open-source software licensed under the [MIT license](LICENSE.md).
