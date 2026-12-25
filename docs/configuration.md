# Configuring Mediarr

Mediarr has two kinds of settings:

- **Process configuration**: where it listens, where it keeps its data, which database it
  uses, how it sits behind a reverse proxy. These are read once at start, from the command
  line, the environment and a configuration file. This page describes all of them.
- **Settings**: everything else (media management, profiles, indexers, download clients,
  sign-in, notifications and the rest). They live in the database and are changed in the web
  interface under **Settings** while Mediarr runs.

Where both name the same thing (the sign-in method, trusted proxies, the user header), the
process configuration wins over the stored setting. See [Sign-in](#sign-in-and-auth-modes).

## Where values come from

For each value, the first of these that gives it is used:

1. the command line (`--port 8080`),
2. the environment (`MEDIARR_PORT=8080`),
3. the configuration file (`port = 8080` under `[server]`),
4. the built-in default.

The database is the exception to mixing: the most specific place that names a database
(a PostgreSQL URL or a SQLite path) decides it as a whole, so a PostgreSQL URL in the
environment is never combined with a SQLite path from the file. A PostgreSQL schema given on the
command line or in the environment also goes with a URL from the file. A database variable or key
left empty counts as not set.

## Options and environment variables

| Option | Environment variable | Config file key | Default | Meaning |
|---|---|---|---|---|
| `--config FILE` | `MEDIARR_CONFIG` | | `config.toml` in the data directory, if present | The configuration file. A file named here must exist. |
| `--data-dir DIR` | `MEDIARR_DATA_DIR` | `data-dir` | `./data` | Directory for the database, logs, caches and backups. In the file, only allowed in a file named with `--config` (a file found in the data directory cannot move it). A relative path in the file is taken from the file's folder. |
| `--bind ADDRESS` | `MEDIARR_BIND` | `[server] bind` | `127.0.0.1` | Address to listen on. `0.0.0.0` listens on every IPv4 address, `::` on every address. The default reaches only this machine. |
| `--port PORT` | `MEDIARR_PORT` | `[server] port` | `7979` | Port to listen on. |
| `--url-base PATH` | `MEDIARR_URL_BASE` | `[server] url-base` | none | Path Mediarr is served under behind a reverse proxy, such as `/mediarr`. `mediarr`, `/mediarr` and `/mediarr/` mean the same. Letters, digits, `-`, `_`, `.` and `~` in each segment. |
| `--allowed-host NAME` (repeatable) | `MEDIARR_ALLOWED_HOSTS` (comma-separated) | `[server] allowed-hosts` (list) | none | Host names Mediarr answers to, besides IP addresses and `localhost`. `*` accepts any name. |
| `--postgres-url URL` | `MEDIARR_POSTGRES_URL` | `[database] postgres-url` | none | Use PostgreSQL. `postgres://USER:PASSWORD@HOST:PORT/DATABASE`. Prefer the environment or the file: command lines are visible to other users. |
| `--postgres-schema NAME` | `MEDIARR_POSTGRES_SCHEMA` | `[database] postgres-schema` | the server's default (`public`) | PostgreSQL schema the tables live in. Only with a PostgreSQL URL. |
| `--sqlite-path FILE` | `MEDIARR_SQLITE_PATH` | `[database] sqlite-path` | `mediarr.db` | SQLite database file. A relative path is inside the data directory. [Safe mode](#safe-mode), and so an import from other applications, needs it inside the data directory. |
| `--log-level LEVEL` | `MEDIARR_LOG_LEVEL` | `[log] level` | `info` | Lowest level shown on the console: `trace`, `debug`, `info`, `warn` or `error`. |
| `--safe-mode [BOOL]` | `MEDIARR_SAFE_MODE` | `safe-mode` | `false` | Run in safe mode. `--safe-mode` alone means `true`. See [Safe mode](#safe-mode). |
| `--workers N` | `MEDIARR_WORKERS` | `workers` | `4` | How many background commands may run at once, 1 to 64. With more than one, commands that can go on for hours, such as a refresh of the whole library, together leave one place to the others. The update of the [local copies](#local-copies) of metadata, the look at the downloads, the import of finished ones and the check for new releases take none of them. |
| `--auth-method METHOD` | `MEDIARR_AUTH_METHOD` | `[auth] method` | the stored setting (`forms`) | Sign-in method: `none`, `basic`, `forms` or `external`. Overrides Settings › Users. |
| `--trusted-proxy NETWORK` (repeatable) | `MEDIARR_TRUSTED_PROXIES` (comma-separated) | `[auth] trusted-proxies` (list) | none | Address (`192.168.1.2`) or network (`172.30.0.0/24`, `fd00:30::/64`) of a reverse proxy whose forwarded headers are believed. Added to the proxies named in Settings › Users. |
| `--auth-user-header HEADER` | `MEDIARR_AUTH_USER_HEADER` | `[auth] user-header` | the stored setting (`Remote-User`) | Header a trusted proxy names the signed-in user in, with the `external` method. |
| `--tray` | `MEDIARR_TRAY` | | `false` | Show an icon in the desktop's system tray with Open, the status and Quit. Only in builds with the cargo feature `tray`; see [the tray icon](install.md#the-tray-icon). |
| `--openapi` | | | | Print the description of the HTTP API (OpenAPI 3.1, JSON) and exit. |
| `--help`, `--version` | | | | Print help or the version and exit. |

Other environment variables:

| Variable | Meaning |
|---|---|
| `MEDIARR_LOG` | Console levels per component, for troubleshooting: levels separated by commas, each for everything (`debug`) or for one component (`mediarr_db=debug`), such as `warn,mediarr_indexers=debug`. A value that is not understood stops the start. |
| `MEDIARR_LIVE_ENV` | Names a read-only services file. See [Read-only services](#read-only-services). |
| `TZ` | Time zone of schedules, such as the hour of the scheduled backup, where the system does not set one (containers). Log files and the console always write times in UTC, which end in `Z`. |
| `PATH` | Where `ffprobe`, `ffmpeg`, `fpcalc` and the other [programs Mediarr runs](install.md) are looked for, unless their location is set in Settings. |
| `MALLOC_ARENA_MAX` | Linux with glibc only: from how many areas the C library hands out memory. Mediarr sets it to the number of processors, but at least `2` and at most `8`. With fewer it holds less memory after pages of a large library, with more it answers faster when many are read at once. A number of your own is left as it is. The number counts only from the start of a program, so Mediarr starts itself again once right at the beginning, in place and with the same process id. |
| `MEDIARR_PACKAGE`, `MEDIARR_PACKAGE_MESSAGE` | For those who package Mediarr, set where it runs or where it is built. The first names what updates it (`docker` in the container image, or the name of a package manager) and turns off [updating in place](install.md#updating-in-place). The second is shown in System › Health; it may start with `Warn:` or `Error:`. |
| `MEDIARR_DB_CONNECT_LOG` | Development only: names a file where each database connection is recorded. An installation has no use for it. |

The container image also reads `PUID`, `PGID`, `UMASK` and `EXTRA_GIDS`; see
[install.md](install.md#docker).

### Subcommands

| Command | Meaning |
|---|---|
| `mediarr` | Run the application. |
| `mediarr migrate --from SOURCE … [--sqlite [NAME=]PATH …] [--map-folder THEIRS=HERE …] [--dry-run] [--overwrite] [--markdown]` | Import existing installs while Mediarr is stopped. See [migration.md](migration.md). |
| `mediarr restore [BACKUP]` | Restore a backup while Mediarr is stopped, by its name in the backup folder or by the path of a backup file. Without one, list the backups. Works on a database that a newer version has upgraded. See [Going back to an older version](install.md#going-back-to-an-older-version). |
| `mediarr lift-safe-mode --real-data-may-change` | Take the safe-mode mark off the data while Mediarr is stopped. See [Safe mode](#safe-mode). |

The subcommands use the same options as the application (`--data-dir`, `--postgres-url`,
`--config` and so on), given before the subcommand:
`mediarr --data-dir DIR migrate --dry-run --from radarr=http://192.168.1.10:7878,KEY`. Run them
as the user Mediarr runs as, so that it can read what they write.

#### With the systemd service

The service runs as the user `mediarr` and takes its settings from `/etc/mediarr/mediarr.env`. A
command typed by hand has neither. `systemd-run` gives it both; define this once in your shell:

```sh
mediarr_cli() {
  sudo systemd-run --quiet --pipe --wait --collect --description='Mediarr command' \
    -p User=mediarr -p EnvironmentFile=-/etc/mediarr/mediarr.env \
    /usr/local/bin/mediarr --data-dir /var/lib/mediarr "$@"
}
```

Then `mediarr_cli lift-safe-mode --real-data-may-change`, for example.

- Do not run a command with `sudo` alone: what it creates belongs to root, such as
  [`token.key`](#the-data-directory), and the service cannot read it
  (`sudo chown -R mediarr:mediarr /var/lib/mediarr` repairs that).
- `sudo -u mediarr` does not read `mediarr.env`.
- A file a command is given, such as a database copy, needs its full path and must be readable
  by `mediarr`.
- `sudo` writes the whole command to the system log, API keys included. How to leave them out is
  under [The command line](migration.md#the-command-line) of an import. (Without
  `--description`, systemd would write it down as well.)
- With [the self-update drop-in](install.md#updating-in-place) the program is
  `/opt/mediarr/mediarr`. Variables you set in a drop-in of the unit are added as
  `-p Environment=NAME=value`.

## The configuration file

The file is TOML. Every key is optional; a key Mediarr does not know is an error, so a
misspelling is noticed. Without `--config`, `config.toml` in the data directory is read when it
exists.

```toml
# Only in a file named with --config:
# data-dir = "/var/lib/mediarr"

safe-mode = false
workers = 4

[server]
bind = "0.0.0.0"
port = 7979
url-base = "/mediarr"
allowed-hosts = ["mediarr.example.com", "media.example.com"]

[database]
# Either PostgreSQL ...
postgres-url = "postgres://mediarr:secret@localhost:5432/mediarr"
# The schema must exist already (see "PostgreSQL" below); without this line it is public.
postgres-schema = "mediarr"
# ... or SQLite, not both:
# sqlite-path = "mediarr.db"

[log]
level = "info"

[auth]
method = "external"
trusted-proxies = ["127.0.0.1"]
user-header = "Remote-User"
```

The file may hold a database password: keep it readable only by the user Mediarr runs as.
A backup holds a copy of the file with every secret removed.

## The data directory

The data directory belongs to Mediarr. It holds:

| Path | What |
|---|---|
| `mediarr.db` (with `-wal` and `-shm` files) | The SQLite database, unless PostgreSQL is used or `sqlite-path` points elsewhere. |
| `config.toml` | The configuration file, when you write one here. |
| `logs/` | Log files. Their level, size and how many are kept are set in Settings › General, Logging. |
| `backups/` | Backups, in a folder per kind (`manual/`, `scheduled/`, `update/`). The folder can be moved in Settings › General. |
| `cache/` | Scratch files of the subtitle work. Can be deleted while Mediarr is stopped; it fills it again. |
| `import-scripts/` | A small note for each import with a script of yours that is under way, so that Mediarr can undo the import when it was stopped in the middle. The note goes when the import is over. |
| `metadata/images/` | Pictures. One that is only shown small, such as the posters of the library, is kept as copies up to 500 pixels high; the original is kept only when it is shown or written to a folder at its own size. The room for them is *Most megabytes of pictures* in Settings › Metadata, 2048 by default; System › Health says when the library needs more. Can be deleted while Mediarr is stopped; it fills it again. |
| `copies/` | The [local copies](#local-copies) of metadata sources, one `SOURCE.sqlite` file each, unless another folder is set in Settings › Metadata. They can be deleted while Mediarr is stopped; it fills them again, which for TMDB takes a day or more. |
| `Definitions/Custom/` | [Indexer definitions of your own](#indexer-definitions-of-your-own). You put them there, and nothing can bring them back. Not part of a [backup](#backups). |
| `restore/` | A restored backup on SQLite that waits for the next start. |
| `mediarr.db.before-restore` | The SQLite database that the last restore replaced. Can be deleted. |
| `updates/` | The cloned repository (`updates/source`) and the build output (`updates/target`) of [in-place updates](install.md#updating-in-place). |
| `token.key` | The key that the tokens of the media servers, and of the people who sign in with Plex, are encrypted with in the database. Made when the first token is stored. Not part of a [backup](#backups). |
| `mediarr.lock`, `mediarr.db.lock` | Held while Mediarr runs, so that a second process on the same data stops at once. |
| `safe-mode` | Present when the data holds an import from real installs. See [Safe mode](#safe-mode). |

Defaults per installation method:

| Installation | Data directory |
|---|---|
| Docker | `/config` (a volume) |
| systemd unit | `/var/lib/mediarr` |
| macOS launchd agent | `~/Library/Application Support/Mediarr` |
| Windows service | `C:\ProgramData\Mediarr` |
| Running `mediarr` by hand | `./data`, below the working directory |

The database holds your passwords and keys as they are. On Linux and macOS, Mediarr therefore keeps
the database files and the backups readable by its own account only. It makes a new data directory
for that account alone, and takes the rights of everybody outside the owner and the group away
from one that is there already, at every start. When you move the backups to a network share,
which may know no such rights, protect that folder yourself.

### Indexer definitions of your own

A Cardigann definition (a `.yml` file) in `Definitions/Custom/` adds an indexer, or takes the place
of the bundled definition of the same name. Mediarr reads the folder when it starts and with the
task *Indexer Definition Update* (System › Tasks), once a day or when you run it.

Eight definitions of Prowlarr are not bundled, because no licence is stated for them: `alingpt`,
`alingpt-api`, `astratorrent`, `brasiltracker`, `deep-water-api`, `rudub`, `torrentproject2` and
`tr4ker`. To use one, put the file of that name, such as `tr4ker.yml`, into the folder.

## Databases

### SQLite

The default. Nothing to set up: the file is created in the data directory on first start.
SQLite suits most installations, up to libraries of tens of thousands of titles. Keep the data
directory on a local disk; a database on a network share (NFS, SMB) can be damaged by the
share's locking.

### PostgreSQL

Set a connection URL with `--postgres-url`, `MEDIARR_POSTGRES_URL` or `[database] postgres-url`.
Mediarr needs an existing, empty database and a user that may create tables in it; it creates
and upgrades its tables itself on start.

```sql
CREATE USER mediarr WITH PASSWORD 'a-long-random-password';
CREATE DATABASE mediarr OWNER mediarr;
```

```sh
MEDIARR_POSTGRES_URL='postgres://mediarr:a-long-random-password@db.lan:5432/mediarr'
```

To keep Mediarr's tables apart from others in a shared database, give a schema with
`MEDIARR_POSTGRES_SCHEMA`. Mediarr does not create the schema, and does not start while it is
missing: create it first, connected to Mediarr's database. In `psql`:

```sql
\c mediarr
CREATE SCHEMA mediarr AUTHORIZATION mediarr;
```

Use percent-encoding for special characters in the password
(`@` as `%40`). Options of the connection go into the URL's query, such as
`?sslmode=require`. Without `sslmode`, the connection is encrypted when the server offers it, and
its certificate is not checked. With `sslmode=verify-ca` or `sslmode=verify-full` the certificate
is checked against the certificate store of the system. For one from an authority of your own,
install that authority's certificate on the system or name its file:
`?sslmode=verify-full&sslrootcert=/config/ca.pem`.

**Choose the database when you set Mediarr up.** An installation cannot be moved from SQLite to
PostgreSQL or back: nothing converts the data, and a [backup](#backups) is restored only on the
kind of database it was made on. Started on the other kind, Mediarr is a new, empty
installation. The old database stays as it was, so putting the old setting back returns to it.

## URL base

Without a URL base, Mediarr is served at the root of its address
(`https://mediarr.example.com/`). Behind a reverse proxy that serves several applications
under paths of one host name, set the URL base to the path:

```sh
MEDIARR_URL_BASE=/mediarr
```

Mediarr then serves everything (the web interface, `/mediarr/api/v1/…`, the realtime channel,
the Newznab and Torznab feeds) below `/mediarr`, sends `/` to `/mediarr/`, and answers `404`
elsewhere. The proxy passes the path on unchanged: do not strip it. Changing the URL base
takes a restart. Example proxy configurations are in
[`packaging/reverse-proxy/`](../packaging/reverse-proxy/).

## HTTPS

A reverse proxy in front usually takes the HTTPS connections. Mediarr can do it by itself too: in
Settings › General, Host, turn on *Serve over HTTPS too*, name the certificate file (PEM, with the
full chain) and its key file, and restart. It then answers on the *HTTPS port*, 7980 by default,
besides the HTTP port. In a container, publish that port as well.

## Allowed hosts

A browser can be made to send requests to any address on behalf of a page it shows (DNS
rebinding). To keep other sites out, Mediarr answers only to IP addresses, `localhost`, and
the host names listed in allowed hosts; any other name gets `421 Misdirected Request`, and a
warning is logged that names the host.

List every name Mediarr is opened under:

```sh
MEDIARR_ALLOWED_HOSTS=mediarr.example.com,mediarr.lan
```

Behind a trusted proxy that sends `X-Forwarded-Host`, the forwarded name is the one checked.
`*` turns the check off; use it only when Mediarr is reachable through nothing but a proxy
that checks the name itself.

Requests that change something, and the realtime channel, must also come from a page of the
same origin; requests from programs (with an API key, no browser) are not affected.

## Trusted proxies

Behind a reverse proxy, every connection comes from the proxy. The proxy tells who the
visitor is in headers, and Mediarr believes them only from a trusted proxy:

| Header | Used for |
|---|---|
| `X-Forwarded-For` | The visitor's address: the last address in the chain that is not itself a trusted proxy. It is what sessions record, what the sign-in limit counts, and what "local addresses" sign-in exemption looks at. |
| `X-Forwarded-Proto` | `https` marks the session cookie `Secure`. |
| `X-Forwarded-Host`, `X-Forwarded-Port` | The host name and port the browser used, for the allowed-hosts and same-origin checks. |
| The user header (`Remote-User`) | The signed-in user, with the `external` method. |

From any other address these headers are ignored: a visitor cannot claim another address or
user by sending them.

Name the proxy by the address it connects to Mediarr from:

```sh
MEDIARR_TRUSTED_PROXIES=127.0.0.1                 # proxy on the same machine
MEDIARR_TRUSTED_PROXIES=172.30.0.10               # a proxy container with a fixed address
MEDIARR_TRUSTED_PROXIES=10.0.0.5,fd00:10::5       # two proxies
```

A network (`172.30.0.0/24`) can be named too. Everything that connects from it is then believed,
so name one only when nothing but the proxy is on it.

Trusted proxies can also be listed in Settings › Users; both lists count.

### Trusted proxies in Docker

Do not name Docker's whole address range (`172.16.0.0/12`), and do not publish Mediarr's port to
the network when a proxy signs people in. Docker relays some visitors of a published port itself:
those who come over IPv6, and as a rule all of them with Docker Desktop or rootless Docker.
Mediarr sees them arrive from the gateway of its Docker network. When that address is trusted,
whoever reaches the port is believed to be the user they name. They also look like visitors from
your own network, so do not exempt local addresses from signing in there.

- **The proxy is a container too.** Put both on one network, name the proxy's address on it, and
  publish no port of Mediarr. What to add, for example in a second compose file:

  ```yaml
  services:
    mediarr:
      environment:
        MEDIARR_TRUSTED_PROXIES: "172.30.0.10"
      networks: [default, proxy]
      ports: !reset []              # only the proxy reaches Mediarr
    traefik:                        # or nginx, Caddy
      networks:
        proxy:
          ipv4_address: 172.30.0.10
  networks:
    proxy:
      ipam:
        config:
          - subnet: 172.30.0.0/24
  ```

  `!reset` takes away the port that `docker-compose.yml` publishes. A plain `ports: []` in a
  second file does not: Compose joins the lists of both files.

  For Traefik, [`packaging/reverse-proxy/traefik-labels.yml`](../packaging/reverse-proxy/traefik-labels.yml)
  has the Mediarr side of this.
- **The proxy runs on the Docker host.** Publish the port to the host alone: in
  `docker-compose.yml` itself, write `127.0.0.1:7979:7979` in place of `7979:7979` (in a second
  file it would only be added to the open port). The proxy then connects from the gateway of
  Mediarr's network; name that one address. A fixed subnet, as above, keeps it from changing
  when the network is made again. This prints it:

  ```sh
  docker inspect -f '{{range .NetworkSettings.Networks}}{{println .Gateway}}{{end}}' mediarr
  ```

## Sign-in and auth modes

The sign-in method is chosen in Settings › Users, or fixed with `--auth-method` /
`MEDIARR_AUTH_METHOD` / `[auth] method`. When fixed, the configuration wins over the stored
setting, and the start-up log says so.

| Method | Behaviour |
|---|---|
| `forms` (default) | Mediarr's sign-in page with a session cookie. People sign in with a Mediarr account, or with a Plex, Jellyfin or Emby account of the servers set up in Settings › Media servers, as enabled in Settings › Users. |
| `basic` | The sign-in page, and besides it the browser's own question for a user name and password (HTTP Basic), with a Mediarr account. |
| `external` | A proxy in front signs people in and names the user in a header. Mediarr believes the header only from a trusted proxy. |
| `none` | Nobody signs in: every visitor acts as the owner. Only for an installation nobody else can reach. |
| OpenID Connect | The sign-in page sends people to your [single sign-on provider](#single-sign-on). Chosen in Settings › Users only. |

With every method, programs use an API key (`X-Api-Key` header or `apikey` query parameter),
made per user in the profile page. The first visit to a new installation asks for the owner
account.

**Local addresses.** Settings › Users, "Signing in is needed", can be set to "Except from
this network (as the owner)": requests from private and loopback addresses then act as the
owner without signing in. "Except from this machine (as the owner)" does so for loopback addresses
alone. Behind a proxy, name it as trusted, or every visitor looks local.

**Locked out.** If a proxy or a provider that signs people in stops working, restart Mediarr with
`--auth-method forms` (or `MEDIARR_AUTH_METHOD=forms`) and sign in with a Mediarr account. The owner
can always sign in with a password.

### Single sign-on

People can sign in with an OpenID Connect provider, such as Authentik, Authelia or Keycloak:

1. In Settings › General, Host, set the *Application URL*, the address people open Mediarr at.
2. At the provider, register Mediarr as a client with the redirect address
   `<application URL>/api/v1/auth/oidc/callback`.
3. In Settings › Users, turn on *Single sign-on (OpenID Connect)* to have a button for it on the
   sign-in page, or choose it under *How people sign in* to go to the provider at once. Enter the
   issuer (an `https://` address), the client ID, and the client secret, or the path of a file that
   holds it.

A person signs in as the user with the email address the provider has verified. *Who may sign in*
narrows that to the addresses you name, and *Make users of those allowed* lets in those who have no
account here yet, with the default permissions. When the provider is chosen under *How people sign
in*, adding `/?local` to Mediarr's address shows the sign-in page.

### Forward authentication

With Authelia, Authentik or another proxy that signs people in:

1. Set up the owner first with the `forms` method, using the same user name (or email) the
   proxy will send. If people the proxy names who have no account yet should get in too, turn
   on "Make users the proxy names" in Settings › Users: such a user is then made with the
   default permissions. The setting cannot make the owner for you, because only someone who is
   signed in can turn it on.
2. Configure the proxy to send the user name in a header on every request and to remove that
   header from what browsers send. Authelia sends `Remote-User`; Authentik sends
   `X-authentik-username`.
3. Start Mediarr with:

   ```sh
   MEDIARR_AUTH_METHOD=external
   MEDIARR_TRUSTED_PROXIES=127.0.0.1         # the address the proxy connects from
   MEDIARR_AUTH_USER_HEADER=Remote-User      # or X-authentik-username
   ```

4. Make the proxy the only way in: whoever reaches Mediarr's port directly goes around the
   proxy's sign-in. With the proxy on the same machine, leave `MEDIARR_BIND` at `127.0.0.1`. In
   Docker, see [Trusted proxies in Docker](#trusted-proxies-in-docker).

A request from a trusted proxy without the header is not signed in; one with a user name
Mediarr does not know is refused (unless users are created).

Programs with an API key need no user header. The proxy can let two kinds of request through
without signing in, because Mediarr checks the key itself and refuses a wrong one:

- the Newznab/Torznab feeds (`/<id>/api`, `/<id>/download`);
- requests to the API with an `apikey` parameter that is not empty. An empty one counts as none,
  and Mediarr then looks at the session cookie.

Keep Mediarr's own sign-in, everything below `/api/v1/auth`, behind the proxy even when the
address carries an `apikey`. Whoever reaches it from outside can sign in with a Mediarr password
alone, and the proxy's second factor is not asked for.

Ready-made configurations for nginx, Caddy and Traefik with Authelia and Authentik are in
[`packaging/reverse-proxy/`](../packaging/reverse-proxy/).

## Safe mode

In safe mode Mediarr reads but does not change anything outside its own data directory:

- no file in the library or the download folders is created, moved, renamed, changed or
  deleted, and no folder is made there;
- no programs are run except the readers `ffprobe`, `mediainfo` and `fpcalc`;
- no state-changing call goes to download clients or media servers (no grabs, no removals,
  no library scans). Downloads are followed, but a finished one is not imported, and a failed one is
  not blocklisted, removed or replaced: both happen at the first check of the downloads after safe
  mode is lifted;
- indexers are tested, signed in to and searched, but the file of a release is not fetched from
  them, because a site counts that as a grab. The proxy set in Settings › General is used, but none
  of the HTTP and SOCKS proxies under Indexers › Proxies: an indexer that has one is not searched
  until safe mode is lifted;
- no notification is sent: no message, mail, webhook or custom script, so nobody hears of a request
  or an issue either. The Test button says that safe mode refused it. None of this counts as a
  failure of the service, and what happens in safe mode is not sent later;
- no subtitle is searched for, downloaded or translated, because it could not be written;
- maintenance rules that delete something run as dry runs only;
- import lists are read, also those whose address you typed in. Those that are signed in at Trakt or
  Spotify renew their access there, which is the one thing they send. A list is not read when its
  address leads on to another host, to another port or from https back to http, or has a semicolon
  after its question mark. The message of the sync then names the list and says *not read because
  safe mode is on*; it does not count as a failure of the service;
- everything else works: browsing, metadata, making and approving requests, signing in, reports.

Turn it on with `--safe-mode`, `MEDIARR_SAFE_MODE=true` or `safe-mode = true`.

An import from real installs ([migration.md](migration.md)) puts the data into safe mode for
good: it marks the database and the data directory, and from then on Mediarr only runs on that
data in safe mode, whatever the options say. To end it, stop Mediarr and run:

```sh
mediarr --data-dir DIR lift-safe-mode --real-data-may-change
# With the systemd service (see "Subcommands"):
mediarr_cli lift-safe-mode --real-data-may-change
```

with the same data directory and database options the application uses, as the user it runs
as ([with the systemd service](#with-the-systemd-service)). There is no way to lift it from the
web interface or the API.

With SQLite, safe mode needs the database **inside the data directory**, because nothing outside
it may be written. When `--sqlite-path` points elsewhere, or the database file is a link that
leads elsewhere, Mediarr does not start in safe mode, and it cannot take an import. Stop Mediarr
first, move the file into the data directory as `mediarr.db` (together with the `-wal` and `-shm`
files beside it, if there are any, as `mediarr.db-wal` and `mediarr.db-shm`), and take the setting
out.

## Read-only services

A read-only services file lists services that Mediarr may only read from: GET requests and
the sign-in handshakes needed to read, nothing that changes state. It guards existing
installs while Mediarr is tried beside them. Mediarr reads every file named `.env.live` in its
working directory, the directory of its executable, or a directory above either, and the
file `MEDIARR_LIVE_ENV` names. It reads them when it starts.

**While such a file is there, what it does not list is refused too.** Outside safe mode Mediarr
then sends no request to an address on this machine or on a private network that no file lists,
and none to another port of a machine that one lists: not to download clients, media servers,
indexers or a FlareSolverr you set up in Mediarr itself.
A listed service can only be read from, whatever Mediarr is set up to do with it. Public
addresses are not affected as long as every listed host name can be looked up. So the file is for
trying Mediarr beside existing installs. To let Mediarr take over, remove every such file, and
`MEDIARR_LIVE_ENV` with it (a variable that names a file that is not there stops the start), then
restart.

**List the services by IP address**, or by a name that the machine or container Mediarr runs in can
look up. While a listed name has no address, Mediarr cannot tell that service from any other and
refuses every request that does not go to another listed service: to public addresses too, and in
safe mode too. Metadata, indexers and import lists then all fail, and System › Health names the
entry. Names that often have no address are those of containers on another Docker network, those
only your desktop knows, and those of machines that are switched off.

```sh
# Address and key of each service; a second install gets _2, _3 ...
RADARR_URL=http://192.168.1.10:7878
RADARR_API_KEY=0123456789abcdef0123456789abcdef
RADARR_2_URL=http://192.168.1.10:7879
RADARR_2_API_KEY=fedcba9876543210fedcba9876543210
SONARR_URL=http://192.168.1.10:8989
SONARR_API_KEY=00112233445566778899aabbccddeeff
QBITTORRENT_URL=http://192.168.1.10:8080
QBITTORRENT_USERNAME=admin
QBITTORRENT_PASSWORD=secret
```

Known services: `SONARR`, `RADARR`, `LIDARR`, `PROWLARR`, `BAZARR`, `QBITTORRENT` (or `QBIT`),
`SABNZBD`, `NZBGET`, `TRANSMISSION`, `DELUGE`, `PLEX`, `JELLYFIN`, `EMBY`, `JELLYSEERR`,
`OVERSEERR`, `TAUTULLI`. Keys end in `_URL`, `_API_KEY`, `_USERNAME`, `_PASSWORD`, `_TOKEN` or
`_CONTACT`. A line that is not understood stops Mediarr from starting, so that no service is left
unguarded by a typing error. System › Status lists the read-only services.

**To keep a record** of the requests, make a folder named `evidence` beside the file and restart.
Every request Mediarr sends or refuses is then added to `evidence/live-guard.jsonl`, without its
keys. Nothing shortens that file; without the folder there is no record.

## Metadata provider keys

Mediarr gathers metadata through its own gateway and its own cache, with your API keys. Keys
are entered in Settings › Metadata and kept in the database; the interface never shows them
again. A backup holds the database, keys included, so keep backups private.

| Provider | Key | Used for |
|---|---|---|
| TMDB | API key or API read access token (free account at themoviedb.org) | Movies, series details and artwork, Discover, people, collections |
| TheTVDB | API key, and a subscriber PIN for keys that need one | Series and episodes, and movies TMDB does not have. A series numbered by TheTVDB, as every series imported from Sonarr is, is only brought up to date with this key. |
| fanart.tv | API key; optionally a personal client key | Artwork |
| AcoustID | Application API key, and from 2027 your own user API key | Identifying music files by their audio fingerprint |
| OMDb | API key (free at omdbapi.com, for 1000 requests a day) | Ratings of IMDb, Rotten Tomatoes and Metacritic, on the pages of films and series under Discover |
| MusicBrainz, Cover Art Archive, TVmaze, TheXEM, Anime-Lists | none | Music, album art, series, scene and anime numbering |

From 1 January 2027 AcoustID wants a second key with every lookup: the user API key of an AcoustID
account, shown at <https://acoustid.org/api-key> after signing in. Without it, lookups are refused
from then on, and the AcoustID card says that a user key is needed.

Settings › Metadata also sets the order providers are asked in per media type, the contact
address sent to providers that ask for one (MusicBrainz), how long to wait for rate limits,
and the cache size. When a provider cannot be reached, answers come from the cache. A key a provider
refuses is reported in System › Health and tried again after an hour.

**Series keep their numbering.** Every provider numbers seasons and episodes its own way, so
another provider does not take over a series whose episodes it lists differently. The exception is
TheTVDB, whose numbers releases follow: once it has a key, series that came from TVmaze or TMDB get
its seasons and episodes at the next refresh, and files whose number it does not have are no longer
linked; they stay on disk. Without a key for TheTVDB, series whose episodes come from it stay as
they are, and System › Health says how many wait for a key.

**Hide adult titles** (Settings › Metadata, off by default) leaves adult titles out of searches
and Discover, whether they come from the source or from a local copy.

### Local copies

Mediarr can keep a copy of a metadata source on this machine and read it instead of the
source. Each source is set in Settings › Metadata, Local copies:

| Mode | Behaviour |
|---|---|
| Live | Every question goes to the source. |
| Local first | What the copy holds is answered from it; the rest is asked of the source and kept in the copy. |
| Local only | The source is never asked when something is looked up; only the update of the copy reads from it. |

A TMDB copy holds titles only. With **Local only**, movie collections, people, Discover and the
import lists of TMDB do not work; use **Local first** to keep them.

**Copies are on from the first start.** A new installation is set as below and begins to fill its
copies as soon as it runs, before anything is set up, in safe mode too:

| Source | Set to | How it is copied |
|---|---|---|
| TMDB | Local first | Every movie and series, whole, adult titles included: first an index from TMDB's daily export of identifiers, then each title, then only what TMDB's change lists name. It needs your TMDB key, and starts as soon as one is entered. Over a million titles at 20 requests a second take a day or more and several gigabytes. |
| TVmaze | Local first | Every show, whole: TVmaze's list of shows, then each show, then the shows it lists as updated. It needs no key and starts at once. The list alone is some 200 MB within minutes; the shows and their episodes add to it for about a day. |
| TheXEM, Anime-Lists | Local only | Small; read whole at every update. No key. |
| MusicBrainz | Live | Too large to copy here. Run your own MusicBrainz server (the official `musicbrainz-docker` setup loads MusicBrainz's database and keeps it current) and give its address; Mediarr asks it in place of musicbrainz.org, without the limit of one request a second. When your server does not answer, its card and System › Health say so. |

On a metered connection or a small disk, change this as soon as the owner account exists, and
before you enter a TMDB key. Setting a source to **Live** ends the use of its copy and stops a fill
that is running. **Pause the daily update** stops the requests of the update; what the copy holds
is then used for as long as an answer in the cache, asked of the source again after that, and used
when the source cannot be reached. Neither removes the file; **Delete the copy** frees its space.

Copies update themselves once a day, side by side within each source's rate limit, and at a start
when the last update is most of a day old. A first fill stops with Mediarr and resumes where
it left off; until a copy has been filled once it is not relied on, and what it lacks is asked of
the source in either mode. A filled copy answers what it holds even when its source has no key or
refuses it. Each copy can be updated now. Each is a database file of its own in `copies/` in the
data directory, or the folder set as *Folder of the copies*, so it can live on another disk and be
thrown away whole. Nothing is added to a copy while less than 2 GB are free on its disk.

## Outgoing requests

Mediarr sends nothing about you or your installation anywhere: no telemetry, no crash reports,
no update checks. It talks only to the services you set up and the metadata sources and lists
you use. On a new installation these include TVmaze, TheXEM and Anime-Lists from the first start,
for their [local copies](#local-copies).

- **Proxy.** The proxy set in Settings › General carries the web requests Mediarr makes, in safe
  mode too, and not only those of indexers: download clients, media servers, metadata, lists,
  subtitle providers, the notifications sent over the web, and `git`, `bun` and `cargo` of an
  [in-place update](install.md#updating-in-place). An indexer that shares a tag with one of the
  proxies under Indexers › Proxies goes through that one instead.
  - *Hosts reached directly* lists names, addresses and networks that do not go through it.
  - *Reach this machine and private networks directly* is on unless you turn it off. It covers
    private addresses, `localhost`, names without a dot, and names ending in `.localhost`, `.local`,
    `.lan`, `.home.arpa` or `.internal`. Any other name goes to the proxy, also when it leads to a
    machine of yours; put it on the list. A package registry of yours at a name without a dot
    belongs there too, for `bun` and `cargo` in an in-place update.
  - Host names are left to the proxy to look up. In safe mode, or with a
    [read-only services](#read-only-services) file, they are looked up on this machine as well.
  - `bun` fetches the web interface's packages over an HTTP proxy only, not a SOCKS one. With a
    SOCKS proxy set, an in-place update that has to build (a repository, a source folder or a
    source archive) stops before `bun install` with a message that says so; set an HTTP proxy for
    the update, or update from a release archive, which is built already and needs no `bun`.
- **What the proxy does not carry.** These connect directly, so they show your own address, and
  fail on a network that only lets the proxy out:
  - mail: the connection to your mail server;
  - the clock check, which asks the time server over UDP;
  - a repository for an in-place update reached with an `ssh://`, `git@host:path` or `git://`
    address: `git` reaches those directly. Give its `https://` address to have it go through the
    proxy;
  - your custom scripts. They read `HTTPS_PROXY`, `HTTP_PROXY` and `NO_PROXY` from Mediarr's own
    environment, so set those for the service if they should use a proxy;
  - the reading of your existing installs during an [import](migration.md).
- **Certificates.** *Certificate validation* in Settings › General, Host, holds for web requests and
  for mail alike; certificates are checked against the store of the system. With *Disabled for local
  addresses*, a name that goes through the proxy counts as local only when it is written as one, as
  above.
- **Clock check.** A health check asks a time server whether this machine's clock is right,
  because indexer sign-ins and signed requests fail when it is off: a warning at five minutes,
  an error at a day. The server is `pool.ntp.org` by default; set *Time server* in
  Settings › General (a host name or address, with `:port` when it is not 123) to your router
  or NAS to keep the question on your network.
- **TRaSH guide.** Once you have picked something from the guide, Mediarr asks `api.github.com`
  once a day whether the guide has changed, and downloads it from `codeload.github.com` when it
  has. With nothing picked, GitHub is asked only when you press **Check for changes**.
- **Anime in import lists.** Lists of AniList, MyAnimeList and Simkl with anime that have no id at
  TheTVDB or TMDB read the ids from the project
  [Fribb/anime-lists](https://github.com/Fribb/anime-lists) (`raw.githubusercontent.com`), at most
  once a day.

## Notes on some settings

- **Import lists that clean the library** (*Clean library level*, Settings › Import lists) do so only
  when every enabled list was read whole; a list says when part of it is not known. The one level
  holds for movies, series and music together.
- **Scan after imports** (Settings › Media servers) asks the server for the folder that something was
  imported into. A server that sees the files under another path is asked to look through its
  libraries of that kind instead. To have it look at the one folder, set how the paths differ (*Map
  Paths From* and *Map Paths To*) in a Plex or Emby / Jellyfin connection under Settings › Connect.
  After a subtitle was changed, only a server that has the folder under the same path is asked, and a
  library that is turned off in Mediarr never is.
- **Import using a script** (Settings › Media management) runs your script in the middle of an
  import. Until it ends, or is stopped after five minutes, Mediarr does not scan, rename, move or
  delete files of the same movie, series or artist: a request for that is answered with status 409,
  and a command such as `RescanSeries` waits. So the script must not wait for one. To have something
  done after an import, use a *Custom Script* connection with the event for finished imports.

## Backups

Mediarr backs itself up: a zip archive with the database (on PostgreSQL, one file of rows per
table) and a copy of the configuration file with its secrets removed.

- **On schedule**: every 7 days, on Sunday at 3 in the morning, kept 28 days. Settings › General,
  Backups changes all of that; 0 days between backups turns them off.
- **By hand**: System › Backups › Back up now. Kept until you delete them.

Backups are in `backups/` in the data directory unless another folder is set. Restore from
System › Backups, from a listed backup or an uploaded archive, then restart Mediarr: what it
holds in memory describes the old data. On PostgreSQL the restore replaces the data in one
transaction at once; on SQLite the checked copy waits and is put in place at the next start,
before the database is opened (System › Backups shows a restore that is waiting, and can call
it off). On PostgreSQL the restore first waits up to half a minute for tasks that are running, and
is refused, with nothing changed, when one takes longer. The update of the [local
copies](#local-copies) is stopped, and goes on after the restart.

A backup made in [safe mode](#safe-mode) of imported data holds the mark that keeps it there, so it
is only restored in safe mode: start Mediarr with safe mode on, restore it, and leave safe mode on
for the restart. Lift it only after that restart, when you want to leave it: before, on SQLite, the
mark is not yet in the database, so there is nothing to lift.

A backup is restored on the kind of database it was made on. An installation on the other kind
refuses it, already when it is uploaded.

When Mediarr does not start, or an older version is to take over again, `mediarr restore` does the
same [from the command line](install.md#going-back-to-an-older-version).

A backup does not hold your own indexer definitions: keep a copy of `Definitions/Custom/`, and
put it into the data directory when you move.

A backup does not hold `token.key`, so that it gives none of the tokens encrypted with it away.
To restore into a new data directory, such as on another machine, copy `token.key` from the old
data directory into the new one while Mediarr is stopped, and keep it readable only by the user
Mediarr runs as. Without it everything else is restored, but the stored tokens cannot be read:
enter the token of each media server again in Settings › Media servers, and people who sign in
with Plex sign in once more.

A backup does not hold the media, the log files, the artwork or the [local
copies](#local-copies) of metadata sources. It does hold everything in the database, and so also
the log that System › Logs shows and the answers of the metadata providers that Mediarr has
cached: up to 512 MB of them before compression, or the cache size set in Settings › Metadata,
which can make a backup large. Keep a backup private, and remember before you pass one on that
it holds your keys and that log. To keep a full copy of the data directory instead, stop
Mediarr and copy the directory. With PostgreSQL, the server's own
tools (`pg_dump`) work as well.
