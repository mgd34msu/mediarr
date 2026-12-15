# Changelog

Every release lists what changed. This file is built into each release and shown on System,
Updates.

## 0.1.0 (2026-12-15)

- One application for movies, series and music, with subtitles and indexers built in
- Several tracked versions of a title, each with its own quality profile, root folder and monitored state
- Metadata gateway with TMDB, TheTVDB, TVmaze, MusicBrainz, Cover Art Archive, fanart.tv, TheXEM and Anime-Lists, read with your own keys
- Local copies of TMDB, TVmaze, TheXEM and Anime-Lists in indexed SQLite, updated daily within each source's rate limits; your own MusicBrainz server in place of musicbrainz.org
- Option to hide adult titles, off by default
- Cardigann indexer definitions, native indexers, Newznab and Torznab, indexer proxies and FlareSolverr
- Every upstream download client, with queue tracking, failed and completed download handling
- Notifications, import lists, metadata files and custom scripts
- Subtitle providers, language profiles, scoring, upgrades, synchronisation and translation
- Users, requests, discovery and Plex, Jellyfin and Emby integration
- Migration from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and Overseerr
- Updates in place from a git repository, a source folder or an archive, with a backup first, a start check and automatic rollback
- Clock check against an NTP server you choose
- SQLite and PostgreSQL, backups and safe mode
- No telemetry, and no contact with servers run by the Servarr projects
