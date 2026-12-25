//! Reading a copy of an install's database file.
//!
//! The rows are brought to the names of the API's resources: column names lose the capital
//! of their first letter (`QualityProfileId` becomes `qualityProfileId`), text that holds
//! JSON is read as JSON, and the tables the API joins (a Radarr movie and its metadata, a
//! Lidarr album and its releases) are joined here. Values that differ in form between the
//! database and the API (a quality as an id or as an object, an event type as a number or as
//! text) are read in both forms where they are used.
//!
//! Bazarr keeps its settings, and Jellyseerr and Overseerr theirs, in a file beside the
//! database rather than in it; read from a database copy, those are reported as unreadable.

use std::collections::HashMap;
use std::path::Path;

use mediarr_db::SourceDb;
use serde_json::{Map, Value, json};

use super::{Source, SourceData};
use crate::model::SourceApp;
use crate::value as v;

/// A column name in the API's spelling.
fn camel(name: &str) -> String {
    // Upper-case runs at the start are one word: `ID` becomes `id`.
    let upper = name.chars().take_while(|c| c.is_ascii_uppercase()).count();
    match upper {
        0 => name.to_string(),
        n if n == name.len() => name.to_ascii_lowercase(),
        1 => {
            let mut chars = name.chars();
            chars.next().map(|c| c.to_ascii_lowercase().to_string() + chars.as_str()).unwrap_or_default()
        }
        n => name[..n - 1].to_ascii_lowercase() + &name[n - 1..],
    }
}

/// A row as an API-shaped object.
fn shaped(row: Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (key, value) in row {
        let value = match value {
            Value::String(text) if text.starts_with('{') || text.starts_with('[') => {
                serde_json::from_str(&text).unwrap_or(Value::String(text))
            }
            other => other,
        };
        out.insert(camel(&key), value);
    }
    Value::Object(out)
}

async fn table(db: &SourceDb, name: &str) -> Result<Vec<Value>, String> {
    Ok(db.rows(name).await.map_err(|e| e.to_string())?.into_iter().map(shaped).collect())
}

fn set(record: &mut Value, key: &str, value: Value) {
    if let Some(obj) = record.as_object_mut() {
        obj.insert(key.to_string(), value);
    }
}

fn by_id(rows: &[Value]) -> HashMap<i64, Value> {
    rows.iter().filter_map(|r| Some((v::i(r, "id")?, r.clone()))).collect()
}

