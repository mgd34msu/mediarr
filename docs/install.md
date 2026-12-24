# Installing Mediarr

Mediarr is one program, `mediarr` (`mediarr.exe` on Windows), with its web interface built in.
It needs nothing else to run; a few external programs add features when they are present:

| Program | Used for | Without it |
|---|---|---|
| `ffprobe` (part of FFmpeg) | Reading codecs, resolution, audio and subtitle tracks of media files | Media information is missing; embedded subtitles are not seen |
| `ffmpeg` | Subtitle work on media files (extraction, synchronisation) | Those subtitle features are unavailable |
| `fpcalc` (Chromaprint) | Identifying music files by their audio fingerprint | Music is matched by tags and names only |
| `gpg` with `gpg-agent` (GnuPG) | Encrypting request email to a user's PGP key, and signing it | No mail goes to a user who entered a PGP key, and none from a mail connection with a signing key |

The container image includes all of them. Elsewhere, install them from your system's packages;
Mediarr finds them on the `PATH`, and the first three also at the paths set in its settings:
`ffprobe` in Settings › Media management, `fpcalc` in Settings › General under Music, `ffmpeg` in
Settings › Subtitles.

Subtitles can be set up to use three more, which the image does not hold: `mediainfo` to read the
languages of subtitle tracks in place of `ffprobe`, and `ffsubsync` or `alass` to synchronise in
place of Mediarr's own way.

Mediarr sends nothing about you or your installation anywhere: no telemetry, no usage
statistics, no crash reports, no update checks, no announcements fetched from a server. It
talks only to the services you configure (indexers, download clients, media servers,
notification targets) and to the metadata sources and lists you use.

After installing, open `http://<machine>:7979` (or `http://localhost:7979` on the same
machine). The first visit asks you to create the owner account. Then add root folders,
indexers and download clients under Settings, or import an existing setup
([migration.md](migration.md)).

