# Changelog

Every release lists what changed. This file is built into each release and shown on System,
Updates.

## 0.1.0 (2026-12-15)

- One application for movies, series and music, with subtitles and indexers built in
- Several tracked versions of a title, each with its own quality profile, root folder and monitored state
- Metadata gateway with TMDB, TheTVDB, TVmaze, MusicBrainz, Cover Art Archive, fanart.tv, TheXEM and Anime-Lists, read with your own keys
- Ratings of IMDb, Rotten Tomatoes and Metacritic, through OMDb with your own key
- Local copies of TMDB, TVmaze, TheXEM and Anime-Lists in indexed SQLite, updated daily within each source's rate limits; your own MusicBrainz server in place of musicbrainz.org
- Option to hide adult titles, off by default
- 577 Cardigann indexer definitions of Jackett, native indexers, Newznab and Torznab, indexer proxies and FlareSolverr
- Indexer search and title release search limited to Usenet, torrents or both
- The download clients of Sonarr, Radarr, Lidarr and Prowlarr, all but Tribler, with queue tracking, failed and completed download handling
- Quality profiles, custom formats, delay profiles and release profiles, whose preferred terms rank releases and can go into file names
- Sync with the TRaSH Guides, with a preview of the changes before they are applied
- Notifications, also as Web Push to a browser, import lists, metadata files and custom scripts
- Maintenance rules for downloads that get nowhere and for cleaning up the library, which start as dry runs
- A calendar that other programs can subscribe to
- Subtitle providers, language profiles, scoring, upgrades, synchronisation and translation
- Users, requests, discovery and Plex, Jellyfin and Emby integration
- Requests for a 4K version of films and series, off until you turn them on
- Rules that give requests, by genre, language, keyword or user, a root folder, quality profile, series type and tags of their own, or approve them
- Sign-in with local, Plex, Jellyfin and Emby accounts, with an OpenID Connect provider, or through a reverse proxy; HTTPS without a proxy
- Migration from Sonarr, Radarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and Overseerr, from this machine or another: folder mappings (page and `--map-folder`), titles in folders not on this machine imported without a root folder and attached when one is added, download clients matched by kind and name, the Prowlarr the installs sync from found by the connection test, and addresses without `http://` or `https://`
- Updates in place from a git repository, a source folder or an archive, with a backup first, a start check and automatic rollback
- `mediarr restore` puts a backup back while Mediarr is stopped, also when a newer version has upgraded the database
- Clock check against an NTP server you choose
- The general proxy setting carries the web requests to every service and the updates in place, not only the requests to indexers; mail and the clock check connect directly
- SQLite and PostgreSQL, backups and safe mode
- No telemetry, and no contact with servers run by the Servarr projects
