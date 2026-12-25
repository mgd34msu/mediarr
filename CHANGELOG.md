# Changelog

Every release lists what changed. This file is built into each release and shown on System,
Updates.

## 0.1.0 (2026-12-24)

- One application for movies, series and music, with subtitles, indexers and requests built in
- Several tracked versions of a title, such as 1080p and 4K, each with its own quality profile, root folder and monitored state
- Metadata from TMDB, TheTVDB, TVmaze, MusicBrainz, Cover Art Archive, fanart.tv, TheXEM and Anime-Lists, read with your own keys where they need one
- Ratings of IMDb, Rotten Tomatoes and Metacritic, through OMDb with your own key
- Local copies of TMDB, TVmaze, TheXEM and Anime-Lists in indexed SQLite, updated daily within each source's rate limits; your own MusicBrainz server in place of musicbrainz.org
- Option to hide adult titles, off by default
- 577 Cardigann indexer definitions of Jackett, native indexers, Newznab and Torznab, indexer proxies and FlareSolverr
- Each indexer served as a Newznab or Torznab feed for other programs
- Indexer search and title release search limited to Usenet, torrents or both
- The download clients of Sonarr, Radarr, Lidarr and Prowlarr, all but Tribler, with queue tracking, failed and completed download handling
- Import of finished downloads by hard link, copy or move, import by hand, import of folders you have already, renaming, and a recycle bin
- Quality profiles, custom formats, delay profiles and release profiles, whose preferred terms rank releases and can go into file names
- Sync with the TRaSH Guides, with a preview of the changes before they are applied
- Import lists, collections, metadata files for media centres, and tags set by rules
- Notifications for the kinds of media you choose, also as Web Push to a browser, and custom scripts
- Maintenance rules for downloads that get nowhere and for cleaning up the library, which start as dry runs
- A calendar that other programs can subscribe to
- Subtitle providers, language profiles, scoring, upgrades, synchronisation and translation
- Users, requests, issue reports, discovery and Plex, Jellyfin and Emby integration
- Requests for a 4K version of films and series, off until you turn them on
- Rules that give requests, by genre, language, keyword or user, a root folder, quality profile, series type and tags of their own, or approve them
- Sign-in with local, Plex, Jellyfin and Emby accounts, with an OpenID Connect provider, or through a reverse proxy; HTTPS without a proxy
- Migration from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and Overseerr, on this machine or another, with folder mappings, a dry run and a report; it can be repeated until you switch over, and keeps what you changed in Mediarr
- Safe mode, which changes no file and no other program, for trying Mediarr beside existing installs
- SQLite or PostgreSQL, with scheduled backups; `mediarr restore` puts one back while Mediarr is stopped, also when a newer version has upgraded the database
- Updates in place from a git repository, a source folder or an archive, with a backup first, a start check and automatic rollback
- Health checks, among them a clock check against an NTP server you choose
- One proxy setting for the web requests to every service and the updates in place; mail and the clock check connect directly
- A web interface for phones, tablets and desktops, offered in 49 languages, translated in part so far
- An HTTP API with keys for other programs, described as OpenAPI
- A container image for amd64 and arm64, a systemd unit, and files to run Mediarr as a service on macOS and Windows
- No telemetry, and no contact with servers run by the Servarr projects
