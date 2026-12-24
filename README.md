# Mediarr

> [!WARNING]
> **Mediarr is a work in progress.** It runs, and most of what is listed below works, but it has
> not been used for long on real libraries, and things will change and break between versions. Keep
> your existing setup running alongside it, and use safe mode (which an import from your existing
> apps turns on) until you trust it.

Mediarr is one self-hosted application for a library of movies, series and music. It finds
releases through your indexers and sends them to your download clients. It then imports and
renames what finishes, and fetches subtitles. The people you share the library with can request
what they want to watch or listen to.

It covers what **Sonarr, Radarr, Lidarr, Prowlarr and Bazarr** do, plus a request platform like
**Overseerr and Jellyseerr**. It runs as a single process, with one database and one web
interface. It is a new program written in Rust and React, using those projects as its reference
for behaviour, and it can import your existing installs of all of them.

Mediarr runs on your network and works for you only:

- **No telemetry.** It sends nothing about you or your installation anywhere: no usage
  statistics, no crash reports, no update checks, no announcements from a server.
- **No Servarr servers.** It never contacts any server run by the Servarr projects. Metadata
  comes from the sources themselves, using your own keys, and can be kept in a local copy on
  your machine.
- **It talks only to what you set up:** your indexers, download clients, media servers,
  notification targets, and the metadata sources and lists you use.

## Why

I made Mediarr mainly because I was tired of having multiple apps to maintain.
I also wanted to host as much as possible locally, which is why it can keep its own copies of
TMDB and TVmaze.

## What it does

### Library

- **Movies, series and music** share one core. Each has its own pages, search, calendar and
  wanted lists. Release parsing, quality, custom formats, decisions, search, grabbing, the queue,
  import, naming and upgrades work the same way for all three.
- **Versions:** one title can hold several tracked versions, such as 1080p and 4K. Each version
  has its own quality profile, root folder and monitored state. A Radarr and a 4K Radarr become
  one library with two versions.
- **Import lists, metadata files** for media centres, **custom scripts**, auto tagging, and
  **recycle bin** handling.
- **Maintenance rules** deal with downloads that get nowhere, and clean up the library by age,
  watching, size, quality, rating, requests and tags. A new rule starts as a dry run.

### Finding and downloading

- **Indexers are built in.** This includes:
  - the Cardigann engine with the indexer definitions of Jackett, 577 of them;
  - the native indexers;
  - generic Newznab and Torznab;
  - indexer proxies and FlareSolverr.

  Each indexer is also served as a Newznab or Torznab feed, for other programs to use.
- **Search** across indexers or for one title, limited to Usenet, torrents or both.
- **Download clients:**
  - torrent and Usenet clients;
  - queue tracking;
  - completed and failed download handling;
  - remote path mappings.
- **Quality profiles, custom formats and release profiles** decide what is taken, with preferred
  terms that rank releases and can go into file names.
- **TRaSH Guides sync**, with a preview of the changes before they are applied.

### Subtitles

- Bazarr's providers, language profiles, scoring and upgrades.
- Embedded subtitles, synchronisation and translation.

### Requests and users

- **Requests:**
  - roles and permissions;
  - automatic or manual approval;
  - quotas and per-user defaults;
  - requests for a 4K version, once you turn them on for films or series;
  - rules that send requests, for example of anime or of one user, to a folder or profile of their
    own;
  - issue reports and notifications.
- **Discovery:** trending titles, recommendations, collections and people.
- **Sign-in** with local accounts, with Plex, Jellyfin or Emby accounts, with an OpenID Connect
  provider, or through a reverse proxy (Authelia, Authentik).
- **Media servers:** Plex, Jellyfin and Emby. Mediarr syncs their libraries, shows what is
  available, starts a scan after each import, and reads watch status.

### Metadata, kept local

- **Sources:** TMDB, TheTVDB, TVmaze, MusicBrainz, Cover Art Archive, fanart.tv, TheXEM and
  Anime-Lists, read with your own keys where they need one. AcoustID identifies music by its sound,
  and OMDb adds the ratings of IMDb, Rotten Tomatoes and Metacritic.
