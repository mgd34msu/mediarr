# Mediarr

Mediarr manages a media library of movies, series and music in one application: it finds
releases through indexers, sends them to download clients, imports and renames what finishes,
fetches subtitles, and lets the people you share the library with request what they want to
watch or hear.

It does the work of **Sonarr, Radarr, Lidarr, Prowlarr and Bazarr**, with a request platform in
the style of **Overseerr and Jellyseerr**, in one process with one database and one web
interface. It is a clean rewrite in Rust and React, with the upstream projects as its
behavioural reference, and it imports existing installs of all of them.

## Features

- **Movies, series and music** on one shared core: each has its own area, search, calendar and
  wanted lists; release parsing, quality, custom formats, decisions, search, grabbing, queue,
  import, naming and upgrades work the same for all of them.
- **Versions**: a title can hold several tracked versions, such as 1080p and 4K, each with its
  own quality profile, root folder and monitored state. Two installs of one application (a
  Radarr and a 4K Radarr) become one library with two versions.
- **Indexers** built in: the Cardigann engine with the Prowlarr indexer definitions, the native
  indexers, generic Newznab and Torznab, indexer proxies and FlareSolverr. Every indexer is
  also served as a Newznab or Torznab feed for other programs.
- **Download clients**: torrent and Usenet clients, queue tracking, completed and failed
  download handling, remote path mappings.
- **Subtitles**: Bazarr's providers, language profiles, scoring, upgrades, embedded subtitles,
  synchronisation and translation.
- **Requests**: roles and permissions, automatic or manual approval, quotas, per-user defaults,
  issue reports, notifications, and discovery (trending, recommendations, collections,
  people).
- **Sign-in** with local accounts, Plex, Jellyfin or Emby accounts, or a reverse proxy
  (Authelia, Authentik).
- **Media servers**: Plex, Jellyfin and Emby library sync, availability, scans after import and
  watch status.
- **Metadata gateway**: TMDB, TheTVDB, TVmaze, MusicBrainz, Cover Art Archive, fanart.tv,
  TheXEM and anime-lists with your own keys, a persistent cache, per-media-type provider order
  and fallback, and answers from the cache when a provider is unreachable.
- **TRaSH guides** sync with a preview of the changes, and **maintenance rules** (stalled
  downloads, age- and watch-based clean-up) with dry runs and exclusions.
- **Migration** from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and Overseerr: read
  only, with a dry run and a report, into a safe mode that changes nothing until you lift it.
- **SQLite or PostgreSQL**, notifications, import lists, metadata files for media centres,
  custom scripts, backups, health checks and logs.
- A web interface for phones, tablets and desktops, updated live.
- **One binary** for Linux, Windows and macOS, a multi-arch container image, a systemd unit, and
  reverse-proxy support (URL base, trusted proxy headers, forward authentication).

## Quick start

With Docker Compose, from a checkout of the source:

```sh
# Edit the volumes, PUID/PGID and MEDIARR_ALLOWED_HOSTS in docker-compose.yml first.
docker compose up -d --build
```

From source on Linux or macOS (Rust 1.90+, bun 1.3+, a C compiler):

```sh
(cd web && bun install --frozen-lockfile && bun run build)
cargo build --release -p mediarr-server --bin mediarr
./target/release/mediarr --data-dir ./data
```

Open <http://localhost:7979> and create the owner account. Then add root folders, indexers and
download clients under Settings, or import your existing setup from Settings › Migration.

## Documentation

- [Installation](docs/install.md): Docker, Compose, Linux with systemd, Windows, macOS, and
  building from source.
- [Configuration](docs/configuration.md): every option, environment variable and
  configuration-file key; data directory, databases, URL base, sign-in, trusted proxies, safe
  mode, metadata keys and backups.
- [Migration](docs/migration.md): moving from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr,
  Jellyseerr and Overseerr.
- Example files: [`packaging/`](packaging/) holds the systemd unit, the launchd agent, the
  Windows service configuration and reverse-proxy configurations for nginx, Caddy and Traefik,
  with Authelia and Authentik.

## Licence

Mediarr is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License as published by the Free Software Foundation, either version 3 of the
License, or (at your option) any later version (GPL-3.0-or-later). It is distributed in the hope
that it will be useful, but without any warranty; see [LICENSE](LICENSE) for the full text.

## Credits

Mediarr exists because of the projects it learns from. Their source, documentation and data
were the reference for its behaviour; none of them is affiliated with Mediarr, and their
support channels cannot help with it.

- [Sonarr](https://github.com/Sonarr/Sonarr), [Radarr](https://github.com/Radarr/Radarr),
  [Lidarr](https://github.com/Lidarr/Lidarr) and [Prowlarr](https://github.com/Prowlarr/Prowlarr),
  the Servarr applications, for series, movies, music and indexers.
- The [Prowlarr indexer definitions](https://github.com/Prowlarr/Indexers), which Mediarr's
  Cardigann engine loads, and [Jackett](https://github.com/Jackett/Jackett), where the Cardigann
  format began.
- [Bazarr](https://github.com/morpheus65535/bazarr), for subtitles, and the subtitle providers'
  own work.
- [Overseerr](https://github.com/sct/overseerr) and Jellyseerr, now
  [Seerr](https://github.com/seerr-team/seerr), for the request platform.
- [TRaSH Guides](https://github.com/TRaSH-Guides/Guides), whose custom formats, profiles and
  naming Mediarr syncs.
- The metadata services: [TMDB](https://www.themoviedb.org), [TheTVDB](https://thetvdb.com),
  [TVmaze](https://www.tvmaze.com), [MusicBrainz](https://musicbrainz.org),
  [Cover Art Archive](https://coverartarchive.org), [fanart.tv](https://fanart.tv),
  [AcoustID](https://acoustid.org), [TheXEM](https://thexem.info) and
  [anime-lists](https://github.com/Anime-Lists/anime-lists). This product uses the TMDB API but
  is not endorsed or certified by TMDB.
- [FFmpeg](https://ffmpeg.org) and [Chromaprint](https://acoustid.org/chromaprint), which Mediarr
  runs to read media files and fingerprint music.