/// Adds the columns of `extra` that `record` does not have.
fn merge(record: &mut Value, extra: &Value) {
    if let (Some(target), Some(source)) = (record.as_object_mut(), extra.as_object()) {
        for (key, value) in source {
            if key != "id" && !target.contains_key(key) {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

/// The application a database file is of, told from its tables.
pub fn detect(db: &SourceDb) -> Option<SourceApp> {
    let has = |t: &str| db.has_table(t);
    if has("Movies") && has("MovieFiles") {
        Some(SourceApp::Radarr)
    } else if has("Series") && has("Episodes") {
        Some(SourceApp::Sonarr)
    } else if has("Artists") && has("Albums") {
        Some(SourceApp::Lidarr)
    } else if has("Indexers") && has("AppSyncProfiles") {
        Some(SourceApp::Prowlarr)
    } else if has("table_shows") || has("table_movies") {
        Some(SourceApp::Bazarr)
    } else if has("media_request") && has("user") {
        Some(SourceApp::Jellyseerr)
    } else {
        None
    }
}

/// Reads everything the importer uses from a database copy.
pub async fn read(path: &Path, source: &Source) -> SourceData {
    let mut data = SourceData {
        key: source.key.clone(),
        app: Some(source.app),
        instance: source.instance.clone(),
        from_database: true,
        ..Default::default()
    };
    let db = match SourceDb::open(path).await {
        Ok(db) => db,
        Err(e) => {
            data.problem("connection", e.to_string());
            return data;
        }
    };
    let found = detect(&db);
    let same_family = matches!(
        (found, source.app),
        (Some(SourceApp::Jellyseerr), SourceApp::Overseerr)
            | (Some(SourceApp::Jellyseerr), SourceApp::Jellyseerr)
    );
    if found != Some(source.app) && !same_family {
        data.problem(
            "connection",
            match found {
                Some(app) => {
                    format!("the file is a {} database, not a {} one", app.label(), source.app.label())
                }
                None => format!("the file is not a {} database", source.app.label()),
            },
        );
        db.close().await;
        return data;
    }
    data.version = schema_version(&db).await;
    let outcome = match source.app {
        SourceApp::Radarr | SourceApp::Sonarr | SourceApp::Lidarr => {
            read_servarr(&db, source.app, &mut data).await
        }
        SourceApp::Prowlarr => read_prowlarr(&db, &mut data).await,
        SourceApp::Bazarr => read_bazarr(&db, &mut data).await,
        SourceApp::Jellyseerr | SourceApp::Overseerr => read_seerr(&db, &mut data).await,
    };
    if let Err(e) = outcome {
        data.problem("connection", e);
    }
    db.close().await;
    data
}

/// The schema version the Servarr applications record, as the version the report shows.
async fn schema_version(db: &SourceDb) -> Option<String> {
    let rows = db.rows("VersionInfo").await.ok()?;
    let last = rows.iter().filter_map(|r| r.get("Version").and_then(Value::as_i64)).max()?;
    Some(format!("database schema {last}"))
}

/// The tags column of a row: JSON text of ids, read already as a list.
fn tags_of(record: &Value) -> Value {
    json!(v::ids(record, "tags"))
}

/// The rows of a provider table (indexers, clients, notifications, lists), with settings.
async fn providers(db: &SourceDb, table_name: &str) -> Result<Vec<Value>, String> {
    let mut rows = table(db, table_name).await?;
    for row in &mut rows {
        let tags = tags_of(row);
        set(row, "tags", tags);
    }
    Ok(rows)
}

/// The Config table as one object of key to value.
async fn config(db: &SourceDb) -> Result<Value, String> {
    let mut out = Map::new();
    for row in db.rows("Config").await.map_err(|e| e.to_string())? {
        let key = row.get("Key").and_then(Value::as_str).map(str::to_string);
        if let Some(key) = key {
            out.insert(key, row.get("Value").cloned().unwrap_or(Value::Null));
        }
    }
    Ok(Value::Object(out))
}

async fn read_servarr(db: &SourceDb, app: SourceApp, data: &mut SourceData) -> Result<(), String> {
    data.put("tag", table(db, "Tags").await?);
    data.put("rootFolder", table(db, "RootFolders").await?);
    data.put("qualityDefinition", table(db, "QualityDefinitions").await?);
    data.put("customFormat", custom_formats(table(db, "CustomFormats").await?));
    data.put("qualityProfile", table(db, "QualityProfiles").await?);
    let mut delays = table(db, "DelayProfiles").await?;
    for d in &mut delays {
        let tags = tags_of(d);
        set(d, "tags", tags);
    }
    data.put("delayProfile", delays);
    let mut releases = table(db, "ReleaseProfiles").await?;
    for r in &mut releases {
        let tags = tags_of(r);
        set(r, "tags", tags);
    }
    data.put("releaseProfile", releases);
    data.put("indexer", providers(db, "Indexers").await?);
    data.put("downloadClient", providers(db, "DownloadClients").await?);
    data.put("remotePathMapping", table(db, "RemotePathMappings").await?);
    data.put("notification", providers(db, "Notifications").await?);
    data.put("importList", providers(db, "ImportLists").await?);
    if let Some(naming) = table(db, "NamingConfig").await?.into_iter().next() {
        data.set("naming", naming);
    }
    let config = config(db).await?;
    data.set("mediaManagement", config.clone());
    data.set("downloadClientConfig", config.clone());
    data.set("indexerConfig", config);
    match app {
        SourceApp::Radarr => read_radarr(db, data).await?,
        SourceApp::Sonarr => read_sonarr(db, data).await?,
        SourceApp::Lidarr => read_lidarr(db, data).await?,
        _ => {}
    }
    Ok(())
}

/// Custom formats as stored: each specification is `{ type, body }` with the body holding
/// its name, negate, required and fields. Brought to the export shape, with `fields` as an
/// object.
fn custom_formats(rows: Vec<Value>) -> Vec<Value> {
    rows.into_iter()
        .map(|mut row| {
            let specs: Vec<Value> = v::arr(&row, "specifications")
                .iter()
                .map(|spec| {
                    let body = v::get(spec, "body").cloned().unwrap_or_else(|| spec.clone());
                    let implementation =
                        v::s(spec, "type").or_else(|| v::s(spec, "implementation")).unwrap_or_default();
                    let mut fields = Map::new();
                    if let Some(obj) = body.as_object() {
                        for (key, value) in obj {
                            if !matches!(
                                key.to_ascii_lowercase().as_str(),
                                "name" | "negate" | "required" | "implementationname"
                            ) {
                                fields.insert(camel(key), value.clone());
                            }
                        }
                    }
                    json!({
                        "name": v::s(&body, "name").unwrap_or_else(|| implementation.clone()),
                        "implementation": implementation,
                        "negate": v::flag(&body, "negate"),
                        "required": v::flag(&body, "required"),
                        "fields": fields,
                    })
                })
                .collect();
            set(&mut row, "specifications", Value::Array(specs));
            row
        })
        .collect()
}

/// Gives every movie the names it has besides its title, which are in a table of their own.
fn name_movies(movies: &mut [Value], key: &str, names: Vec<Value>) {
    let mut of_movie: HashMap<i64, Vec<Value>> = HashMap::new();
    for name in names {
        if let Some(id) = v::i(&name, "movieMetadataId").or_else(|| v::i(&name, "movieId")) {
            of_movie.entry(id).or_default().push(name);
        }
    }
    for movie in movies {
        let id = v::i(movie, "movieMetadataId").or_else(|| v::i(movie, "id"));
        if let Some(names) = id.and_then(|id| of_movie.remove(&id)) {
            set(movie, key, Value::Array(names));
        }
    }
}

async fn read_radarr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    let metadata = by_id(&table(db, "MovieMetadata").await?);
    let mut movies = table(db, "Movies").await?;
    for movie in &mut movies {
        if let Some(meta) = v::i(movie, "movieMetadataId").and_then(|id| metadata.get(&id)) {
            merge(movie, meta);
        }
        let tags = tags_of(movie);
        set(movie, "tags", tags);
    }
    name_movies(&mut movies, "alternateTitles", table(db, "AlternativeTitles").await?);
    // The films of the oldest versions have no metadata of their own, nor these names.
    if db.has_table("MovieMetadata") {
        let wanted = ["MovieMetadataId", "Language", "Title"];
        let names = db.columns("MovieTranslations", &wanted).await.map_err(|e| e.to_string())?;
        name_movies(&mut movies, "translations", names.into_iter().map(shaped).collect());
    }
    data.put("title", movies);
    data.put("mediaFile", table(db, "MovieFiles").await?);
    let mut collections = table(db, "Collections").await?;
    for collection in &mut collections {
        let tags = tags_of(collection);
        set(collection, "tags", tags);
    }
    data.put("collection", collections);
    let mut exclusions = table(db, "ImportExclusions").await?;
    if exclusions.is_empty() {
        exclusions = table(db, "ImportListExclusions").await?;
    }
    for e in &mut exclusions {
        if v::s(e, "movieTitle").is_some() && v::s(e, "title").is_none() {
            let title = v::text(e, "movieTitle");
            set(e, "title", json!(title));
        }
        if v::i(e, "movieYear").is_some() && v::i(e, "year").is_none() {
            let year = v::i(e, "movieYear");
            set(e, "year", json!(year));
        }
    }
    data.put("importListExclusion", exclusions);
    data.put("history", table(db, "History").await?);
    data.put("blocklist", table(db, "Blocklist").await?);
    Ok(())
}

async fn read_sonarr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    let mut series = table(db, "Series").await?;
    for s in &mut series {
        let tags = tags_of(s);
        set(s, "tags", tags);
    }
    data.put("title", series);
    data.put("episode", table(db, "Episodes").await?);
    data.put("mediaFile", table(db, "EpisodeFiles").await?);
    data.put("importListExclusion", table(db, "ImportListExclusions").await?);
    data.put("languageProfile", table(db, "LanguageProfiles").await?);
    let mut history = table(db, "History").await?;
    for h in &mut history {
        if let Some(id) = v::i(h, "episodeId") {
            set(h, "episodeIds", json!([id]));
        }
    }
    data.put("history", history);
    data.put("blocklist", table(db, "Blocklist").await?);
    Ok(())
}

async fn read_lidarr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    let metadata = by_id(&table(db, "ArtistMetadata").await?);
    let mut artists = table(db, "Artists").await?;
    let mut artist_of_metadata: HashMap<i64, i64> = HashMap::new();
    for artist in &mut artists {
        if let Some(meta_id) = v::i(artist, "artistMetadataId") {
            if let Some(meta) = metadata.get(&meta_id) {
                merge(artist, meta);
                if let Some(name) = v::s(meta, "name") {
                    set(artist, "artistName", json!(name));
                }
                if let Some(kind) = v::s(meta, "type") {
                    set(artist, "artistType", json!(kind));
                }
            }
            if let Some(id) = v::i(artist, "id") {
                artist_of_metadata.insert(meta_id, id);
            }
        }
        let tags = tags_of(artist);
        set(artist, "tags", tags);
    }
    data.put("title", artists);
    let releases = table(db, "AlbumReleases").await?;
    let mut releases_of: HashMap<i64, Vec<Value>> = HashMap::new();
    let mut album_of_release: HashMap<i64, i64> = HashMap::new();
    for release in releases {
        if let Some(album) = v::i(&release, "albumId") {
            if let Some(id) = v::i(&release, "id") {
                album_of_release.insert(id, album);
            }
            releases_of.entry(album).or_default().push(release);
        }
    }
    let mut albums = table(db, "Albums").await?;
    let mut artist_of_album: HashMap<i64, i64> = HashMap::new();
    for album in &mut albums {
        if let Some(artist) = v::i(album, "artistMetadataId").and_then(|m| artist_of_metadata.get(&m)) {
            set(album, "artistId", json!(artist));
            if let Some(id) = v::i(album, "id") {
                artist_of_album.insert(id, *artist);
            }
        }
        let own = v::i(album, "id").and_then(|id| releases_of.remove(&id)).unwrap_or_default();
        set(album, "releases", Value::Array(own));
    }
    data.put("album", albums);
    let mut tracks = table(db, "Tracks").await?;
    for track in &mut tracks {
        // A track says which release it is on, and no more; the artist it names itself is the
        // one credited for it, who need not be the album's.
        let album = v::i(track, "albumReleaseId").and_then(|r| album_of_release.get(&r)).copied();
        let Some(album) = album.or_else(|| v::i(track, "albumId")) else { continue };
        set(track, "albumId", json!(album));
        if let Some(artist) = artist_of_album.get(&album) {
            set(track, "artistId", json!(artist));
        }
    }
    data.put("track", tracks);
    data.put("mediaFile", table(db, "TrackFiles").await?);
    data.put("metadataProfile", table(db, "MetadataProfiles").await?);
    data.put("importListExclusion", table(db, "ImportListExclusions").await?);
    data.put("history", table(db, "History").await?);
    data.put("blocklist", table(db, "Blocklist").await?);
    Ok(())
}

async fn read_prowlarr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    data.put("tag", table(db, "Tags").await?);
    data.put("appProfile", table(db, "AppSyncProfiles").await?);
    data.put("indexerProxy", providers(db, "IndexerProxies").await?);
    data.put("indexer", providers(db, "Indexers").await?);
    data.put("downloadClient", providers(db, "DownloadClients").await?);
    data.put("notification", providers(db, "Notifications").await?);
    Ok(())
}