- **Provider order:** each media type has its own order of providers, with fallback from one to
  the next.
- **Cache:** answers are kept in a persistent cache, and served from it when a provider can't be
  reached.
- **Local copies:**
  - Mediarr can keep a whole copy of TMDB, TVmaze, TheXEM and Anime-Lists in indexed SQLite files
    on your machine, adult titles included. An option hides adult titles; it is off by default.
  - The copies are on from the first start: TVmaze, TheXEM and Anime-Lists are fetched at once,
    TMDB once your key is entered. A full TMDB copy takes a day or more and several gigabytes.
  - They fill and update themselves daily, within each source's rate limits. In Settings › Metadata
    you choose how each source is read: *local first*, *local only*, or *live*, without a copy.
  - For MusicBrainz, point Mediarr at your own MusicBrainz server.

### Running it

- **Updates in place** from System › Updates. Three sources:
  - a git repository, which Mediarr clones and builds;
  - a source folder on the machine;
  - an archive (zip or tar), holding either a built program or the source.

  An update makes a backup first, checks that the new version starts before handing over to it,
  and puts the old version back by itself if it doesn't come up.
- **Safe mode** for imported data: nothing outside the data directory is changed, and real
  services are only read, until you lift it.
- **Migration** from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and Overseerr. It only
  reads from them, with a dry run and a report. The installs can be on other machines: folder
  mappings say where their folders are here, and titles in folders this machine does not have
  come over anyway and are attached when a root folder that holds them is added.
- **Running and data:**
  - SQLite or PostgreSQL;
  - backups, restored from the web interface, or from the command line when Mediarr does not start;
  - health checks, including a clock check against an NTP server you choose;
  - one proxy setting for the web requests to indexers, download clients, metadata and other
    services (mail and the clock check connect directly);
  - logs and notifications.
- **Web interface:** works on phones, tablets and desktops, and updates live. It is offered in 49
  languages, taken from the programs Mediarr replaces. Most of its texts are not translated yet and
  show in English; the language menu says how much of each language is there.
- **Packaging:**
  - one program with the web interface built in;
  - a container image and a systemd unit;
  - reverse-proxy support: URL base, trusted proxy headers and forward authentication. Mediarr can
    also serve HTTPS itself.

## Quick start

**Container image**, for linux/amd64 and linux/arm64:

```sh
docker run -d --name mediarr -p 7979:7979 --stop-timeout 45 \
  -e PUID=1000 -e PGID=1000 \
  -v /srv/mediarr:/config -v /srv/data:/data \
  ghcr.io/mgd34msu/mediarr:latest
```

`/srv/data` stands for the folder that holds both your media and your downloads. Mount that one
folder rather than the two: hard links from the downloads into the library work only within one
mount.

