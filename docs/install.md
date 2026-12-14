# Installing Mediarr

Mediarr is one program, `mediarr` (`mediarr.exe` on Windows), with its web interface built in.
It needs nothing else to run; a few external programs add features when they are present:

| Program | Used for | Without it |
|---|---|---|
| `ffprobe` (part of FFmpeg) | Reading codecs, resolution, audio and subtitle tracks of media files | Media information is missing; embedded subtitles are not seen |
| `ffmpeg` | Subtitle work on media files (extraction, synchronisation) | Those subtitle features are unavailable |
| `fpcalc` (Chromaprint) | Identifying music files by their audio fingerprint | Music is matched by tags and names only |

The container image includes all three. Elsewhere, install them from your system's packages;
Mediarr finds them on the `PATH`, or at the paths set in its settings (the `ffprobe` path in
the media management settings, the `fpcalc` path in the music settings, `ffmpeg` in the
subtitle settings).

After installing, open `http://<machine>:7979` (or `http://localhost:7979` on the same
machine). The first visit asks you to create the owner account. Then add root folders,
indexers and download clients under Settings, or import an existing setup
([migration.md](migration.md)).

- [Docker](#docker)
- [Docker Compose](#docker-compose)
- [Linux with systemd](#linux-with-systemd)
- [Windows](#windows)
- [macOS](#macos)
- [Building from source](#building-from-source)
- [Updating](#updating)

## Docker

Build the image from a checkout of the source (see [Building the image](#building-the-image)),
then run it:

```sh
docker run -d --name mediarr \
  -p 7979:7979 \
  -e PUID=1000 -e PGID=1000 -e UMASK=002 -e TZ=Europe/Berlin \
  -e MEDIARR_ALLOWED_HOSTS=mediarr.example.com \
  -v /srv/mediarr:/config \
  -v /srv/media:/media \
  -v /srv/downloads:/downloads \
  --restart unless-stopped \
  mediarr:latest
```

The image:

- keeps all data in **`/config`**, a volume. Mount a host folder there to keep the data
  outside the container;
- listens on **port 7979** on every address of the container (`MEDIARR_BIND=0.0.0.0` is set);
- has a **health check** that asks `/api/v1/ping` every 30 seconds, below `MEDIARR_URL_BASE`
  when that is set (set the URL base in the environment, not only in `config.toml`, for the
  health check to find it);
- stops cleanly on `docker stop`: running commands get time to end and the database is
  closed. Allow it up to 45 seconds (`--stop-timeout 45`) for large libraries.

### User, group and file mode

The container starts as root only long enough to prepare `/config`, then runs Mediarr as the
user and group you give:

| Variable | Default | Meaning |
|---|---|---|
| `PUID` | `1000` | User id Mediarr runs as. Use the owner of your media folders (`id -u` on the host). |
| `PGID` | `1000` | Group id Mediarr runs as (`id -g`). |
| `UMASK` | `002` | File mode mask: `002` makes new files and folders group-writable, `022` only owner-writable. |
| `EXTRA_GIDS` | none | More group ids, comma-separated, such as a group that owns the media but is not the main group. |
| `TZ` | `Etc/UTC` | Time zone for schedules and log times, such as `Europe/Berlin`. |

When `/config` does not belong to `PUID` yet (a new volume), it is given to `PUID:PGID`. Files
inside it are not touched: after changing `PUID`, change their owner on the host
(`chown -R 1001:1001 /srv/mediarr`). Starting the container with `--user 1001:1001` instead
also works; then `PUID` and `PGID` are not used and `/config` must already be writable by that
user.

### Paths

Mount media and downloads at the **same paths the download client sees**. If qBittorrent saves
to `/downloads` in its container, mount the same host folder at `/downloads` in Mediarr's; then
finished downloads are found without remote path mappings, and Mediarr can hard-link them into
the library when both lie on one host file system (mount their common parent, such as
`/srv/data:/data`, for hard links to work across them).

### Running commands in the container

Options and subcommands given after the image name go to Mediarr, run as `PUID`:

```sh
docker run --rm -v /srv/mediarr:/config mediarr:latest --help
docker run --rm -v /srv/mediarr:/config mediarr:latest migrate --dry-run --from radarr=http://192.168.1.10:7878,KEY
docker exec -it mediarr mediarr --version
```

### Building the image

The `Dockerfile` at the top of the source builds the web interface with bun, compiles Mediarr
with cargo, and puts it into a small Debian image with FFmpeg, Chromaprint's `fpcalc` and
tzdata.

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

## Docker Compose

`docker-compose.yml` at the top of the source runs Mediarr with SQLite:

```sh
docker compose up -d --build
```

Edit the volumes (data directory, media, downloads), `PUID`/`PGID` and
`MEDIARR_ALLOWED_HOSTS` first.

With **PostgreSQL**, add `packaging/docker/docker-compose.postgres.yml`, which starts a
PostgreSQL server for Mediarr alone and points Mediarr at it. Put the database password in
`.env` beside `docker-compose.yml`:

```sh
echo "MEDIARR_DB_PASSWORD=$(openssl rand -hex 24)" > .env
docker compose -f docker-compose.yml -f packaging/docker/docker-compose.postgres.yml up -d --build
```

Behind Traefik, add `packaging/reverse-proxy/traefik-labels.yml` the same way. Other reverse
proxies: [configuration.md](configuration.md#trusted-proxies) and `packaging/reverse-proxy/`.

## Linux with systemd

Release archives (`mediarr-<version>-x86_64-unknown-linux-gnu.tar.gz` and
`…-aarch64-unknown-linux-gnu.tar.gz`, from [Building from source](#building-from-source)) hold
the binary, this documentation and the files in `packaging/systemd/`. The binary needs glibc
2.28 or newer (any distribution from 2018 on); the `-musl` builds need nothing.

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
libchromaprint-tools`, `dnf install ffmpeg chromaprint-tools`, `pacman -S ffmpeg chromaprint`).

### Media folders

The unit runs Mediarr as the user `mediarr` with a read-only view of the system: it may write
only to its data directory, `/var/lib/mediarr`, and to the folders named in `ReadWritePaths`.
Name every root folder of the library and every download folder it imports from, in a drop-in
that survives upgrades of the unit file:

```sh
sudo systemctl edit mediarr
```

```ini
[Service]
ReadWritePaths=/srv/media /mnt/nas/movies /srv/downloads
```

The unit already names `/srv/media` and `/srv/downloads` (ignored when missing). Folders under
`/home` are read-only to the service unless named here too.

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

### Without systemd

Run the binary as any user; data goes to `./data` unless told otherwise:

```sh
mediarr --data-dir ~/.local/share/mediarr --bind 0.0.0.0
```

## Windows

Build `mediarr.exe` (see [Building from source](#building-from-source)), or unpack a release
zip, into `C:\Program Files\Mediarr`. Install [FFmpeg](https://ffmpeg.org/download.html) and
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
(in the release zip: `service\mediarr-service.xml`) is its configuration.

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
`<env name="…" value="…"/>` lines, or into `config.toml` in the data directory. Allow port
7979 through the firewall to reach Mediarr from other machines:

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

`packaging/macos/local.mediarr.plist` (in the release archive: `launchd/local.mediarr.plist`)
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
into `config.toml` in the data directory. External drives and network volumes need Full Disk
Access for `/usr/local/bin/mediarr` in System Settings › Privacy & Security when macOS asks.

## Building from source

### Requirements

- **Rust** 1.90 or newer, with cargo (from [rustup](https://rustup.rs)).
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

Such a build needs Rust 1.92 or newer. Windows and macOS need nothing more. Linux needs GTK 3
and an AppIndicator library, to build and to run, and a desktop whose tray shows
AppIndicator icons (GNOME needs the AppIndicator extension):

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
`target/dist/mediarr-<version>-<target>.tar.gz` with a `.sha256` file beside it. A target of
this machine's own architecture is built with cargo. Other targets, and the musl targets, are
cross-compiled with:

- **cargo-zigbuild** (preferred): `cargo install cargo-zigbuild`, and [zig](https://ziglang.org)
  on the `PATH`. The glibc builds then link against glibc 2.28, so they run on old
  distributions too. With rustup, the script adds the Rust target itself.
- **cross**: `cargo install cross`, which builds inside a container (Docker or Podman).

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
keep the old binary and the backup until the new version runs well: going back to the older
version means restoring the backup made before the upgrade.

```sh
# Docker Compose
git pull && docker compose up -d --build

# systemd
sudo systemctl stop mediarr
sudo install -m 0755 mediarr /usr/local/bin/mediarr
sudo systemctl start mediarr
```
