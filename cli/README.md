# uppy

`uppy` is the command-line client of [uppybase](../README.md). It does two things:

- **Keep monitors in files.** Write down your monitors, services, status pages and notification channels, see what would change, and apply it, from your own machine or from CI.
- **Hold alerts back during a deploy.** Put `uppy maintenance run` in front of the command, and the monitors stay quiet until it is done.

It is one program without anything else to install. For everything else there is the [REST API](../README.md#rest-api).

## Install

Every release has a build for Linux (x86_64 and arm64, any distribution), macOS (Intel and Apple silicon) and Windows. Take the one for your system from the [releases page](https://github.com/uppybase/uppybase/releases):

```shell
version=0.11.0
name="uppy-$version-linux-x86_64"
url="https://github.com/uppybase/uppybase/releases/download/v$version"
curl -fsSLO "$url/$name.tar.gz"
curl -fsSL "$url/checksums.txt" | grep " $name.tar.gz$" | sha256sum --check
tar -xzf "$name.tar.gz"
sudo install "$name/uppy" /usr/local/bin/uppy
```

`gh attestation verify "$name.tar.gz" --repo uppybase/uppybase` shows that a file was built by this repository.

With Rust installed you can build it from a checkout: `cargo install --locked --path cli`.

uppy has the same version number as the server. Another version of the server works too, as long as it has what you use. uppy says so when the server is too old for a command, or does not know a field in your files. A file is applied as a whole or not at all, so nothing is left out in silence.

## Five minutes to a first apply

1. Make a **read & write** key under **Settings → API keys**, and tell uppy where the server is:

    ```shell
    export UPPYBASE_URL=https://uptime.example.com
    export UPPYBASE_API_KEY=uppy_...
    ```

    There is no option for the key, as it would end up in your shell history. `--api-key-file` reads it from a file.

2. Write `uppy.yaml`:

    ```yaml
    # yaml-language-server: $schema=https://raw.githubusercontent.com/uppybase/uppybase/main/cli/schema/uppy.schema.json
    version: 1
    scope: production

    monitors:
      - key: shop
        name: Shop
        group: Acme
        probe:
          type: http
          url: https://shop.example.com
    ```

3. Look at what would happen, and do it:

    ```shell
    uppy plan
    uppy apply
    ```

4. Change something in the file and run `uppy apply` again. Only the difference is carried out.

**Do you have monitors already?** Let uppy write the file, and take them over with their history:

```shell
uppy export --unmanaged --scope production > uppy.yaml
uppy plan --adopt       # should only change `key` and `managed_by`
uppy apply --adopt
```

An export never holds passwords and tokens. The server keeps the ones it has, and a comment in the file says where one was left out.

## Commands

| Command | What it does |
|---|---|
| `uppy validate` | Checks the files without a server |
| `uppy plan` | Shows what would change. A read key is enough |
| `uppy apply` | Shows the plan, asks, and carries it out |
| `uppy export --scope <name>` | Prints what is stored as YAML |
| `uppy maintenance run -- <command>` | Runs a command during maintenance |
| `uppy maintenance start`, `renew`, `finish` | The same in separate steps |
| `uppy version` | Shows the version of uppy and of the server |

`uppy <command> --help` lists the options. Results go to standard output and messages to standard error. `--output json` prints the answer of the server for scripts, and `NO_COLOR` turns colour off.

## The files

`uppy` reads `uppy.yaml`, or what you give with `-f`: a file, a directory, or `-` for standard input. Of a directory it reads every `.yaml`, `.yml` and `.json` file, but not the directories inside it, and joins the lists. A key that is used twice is an error that names both places. `scope`, `managed_by`, `options` and `defaults` can be in one of the files only.

- **`scope`** is the name of this configuration. uppy finds back what it made by it, so two sets of files need two scopes.
- **`key`** is what uppybase knows an item by. Change the name as often as you like, but keep the key: another key is another monitor.
- **`defaults`** fills in what an item does not name itself:

    ```yaml
    defaults:
      monitors:
        interval_seconds: 300
        tags: [wordpress]
    ```

- **References go by key**: `notification_channels: [ops]` in a monitor, `monitors: [shop]` in a status page.
- **What you leave out gets its default**, also when it had another value before. What people switch by hand stays as it is: `paused`, `muted`, `enabled` and `published`. So do secrets.
- **A list you leave out is left alone.** `monitors: []` says that there should be none.

The [JSON schema](schema/uppy.schema.json) gives completion and checks in editors that know YAML schemas; the first line of the example above turns it on.

YAML is read strictly. `yes` and `on` are text and not `true`, and so are `0755` and `1_000`. Anchors work.

There are no loops or conditions. To make a thousand monitors from a list, write JSON with a script of your own: `./sites.sh | uppy apply --yes -f -`.

### Secrets

Keep passwords and tokens out of the files, and name a variable of the environment instead:

```yaml
probe:
  type: http
  url: https://shop.example.com
  auth: { type: bearer, token: "${env:SHOP_TOKEN}" }
```

This works only in fields that hold a secret: the value of a header, `password`, `token`, `access_token`, `bot_token`, `routing_key`, `user_key`, `config_key`, `webhook_url` and the `url` of a channel. Anywhere else it is an error, as the value would show up in plans and in the app. What was filled in is shown as `***`.

`plan` works without the variables: it then cannot tell whether that secret changes, and says so. `apply` stops.

### Removing things

uppy leaves alone what is no longer in the files, and reports it. To clean up:

| Option | Monitors | Status pages | Channels | Services | Maintenance |
|---|---|---|---|---|---|
| `--prune` | paused | unpublished | switched off | only reported | deleted |
| `--prune=delete` | deleted with their history | deleted with their subscribers | deleted | deleted | deleted |

Two things protect you from half a file: a run that would prune more than 20 is refused (`--max-prunes`), and so is one that would prune all of a kind (`--allow-empty monitors`). A kind the files have no list of at all is never pruned: to remove the last status page, write `status_pages: []` and use `--allow-empty status_pages`.

### Things of others

uppy refuses to touch what it did not make. `--adopt` takes over what nothing manages yet, such as monitors made in the app. `--adopt=any` also takes over from another tool or scope.

## From CI

This makes a plan for every pull request, and applies it on `main`. Give pull requests a **read** key. `apply` carries out the plan it just showed, or stops when something changed in between.

```yaml
name: Monitoring

on:
    pull_request:
    push:
        branches: [main]

permissions:
    contents: read

jobs:
    uppy:
        runs-on: ubuntu-latest
        env:
            VERSION: 0.11.0
            UPPYBASE_URL: https://uptime.example.com
            SHOP_TOKEN: ${{ secrets.SHOP_TOKEN }}
        steps:
            - uses: actions/checkout@v7

            - name: Install uppy
              env:
                  GH_TOKEN: ${{ github.token }}
              run: |
                  name="uppy-$VERSION-linux-x86_64"
                  gh release download "v$VERSION" --repo uppybase/uppybase --pattern "$name.tar.gz"
                  gh attestation verify "$name.tar.gz" --repo uppybase/uppybase
                  tar -xzf "$name.tar.gz"
                  sudo install "$name/uppy" /usr/local/bin/uppy

            - name: Plan
              if: github.event_name == 'pull_request'
              env:
                  UPPYBASE_API_KEY: ${{ secrets.UPPYBASE_READ_KEY }}
              run: uppy plan

            - name: Apply
              if: github.event_name == 'push'
              env:
                  UPPYBASE_API_KEY: ${{ secrets.UPPYBASE_WRITE_KEY }}
              run: uppy apply --yes
```

GitHub gives no secrets to pull requests from forks, so there only `uppy validate` works.

To carry out exactly the plan somebody looked at, take the `fingerprint` that `uppy plan` prints and give it to `uppy apply --yes --expect <fingerprint>`.

Runs for the same scope wait for each other. When the connection breaks halfway, uppy asks again; you can also just run it again.

## Maintenance around a deploy

```shell
uppy maintenance run --tag shop --for 10m -- ./deploy.sh
```

This starts maintenance over everything with the tag `shop`, runs `./deploy.sh`, and ends the maintenance when it is done. The monitors are then checked right away, so a deploy that broke the site gives an alert.

A key with **maintenance** access is enough, and the safest to have on a machine that deploys.

- **What it covers**: `--tag`, `--group`, `--environment` and `--service`. A monitor has to match each option you use, and matches an option you repeat with any of its values. `--monitor <key>` adds single monitors.
- **How long**: `--for` is how long it lasts when the machine disappears, 10 minutes by default. Halfway uppy renews it, for as long as the command runs, up to `--max`, an hour by default. After that alerts are sent again, while the command goes on.
- **The command comes first.** When uppybase cannot be reached, uppy tries three times, warns, and runs the command anyway. It keeps trying in the background. With `--required` it does not run the command. A mistake of yours, such as a tag that does not exist, always stops it.
- **Ctrl+C and other signals** reach the command. Afterwards uppy ends the maintenance, which takes 3 seconds at most; press Ctrl+C again to skip that. On macOS a `kill -INT` from elsewhere to an uppy in the foreground of a terminal cannot be told from Ctrl+C, and is not passed on. Use `kill`, which sends `TERM`.
- **`--key`** gives the maintenance a key of your own, so that the next deploy uses the same record. Without it every run makes a new one. Deploys that can run at the same moment need a key each, or the first to finish ends the maintenance of both.

For work that is not one command there are separate steps. Always finish, also after an error:

```shell
uppy maintenance start --key deploy-shop --tag shop --for 15m
uppy maintenance renew --key deploy-shop --for 15m
uppy maintenance finish --key deploy-shop
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Fine |
| 1 | Any error, also in how the command was typed |
| 2 | There are changes. Only for `uppy plan --detailed-exitcode` |
| 3 | A conflict with what is stored, such as a monitor of another tool or a plan that changed |
| 4 | The server cannot be reached, or a proxy in front of it says that it is away |

`uppy maintenance run` ends with the code of its command. Other codes than that:

| Code | Meaning |
|---|---|
| 125 | uppy itself failed, and the command did not run |
| 126 | The command cannot be executed |
| 127 | The command does not exist |
| 128 + n | Signal n ended the command, such as 130 for Ctrl+C and 143 for `TERM` |

What happens to the maintenance never changes the code: when it cannot be finished, uppy warns and it runs out by itself.

## Connection

- `UPPYBASE_URL` can have a path, such as `https://example.com/uptime`. uppy does not follow redirects, so that the key goes nowhere else, and says where they point.
- An `http://` address gives a warning, unless it is this machine.
- Certificates are checked against those of your system, so your own certificate authority works once the system trusts it. A bare container needs the package `ca-certificates`.
- `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` are followed.

## Working on uppy

`cli/` is a crate of its own beside the server, with its own `Cargo.lock`. Run `cargo` inside `cli/`:

```shell
cargo test
cargo clippy --all-targets -- -D warnings
UPDATE_SCHEMA=1 cargo test --test schema    # after a change to resources/openapi.json
```

The tests run the real program against a server they make up. The decisions behind it are in [ADR 0041](../docs/adr/0041-uppy-is-a-thin-client-in-a-crate-of-its-own.md).