**Linux archives** for x86_64 and aarch64 are attached to each
[release](https://github.com/mgd34msu/mediarr/releases). For the systemd setup, see
[docs/install.md](docs/install.md#linux-with-systemd).

**From source** (Rust 1.94 or newer, Bun 1.3 or newer, a C compiler):

```sh
git clone https://github.com/mgd34msu/mediarr.git && cd mediarr
(cd web && bun install --frozen-lockfile && bun run build)
cargo build --release -p mediarr-server --bin mediarr
./target/release/mediarr --data-dir ./data
```

**Docker Compose**, with [`docker-compose.yml`](https://github.com/mgd34msu/mediarr/blob/main/docker-compose.yml):

```sh
# First edit the volumes, PUID/PGID and MEDIARR_ALLOWED_HOSTS in it.
docker compose up -d
```

Open <http://localhost:7979> and create the owner account. Then either add root folders,
indexers and download clients under Settings, or import your existing setup from
Settings › Migrate from arr apps (the Home page links to it until something has been
migrated).

## Documentation

- [Installation](docs/install.md):
  - Docker and Docker Compose;
  - Linux with systemd, Windows and macOS;
  - building from source;
  - updating, including in-place updates and the systemd drop-in that allows them.
- [Configuration](docs/configuration.md):
  - every option, environment variable and configuration-file key;
  - the data directory, databases, URL base and allowed hosts;
  - sign-in, trusted proxies, HTTPS, safe mode, metadata keys, local metadata copies, the proxy and
    clock check, and backups.
- [Migration](docs/migration.md): moving from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr,
  Jellyseerr and Overseerr, from this machine or another, with folder mappings.
- [Changelog](CHANGELOG.md), and [security reports](SECURITY.md).
- Bugs and requests go to [GitHub issues](https://github.com/mgd34msu/mediarr/issues); pull
  requests are welcome.
- [`packaging/`](packaging/): example files:
  - the systemd unit and its self-update drop-in;
  - the launchd agent and the Windows service configuration;
  - reverse-proxy configurations for nginx, Caddy and Traefik, with Authelia and Authentik.

## Licence

Mediarr is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version (GPL-3.0-or-later). It is distributed in the hope
that it will be useful, but without any warranty; see [LICENSE](LICENSE) for the full text.
Release archives and the container image carry the licence texts of the third-party code and
data in them, in `THIRD-PARTY-LICENSES.txt`.

The indexer definitions in `crates/mediarr-indexers/definitions` come from Jackett, under the GNU
General Public License. The `NOTICE` file in that folder says which of them were changed for Mediarr,
and which eight of Prowlarr are left out because no licence is stated for them.

Some material comes from projects that state GPL version 3 without "or later", and stays under
version 3: the translations in `web/src/i18n` that are taken from Radarr, Lidarr or Prowlarr and
not from Sonarr too, and the OCR correction lists in `crates/mediarr-subtitles/data/ocr.json`,
which come from Bazarr.

## Credits

Mediarr exists because of the projects it learns from. Their source, documentation and data were
the reference for how it behaves. None of them is affiliated with Mediarr, and their support
channels can't help with it.

- **The Servarr applications:** [Sonarr](https://github.com/Sonarr/Sonarr),
  [Radarr](https://github.com/Radarr/Radarr), [Lidarr](https://github.com/Lidarr/Lidarr) and
  [Prowlarr](https://github.com/Prowlarr/Prowlarr), for series, movies, music and indexers.
- **Indexer definitions:** [Jackett](https://github.com/Jackett/Jackett), whose definitions Mediarr's
  Cardigann engine loads. Mediarr follows how [Prowlarr](https://github.com/Prowlarr/Prowlarr) reads
  them.
- **Subtitles:** [Bazarr](https://github.com/morpheus65535/bazarr), and the work of the subtitle
  providers themselves.
- **Requests:** [Overseerr](https://github.com/sct/overseerr) and Jellyseerr, now
  [Seerr](https://github.com/seerr-team/seerr).
- **Guides:** [TRaSH Guides](https://github.com/TRaSH-Guides/Guides), whose custom formats,
  profiles and naming Mediarr syncs.
- **Metadata services:** [TMDB](https://www.themoviedb.org), [TheTVDB](https://thetvdb.com),
  [TVmaze](https://www.tvmaze.com), [MusicBrainz](https://musicbrainz.org),
  [Cover Art Archive](https://coverartarchive.org), [fanart.tv](https://fanart.tv),
  [AcoustID](https://acoustid.org), [OMDb](https://www.omdbapi.com), [TheXEM](https://thexem.info),
  [Anime-Lists](https://github.com/Anime-Lists/anime-lists) and
  [Fribb/anime-lists](https://github.com/Fribb/anime-lists) (ODbL 1.0), whose mapping gives the anime
  of AniList and MyAnimeList their ids at TheTVDB, TMDB and IMDb. This product uses the TMDB API but
  is not endorsed or certified by TMDB.
- **Tools:** [FFmpeg](https://ffmpeg.org) and [Chromaprint](https://acoustid.org/chromaprint),
  which Mediarr runs to read media files and fingerprint music.