From the first start Mediarr also fetches [local copies](configuration.md#local-copies) of TVmaze,
TheXEM and Anime-Lists, and of TMDB once you have entered a key. They take about a day or more to
fill and grow to gigabytes: on a metered connection or a small disk, set them to Live in
Settings › Metadata.

- [Docker](#docker)
- [Docker Compose](#docker-compose)
- [Linux with systemd](#linux-with-systemd)
- [Windows](#windows)
- [macOS](#macos)
- [Building from source](#building-from-source)
- [Updating](#updating)
  - [Updating in place](#updating-in-place)
  - [Going back to an older version](#going-back-to-an-older-version)

## Docker

The image is published as `ghcr.io/mgd34msu/mediarr` for linux/amd64 and linux/arm64, tagged
with each version (`0.1.0`). `latest` names the newest published release, and `0.1` the newest
of the `0.1` releases. To build it yourself from a checkout of the source, see
[Building the image](#building-the-image).

```sh
docker run -d --name mediarr \
  -p 7979:7979 \
  -e PUID=1000 -e PGID=1000 -e UMASK=002 -e TZ=Europe/Berlin \
  -e MEDIARR_ALLOWED_HOSTS=mediarr.example.com \
  -v /srv/mediarr:/config \
  -v /srv/data:/data \
  --restart unless-stopped \
  --stop-timeout 45 \
  ghcr.io/mgd34msu/mediarr:latest
```

The image:

- holds the licence and the licence texts of the third-party code in `/usr/share/doc/mediarr`;
- keeps all data in **`/config`**, a volume. Mount a host folder there to keep the data
  outside the container;
- listens on **port 7979** on every address of the container (`MEDIARR_BIND=0.0.0.0` is set);
- has a **health check** that asks `/api/v1/ping` every 30 seconds, below `MEDIARR_URL_BASE`
  when that is set (set the URL base in the environment, not only in `config.toml`, for the
  health check to find it);
- stops cleanly on `docker stop`: running commands get time to end and the database is
  closed. Docker waits 10 seconds before it kills a container, which is too short: give it 45,
  with `--stop-timeout 45` as above or `stop_grace_period: 45s` in a compose file.

### User, group and file mode

The container starts as root only long enough to prepare `/config`, then runs Mediarr as the
user and group you give:

| Variable | Default | Meaning |
|---|---|---|
| `PUID` | `1000` | User id Mediarr runs as. Use the owner of your media folders (`id -u` on the host). |
| `PGID` | `1000` | Group id Mediarr runs as (`id -g`). |
| `UMASK` | `002` | File mode mask: `002` makes new files and folders group-writable, `022` only owner-writable. |
| `EXTRA_GIDS` | none | More group ids, comma-separated, such as a group that owns the media but is not the main group. |
| `TZ` | `Etc/UTC` | Time zone for schedules, such as `Europe/Berlin`. Log times stay in UTC. |

When `/config` does not belong to `PUID` yet (a new volume), it is given to `PUID:PGID`. Files
inside it are not touched: after changing `PUID`, change their owner on the host
(`chown -R 1001:1001 /srv/mediarr`). Starting the container with `--user 1001:1001` instead
also works; then `PUID` and `PGID` are not used and `/config` must already be writable by that
user.

### Paths

Mount **one folder that holds both the media and the downloads**, such as `/srv/data` with:

```
/srv/data/downloads
/srv/data/media/movies
/srv/data/media/tv
/srv/data/media/music
```

Mediarr then hard-links a finished torrent into the library: the download goes on seeding and
takes its space only once. No hard link can be made from one mount to another, even when both
are on one disk. With media and downloads mounted separately (`-v /srv/media:/media
-v /srv/downloads:/downloads`), every such download is copied, and every move is a copy too.

Mount it at the **same path in the download client**: with `/srv/data:/data` in qBittorrent's
container as well, and `/data/downloads` as its save path, finished downloads are found without
remote path mappings.

### Running commands in the container

Options and subcommands given after the image name go to Mediarr, run as `PUID`:

```sh
docker run --rm ghcr.io/mgd34msu/mediarr:latest --help
docker exec -it mediarr mediarr --version
```

A subcommand that works on your data, such as `migrate`, needs the data directory to itself:
stop the running container first. Give the one-off container the same volumes and variables
(`PUID`, `PGID`, a PostgreSQL URL) as the running one, so that it sees your media and what it
writes belongs to the right user:

```sh
docker stop mediarr
docker run --rm -e PUID=1000 -e PGID=1000 -v /srv/mediarr:/config -v /srv/data:/data \
  ghcr.io/mgd34msu/mediarr:latest migrate --dry-run --from radarr=http://192.168.1.10:7878,KEY
docker start mediarr
```

With Docker Compose, `docker compose run --rm mediarr migrate ...` does this with the volumes and
variables of the compose file, after `docker compose stop mediarr`.

### Building the image

The `Dockerfile` at the top of the source builds the web interface with bun, compiles Mediarr
with cargo, and puts it into a small Debian image with FFmpeg, Chromaprint's `fpcalc`, GnuPG
and tzdata.

```sh
docker build -t mediarr:latest .
```

For both **linux/amd64 and linux/arm64** at once, with `docker buildx` (Docker 23 or newer):

```sh
docker buildx create --name mediarr --driver docker-container
docker buildx build --builder mediarr --platform linux/amd64,linux/arm64 \
  -t registry.example.com/mediarr:0.1.0 --push .
```

`scripts/docker-build` does the same:

```sh
scripts/docker-build            # both platforms, written to target/docker/mediarr-oci.tar
scripts/docker-build --load     # this machine's platform, loaded into docker as mediarr:<version>
IMAGE=registry.example.com/mediarr:0.1.0 scripts/docker-build --push
```

Each platform's binary is cross-compiled on the build machine's own architecture, so an arm64
image builds at full speed on an amd64 machine (and the other way round) without emulation.
The build arguments `RUST_VERSION`, `BUN_VERSION`, `DEBIAN_RELEASE` and `CARGO_PROFILE`
(`dist` by default; `release` builds faster) can be changed with `--build-arg`.

The last step of a `dist` build optimises the whole program at once and needs about 8 GB of
memory for that, for each platform that is built at the same time.

## Docker Compose

`docker-compose.yml` at the top of the source runs Mediarr with SQLite:

```sh
docker compose up -d
```

Edit the volumes (data directory, and the one folder that holds [media and
downloads](#paths)), `PUID`/`PGID` and
`MEDIARR_ALLOWED_HOSTS` first. The published image is used, so the file is enough by itself. With
`--build`, or when the image cannot be fetched, it is [built](#building-the-image) from the
checkout of the source the file lies in.

With **PostgreSQL**, add `packaging/docker/docker-compose.postgres.yml`, which starts a
PostgreSQL server for Mediarr alone and points Mediarr at it. Put the database password in
`.env` beside `docker-compose.yml`:

```sh
echo "MEDIARR_DB_PASSWORD=$(openssl rand -hex 24)" > .env
docker compose -f docker-compose.yml -f packaging/docker/docker-compose.postgres.yml up -d
```

Behind Traefik, add `packaging/reverse-proxy/traefik-labels.yml` the same way. Other reverse
proxies: [configuration.md](configuration.md#trusted-proxies) and `packaging/reverse-proxy/`.
Behind any proxy, do not leave the port open to your whole network as the example does; see
[Trusted proxies in Docker](configuration.md#trusted-proxies-in-docker).

## Linux with systemd

Release archives (`mediarr-<version>-x86_64-unknown-linux-gnu.tar.gz` and
`…-aarch64-unknown-linux-gnu.tar.gz`) are attached to each
[release on GitHub](https://github.com/mgd34msu/mediarr/releases), each with a `.sha256` file;
[Building from source](#linux-release-archives) makes the same archives. They hold the binary,
this documentation, the service files in `systemd/`, the reverse-proxy examples in
`packaging/reverse-proxy/` and the licence texts of the third-party code
(`THIRD-PARTY-LICENSES.txt`). The released binaries need glibc
2.28 or newer (any distribution from 2018 on); a `-musl` archive you build yourself needs nothing.

```sh
tar -xzf mediarr-0.1.0-x86_64-unknown-linux-gnu.tar.gz
cd mediarr-0.1.0-x86_64-unknown-linux-gnu

sudo install -m 0755 mediarr /usr/local/bin/mediarr
sudo install -m 0644 systemd/mediarr.sysusers /usr/lib/sysusers.d/mediarr.conf
sudo install -m 0644 systemd/mediarr.tmpfiles /usr/lib/tmpfiles.d/mediarr.conf
sudo systemd-sysusers
sudo systemd-tmpfiles --create
sudo install -m 0640 -o root -g mediarr systemd/mediarr.env /etc/mediarr/mediarr.env
sudo install -m 0644 systemd/mediarr.service /etc/systemd/system/mediarr.service
```

Install FFmpeg and Chromaprint from your distribution (`apt install ffmpeg
libchromaprint-tools`, `dnf install ffmpeg-free chromaprint-tools`, `pacman -S ffmpeg
chromaprint`).
For PGP-protected request mail also GnuPG (`gnupg`, on Fedora `gnupg2`), which most systems have.

### Media folders

The unit runs Mediarr as the user `mediarr` with a read-only view of the system: it may write
only to its data directory, `/var/lib/mediarr`, and below the folders named in
`ReadWritePaths`. The unit names `/srv` (ignored when missing), which covers a library in
`/srv/media` and downloads in `/srv/downloads`. When yours are elsewhere, name the folder that
holds them in a drop-in that survives upgrades of the unit file:

```sh
sudo systemctl edit mediarr
```

```ini
[Service]
ReadWritePaths=/mnt/data
```

Every root folder of the library and every download folder must lie below a folder named there;
several are separated by spaces. Folders under `/home` are read-only to the service unless named
too.

Name the **one folder that holds both the library and the downloads**, not the two by
themselves. systemd mounts each folder it is given on its own, and Linux makes no hard link from
one mount to another, even on one disk. With `ReadWritePaths=/mnt/data/media
/mnt/data/downloads`, every torrent that goes on seeding is copied into the library and takes its
space twice, and every move is a copy too. A drop-in that names the two is repaired by adding the
folder above them. A library on another disk than the downloads is always copied to; name it
where it is.

The `mediarr` user also needs permission on those folders. The usual way is a shared group
with the download client:

```sh
sudo groupadd -f media
sudo usermod -aG media mediarr
sudo usermod -aG media qbittorrent
sudo chgrp -R media /srv/media /srv/downloads
sudo chmod -R g+rwX /srv/media /srv/downloads
```

The unit's `UMask=0002` keeps new files group-writable.

### Starting

Settings for the service go into `/etc/mediarr/mediarr.env` (described in
[configuration.md](configuration.md)). Mediarr listens on `127.0.0.1` unless
`MEDIARR_BIND=0.0.0.0` is set there.

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now mediarr
systemctl status mediarr
journalctl -u mediarr -f
```

Subcommands such as `migrate` have to run as the service's user with its settings; see
[With the systemd service](configuration.md#with-the-systemd-service).

### Without systemd

Run the binary as any user; data goes to `./data` unless told otherwise:

```sh
mediarr --data-dir ~/.local/share/mediarr --bind 0.0.0.0
```

## Windows

Releases carry Linux archives and the container image only, so on Windows
[build from source](#windows-1): `scripts\build-windows.ps1` writes a zip with `mediarr.exe`,
the documentation and the service configuration. Unpack it (or copy `mediarr.exe`) into
`C:\Program Files\Mediarr`. Install [FFmpeg](https://ffmpeg.org/download.html) and
[Chromaprint](https://acoustid.org/chromaprint) and add their folders to the system `PATH`, or
set their paths in Mediarr's settings.

Run it once from a terminal to try it:

```powershell
& "C:\Program Files\Mediarr\mediarr.exe" --data-dir "$env:ProgramData\Mediarr"
```

Stop it with Ctrl+C.

### As a Windows service

A Windows service has to answer the Service Control Manager, which a console program does not.
Mediarr is registered through [WinSW](https://github.com/winsw/winsw) (version 2), a small
service wrapper that starts Mediarr, answers the Service Control Manager, and stops Mediarr
with Ctrl+C so that it closes its database cleanly. `packaging\windows\mediarr-service.xml`
(in the zip the build script writes: `service\mediarr-service.xml`) is its configuration.

In an administrator PowerShell:

```powershell
cd "C:\Program Files\Mediarr"
# WinSW-x64.exe from the WinSW releases page, renamed to match the XML file:
Copy-Item "$env:USERPROFILE\Downloads\WinSW-x64.exe" .\mediarr-service.exe
Copy-Item .\service\mediarr-service.xml .\mediarr-service.xml
.\mediarr-service.exe install
sc.exe start mediarr
```

Manage it with `sc.exe` or the Services console:

```powershell
sc.exe query mediarr          # state
sc.exe stop mediarr
sc.exe start mediarr
sc.exe config mediarr start= delayed-auto
sc.exe failure mediarr reset= 3600 actions= restart/10000/restart/60000
.\mediarr-service.exe uninstall
```

The service keeps its data in `C:\ProgramData\Mediarr` and runs as LocalSystem. To run it as
another account (to reach network shares, for example), add to the XML before installing:

```xml
<serviceaccount>
  <username>.\mediarr</username>
  <password>the account's password</password>
  <allowservicelogon>true</allowservicelogon>
</serviceaccount>
```

Environment variables (`MEDIARR_BIND`, `MEDIARR_URL_BASE` and the rest) go into the XML as
`<env name="…" value="…"/>` lines, or into `config.toml` in the data directory.

**Restart** in Mediarr, also after a restore or an update in place, goes through WinSW: Mediarr
ends with the exit code 75, which WinSW writes to its log as a failure, and WinSW starts it again
after 10 seconds, or after 60 when it is the second time within an hour (`onfailure` in the XML).

Mediarr listens on `127.0.0.1`, so only this computer reaches it. To reach it from other
machines, create the owner account first, then set `MEDIARR_BIND` to `0.0.0.0` (in the XML,
take the line that is there out of its comment), restart the service and allow port 7979
through the firewall:

```powershell
New-NetFirewallRule -DisplayName "Mediarr" -Direction Inbound -Protocol TCP -LocalPort 7979 -Action Allow
```

Library paths can be drive letters (`D:\Media`) or UNC paths (`\\nas\media`); mapped drive
letters do not exist for services.

## macOS

Build the binary on a Mac (see [Building from source](#building-from-source)): one universal
binary runs on Apple silicon and Intel Macs. Install FFmpeg and Chromaprint with Homebrew:

```sh
brew install ffmpeg chromaprint
sudo install -m 0755 mediarr /usr/local/bin/mediarr
```

A binary that was downloaded rather than built on this Mac is quarantined by Gatekeeper;
clear that once with `xattr -d com.apple.quarantine /usr/local/bin/mediarr`.

### As a launchd agent

`packaging/macos/local.mediarr.plist` (in the archive `scripts/build-macos` writes:
`launchd/local.mediarr.plist`)
starts Mediarr when you log in, keeps it running, and keeps its data in
`~/Library/Application Support/Mediarr`:

```sh
install -m 0644 local.mediarr.plist ~/Library/LaunchAgents/local.mediarr.plist
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/local.mediarr.plist
launchctl print gui/$(id -u)/local.mediarr | head -20
```

Stop and remove it:

```sh
launchctl bootout gui/$(id -u)/local.mediarr
```

Settings go into the plist's `EnvironmentVariables` (then `bootout` and `bootstrap` again) or
into `config.toml` in the data directory. Mediarr listens on `127.0.0.1`, so only this Mac
reaches it; to reach it from other machines, create the owner account first, then set
`MEDIARR_BIND` to `0.0.0.0` there. External drives and network volumes need Full Disk
Access for `/usr/local/bin/mediarr` in System Settings › Privacy & Security when macOS asks.

## Building from source

### Requirements

- **Rust** 1.94 or newer, with cargo (from [rustup](https://rustup.rs)).
- **bun** 1.3 or newer, for the web interface.
- A **C compiler** for the bundled SQLite and the TLS library (aws-lc): gcc or clang on Linux,
  the Xcode command line tools on macOS, Visual Studio Build Tools ("Desktop development with
  C++") on Windows. **CMake** on macOS and Windows, and **NASM** on Windows.

### Build

```sh
cd web
bun install --frozen-lockfile
bun run build
cd ..
cargo build --release -p mediarr-server --bin mediarr
./target/release/mediarr --version
```

The web interface is built into the binary, so `web/dist` must exist before cargo runs; the
build stops with a message saying so otherwise.

### The tray icon

On a desktop, Mediarr can show an icon in the system tray (the notification area on Windows,
the menu bar on macOS) with **Open** (the interface in the browser), the status, and **Quit**.
It is a cargo feature, `tray`, off by default so that server and container builds carry no GUI
libraries:

```sh
cargo build --release -p mediarr-server --bin mediarr --features tray
./target/release/mediarr --tray          # or MEDIARR_TRAY=true
```

On Windows and macOS such a build needs nothing more. Linux needs GTK 3 and an AppIndicator
library, to build and to run, and a desktop whose tray shows AppIndicator icons (GNOME needs the
AppIndicator extension):

| Distribution | Packages |
|---|---|
| Debian, Ubuntu | `libgtk-3-dev libayatana-appindicator3-dev` (to run: `libgtk-3-0 libayatana-appindicator3-1`) |
| Fedora | `gtk3-devel libayatana-appindicator-gtk3-devel` |
| Arch | `gtk3 libayatana-appindicator` (or `libappindicator-gtk3`) |

While the icon is shown, the status API (`/api/v1/system/status`) reports the runtime mode
`tray`; otherwise `service`, `docker` or `console`. Quit stops Mediarr as a shutdown from
System does. `--tray` on a build without the feature stops at once with a message saying so.

Two cargo profiles make optimised builds:

| Profile | Use |
|---|---|
| `release` | Fast enough to build often: thin LTO, 4 codegen units, debug information stripped. |
| `dist` | What release archives and the image use: full LTO, 1 codegen unit, all symbols stripped. Slower to build, smaller and somewhat faster. `cargo build --profile dist` writes to `target/dist/`. |

### Linux release archives

```sh
scripts/build-release                              # x86_64 and aarch64, glibc
scripts/build-release x86_64-unknown-linux-musl    # one target, fully static
PROFILE=release scripts/build-release              # quicker build
```

It builds the web interface, then each target, and writes
`target/dist/mediarr-<version>-<target>.tar.gz` with a `.sha256` file beside it. With rustup,
the script adds the Rust target itself. It builds with:

- **cargo-zigbuild** (preferred): `cargo install cargo-zigbuild`, and [zig](https://ziglang.org)
  on the `PATH`. The glibc builds then link against glibc 2.28, so they run on old
  distributions too.
- Without it, **cargo** for the glibc target of this machine's own architecture. That binary
  needs this machine's glibc or a newer one, so it may not start on another distribution; the
  script warns about it.
- Without it, **cross** (`cargo install cross`, which builds inside a container with Docker or
  Podman) for every other target.

`CROSS=zigbuild`, `CROSS=cross` or `CROSS=cargo` chooses one instead of letting the script
pick. Without rustup, install the Rust standard library for each target from your
distribution.

### Windows

On Windows, with the requirements above:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
# or by hand:
cd web; bun install --frozen-lockfile; bun run build; cd ..
rustup target add x86_64-pc-windows-msvc
cargo build --release --target x86_64-pc-windows-msvc -p mediarr-server --bin mediarr
```

The script writes `target\dist\mediarr-<version>-x86_64-pc-windows-msvc.zip` with the
executable, the documentation and the service configuration. `-Target
aarch64-pc-windows-msvc` builds for Windows on Arm.

### macOS

On a Mac, with the requirements above:

```sh
scripts/build-macos                          # universal binary (Apple silicon and Intel)
scripts/build-macos aarch64-apple-darwin     # one architecture
# or by hand:
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release --target aarch64-apple-darwin -p mediarr-server --bin mediarr
cargo build --release --target x86_64-apple-darwin -p mediarr-server --bin mediarr
lipo -create -output mediarr \
  target/aarch64-apple-darwin/release/mediarr target/x86_64-apple-darwin/release/mediarr
```

The script writes `target/dist/mediarr-<version>-macos-universal.tar.gz`. Binaries target
macOS 11 or newer (`MACOSX_DEPLOYMENT_TARGET`).

## Updating

Stop Mediarr, replace the binary (or the image), start it again. The database is upgraded on
the first start of the new version. Make a backup first (System › Backups › Back up now), and
keep the old binary and the backup until the new version runs well: [going back to the older
version](#going-back-to-an-older-version) needs both.

```sh
# Docker: then the same docker run command as before
docker pull ghcr.io/mgd34msu/mediarr:latest && docker stop mediarr && docker rm mediarr

# Docker Compose
docker compose pull && docker compose up -d
# Docker Compose, with an image you build yourself
git pull && docker compose up -d --build

# systemd
sudo systemctl stop mediarr
sudo install -m 0755 mediarr /usr/local/bin/mediarr
sudo systemctl start mediarr
```

### Updating in place

System › Updates can update Mediarr by itself, from one of three sources:

- **A git repository** (Updates › Source): Mediarr clones it into `updates/source` in its data
  directory the first time, and fetches the branch you set (or the default branch) each time
  after.
- **A source folder** on the machine: when it is a git checkout whose branch has an upstream,
  it is pulled first (`git pull --ff-only`); otherwise it is built as it is.
- **An archive**, uploaded in the browser or given by its path on the machine: zip, tar,
  tar.gz, tar.xz or tar.zst. If it holds a built `mediarr` program, that program is used. If
  it holds the source, the source is built. You can give the SHA-256 the archive must have.

Building needs `git` (for a repository), [Bun](https://bun.sh), a Rust toolchain (`cargo`) and a C
compiler on the machine ([Requirements](#requirements)). Mediarr finds the first three on its
`PATH`, in `~/.cargo/bin` and `~/.bun/bin`, or at the paths set under Updates › Source. The build
runs at a low priority with half of the processors, so the server stays usable; its output shows
live on the page. The build output is kept in `updates/target` in the data directory, so later
builds are faster.

When the new program is built, Mediarr starts it once to read its version and shows the
version, its SHA-256 and where it came from. An older version than the one that runs is only
installed when you confirm it.

**Install** makes a backup (kind *update*) and restarts. While the database is closed, the
program is replaced: the old one stays beside it with `.previous` added to its name, and with
SQLite the database file is copied. The new program then opens the data directory and the
database once (`mediarr --check-start`, which upgrades the database) before it takes over. If
that check fails, or the new version later fails to start or exits three times before it is
serving, Mediarr puts the old program back, along with the database copy, and starts it
again. With PostgreSQL the database is not copied: if the old version then refuses the
newer database, and so does not start, [restore the update
backup](#going-back-to-an-older-version) with `mediarr restore`. System › Updates shows how the
last update ended.

The updater is off in three cases:

- **Docker and other containers:** a program replaced inside a container would be undone by the
  next image. Update the image instead.
- **Package managers:** a Mediarr installed by a package manager is updated with that package
  manager.
- **Safe mode:** safe mode does not allow running programs or replacing files outside the data
  directory.

Only administrators can install updates or change where they come from.

**With systemd**, the shipped unit makes `/usr/local/bin` read-only to Mediarr. It also forbids
writable executable memory, which Bun needs to run. To let Mediarr update itself:

1. Put the program in a folder the `mediarr` user owns.
2. Add the drop-in `self-update.conf`.

In the folder of an unpacked release archive (from a source checkout the drop-in is
`packaging/systemd/self-update.conf`, and the program is where cargo built it):

```sh
sudo install -d -o mediarr -g mediarr /opt/mediarr
sudo install -m 0755 -o mediarr -g mediarr mediarr /opt/mediarr/mediarr
sudo install -D -m 0644 systemd/self-update.conf /etc/systemd/system/mediarr.service.d/self-update.conf
sudo systemctl daemon-reload && sudo systemctl restart mediarr
```

The Rust toolchain and Bun must then be installed for the `mediarr` user (its home is its data
directory, `/var/lib/mediarr`), or anywhere on the machine, with their paths set under
Updates › Source.

A **source folder** is built where it is (`git pull` writes into it, and so does the build of the
web interface), so the service has to be able to write it: give it to the user `mediarr` and,
unless it lies below `/var/lib/mediarr` or `/srv`, name it in `ReadWritePaths` of a drop-in. A
repository address needs neither: Mediarr clones it into its data directory.

### Going back to an older version

Once a newer version has upgraded the database, an older one does not start on it: it stops with
"the database was last used by a newer version of Mediarr" (and systemd or Docker start it over
and over). `mediarr restore` puts the backup made before the upgrade back while Mediarr is
stopped. Run it with the newer version, which knows the upgraded database, and put the older one in
place after that:

1. Stop Mediarr (`sudo systemctl stop mediarr`, `docker compose stop mediarr`).
2. List the backups, and restore one by its name:

   ```sh
   mediarr --data-dir DIR restore
   mediarr --data-dir DIR restore mediarr_backup_v0.1.0_2026.12.24_17.37.19.zip
   ```

   The backup an in-place update made has the kind *update*. Give the command the options or
   variables that say where the data is, as the application has them, and run it as the same
   user: `mediarr_cli restore` [with the systemd service](configuration.md#with-the-systemd-service),
   `docker compose run --rm mediarr restore` with Docker Compose.
3. Put the older version in place; with Docker, set its tag in the compose file now, not before the
   restore.
4. Start Mediarr, and sign in as before.

After a failed in-place update the older version is back in its place already. Its own `restore`
works too; when it says that it has no such command, use the newer version, which lies beside it with
`.failed` added to its name.

With SQLite, the start replaces the database, and the one it replaces stays beside it as
`mediarr.db.before-restore`. With PostgreSQL, the data is in the database as soon as the command
has ended. What changed after the backup was made is not in it.

In place of a name, the command takes the path of a backup file.

A backup of imported data made before you lifted [safe mode](configuration.md#safe-mode) still holds
the mark of safe mode. When safe mode is no longer on, turn it on for the command and for the start
after it: set `MEDIARR_SAFE_MODE=true` where the application has its other settings, or give
`--safe-mode=true` both times (before `restore`). Without it the command refuses such a backup, and
once one is restored, Mediarr exits at every start. To leave safe mode again, start Mediarr this
once, stop it, run `lift-safe-mode`, and take the setting out
([Backups](configuration.md#backups)).

**When the database is lost or damaged,** the backups cannot be listed: give the name or the path
of one. The files are in the folders `manual`, `scheduled` and `update` of `backups/` in the
[data directory](configuration.md#the-data-directory), unless you had set another folder.

- **SQLite:** move `mediarr.db` into another folder first, with `mediarr.db-wal` and
  `mediarr.db-shm` if they are there. Leave everything else where it is, `token.key` above all.
- **PostgreSQL:** the command needs an empty database, or an empty schema when you use
  `MEDIARR_POSTGRES_SCHEMA`. Rename the damaged one and create it again, as an administrator of the
  database server: `ALTER DATABASE mediarr RENAME TO mediarr_damaged;` and
  `CREATE DATABASE mediarr OWNER mediarr;`.