async fn read_bazarr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    data.unreadable.push((
        "subtitleSettings".into(),
        "Bazarr keeps its settings and provider accounts in config.yaml, not in its database; read Bazarr over its API to import them"
            .into(),
    ));
    let profiles = table(db, "table_languages_profiles").await?;
    data.put("subtitleProfile", profiles);
    let languages = table(db, "table_settings_languages").await?;
    data.put("language", languages);
    let episodes = by_id(&renamed_ids(table(db, "table_episodes").await?, "sonarrEpisodeId"));
    let movies = renamed_ids(table(db, "table_movies").await?, "radarrId");
    let shows = table(db, "table_shows").await?;
    data.put("subtitleTitle", shows.into_iter().map(|s| super::http::tag_kind(s, "series")).collect());
    data.put("subtitleTitle", movies.iter().map(|m| super::http::tag_kind(m.clone(), "movie")).collect());
    let movies = by_id(&movies);
    for record in table(db, "table_history").await? {
        let mut record = record;
        if let Some(episode) = v::i(&record, "sonarrEpisodeId").and_then(|id| episodes.get(&id))
            && let Some(path) = v::s(episode, "path")
            && v::s(&record, "video_path").is_none()
        {
            set(&mut record, "video_path", json!(path));
        }
        data.put("subtitleHistory", vec![super::http::tag_kind(record, "episode")]);
    }
    for record in table(db, "table_history_movie").await? {
        let mut record = record;
        if let Some(movie) = v::i(&record, "radarrId").and_then(|id| movies.get(&id))
            && let Some(path) = v::s(movie, "path")
            && v::s(&record, "video_path").is_none()
        {
            set(&mut record, "video_path", json!(path));
        }
        data.put("subtitleHistory", vec![super::http::tag_kind(record, "movie")]);
    }
    Ok(())
}

/// Rows keyed by another id column, under `id`.
fn renamed_ids(rows: Vec<Value>, key: &str) -> Vec<Value> {
    rows.into_iter()
        .map(|mut row| {
            if let Some(id) = v::i(&row, key) {
                set(&mut row, "id", json!(id));
            }
            row
        })
        .collect()
}

async fn read_seerr(db: &SourceDb, data: &mut SourceData) -> Result<(), String> {
    data.unreadable.push((
        "requestSettings".into(),
        "Jellyseerr and Overseerr keep their settings, and with them the media server connections, in settings.json, not in their database; read the install over its API to import them"
            .into(),
    ));
    let settings = by_id(&table(db, "user_settings").await?);
    let mut users = table(db, "user").await?;
    let settings_of_user: HashMap<i64, Value> =
        settings.values().filter_map(|s| Some((v::i(s, "userId")?, s.clone()))).collect();
    for user in &mut users {
        if let Some(s) = v::i(user, "id").and_then(|id| settings_of_user.get(&id)) {
            set(user, "settings", s.clone());
        }
    }
    data.put("user", users);
    let mut media = by_id(&table(db, "media").await?);
    let mut known: HashMap<i64, Vec<Value>> = HashMap::new();
    for season in table(db, "season").await? {
        if let Some(of) = v::i(&season, "mediaId") {
            known.entry(of).or_default().push(season);
        }
    }
    for (id, seasons) in known {
        if let Some(media) = media.get_mut(&id) {
            set(media, "seasons", Value::Array(seasons));
        }
    }
    let seasons = table(db, "season_request").await?;
    let mut seasons_of: HashMap<i64, Vec<Value>> = HashMap::new();
    for season in seasons {
        if let Some(request) = v::i(&season, "requestId") {
            seasons_of.entry(request).or_default().push(season);
        }
    }
    let mut requests = table(db, "media_request").await?;
    for request in &mut requests {
        if let Some(m) = v::i(request, "mediaId").and_then(|id| media.get(&id)) {
            set(request, "media", m.clone());
        }
        if let Some(user) = v::i(request, "requestedById") {
            set(request, "requestedBy", json!({ "id": user }));
        }
        if let Some(user) = v::i(request, "modifiedById") {
            set(request, "modifiedBy", json!({ "id": user }));
        }
        let own = v::i(request, "id").and_then(|id| seasons_of.remove(&id)).unwrap_or_default();
        set(request, "seasons", Value::Array(own));
    }
    data.put("request", requests);
    let comments = table(db, "issue_comment").await?;
    let mut comments_of: HashMap<i64, Vec<Value>> = HashMap::new();
    for mut comment in comments {
        if let Some(user) = v::i(&comment, "userId") {
            set(&mut comment, "user", json!({ "id": user }));
        }
        if let Some(issue) = v::i(&comment, "issueId") {
            comments_of.entry(issue).or_default().push(comment);
        }
    }
    let mut issues = table(db, "issue").await?;
    for issue in &mut issues {
        if let Some(m) = v::i(issue, "mediaId").and_then(|id| media.get(&id)) {
            set(issue, "media", m.clone());
        }
        if let Some(user) = v::i(issue, "createdById") {
            set(issue, "createdBy", json!({ "id": user }));
        }
        if let Some(user) = v::i(issue, "modifiedById") {
            set(issue, "modifiedBy", json!({ "id": user }));
        }
        let own = v::i(issue, "id").and_then(|id| comments_of.remove(&id)).unwrap_or_default();
        set(issue, "comments", Value::Array(own));
    }
    data.put("issue", issues);
    Ok(())
}
