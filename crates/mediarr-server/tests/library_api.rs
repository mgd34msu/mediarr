//! The library through the API: music's three levels with one chosen release per album, the
//! settings and tags of a version, moving a version, versions that find their root folder
//! again, and titles and items that are in a library once. On the database under test.

#![allow(clippy::disallowed_methods)] // Tests lay out library folders directly.

use axum::http::StatusCode;
use mediarr_apptest::{App, shown};
use serde_json::{Value, json};

async fn root(app: &App, media_type: &str, folder: &str) -> Value {
    let path = app.folder(folder);
    app.post("/api/v1/rootfolder", json!({ "mediaType": media_type, "path": shown(&path) }))
        .await
        .expect(StatusCode::CREATED)
}

fn node(kind: &str, name: &str, number: Option<i32>, children: Vec<Value>) -> Value {
    json!({ "kind": kind, "name": name, "number": number, "children": children })
}

fn tracks(count: i32) -> Vec<Value> {
    (1..=count).map(|n| node("track", &format!("Track {n}"), Some(n), vec![])).collect()
}

fn item<'a>(title: &'a Value, kind: &str, name: &str) -> &'a Value {
    title["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["kind"] == kind && i["name"] == name)
        .unwrap_or_else(|| panic!("no {kind} named {name} in {title}"))
}

fn below<'a>(title: &'a Value, parent: &Value) -> Vec<&'a Value> {
    title["items"].as_array().unwrap().iter().filter(|i| i["parentId"] == parent["id"]).collect()
}

fn monitored_in(item: &Value, version: &Value) -> bool {
    item["monitoredIn"].as_array().unwrap().contains(&version["id"])
}

/// An artist with two albums, each with several releases of their own tracks: of each album
/// exactly one release is the monitored one in each version, choosing another gives up the
/// first, and its tracks follow the release they are on.
#[tokio::test]
async fn an_artist_has_albums_with_one_chosen_release_each_and_tracks_below_it() {
    let app = App::start().await;
    let music = root(&app, "artist", "music").await;
    let artist = json!({
        "mediaType": "artist", "foreignId": "mbid:artist", "name": "The Band",
        "data": { "artistType": "Group" },
        "versions": [
            { "name": "Lossless", "rootFolderId": music["id"] },
            { "name": "Portable", "rootFolderId": music["id"], "folder": "The Band (portable)", "monitored": false },
        ],
        "items": [
            node("album", "First", None, vec![
                node("release", "First (CD)", None, tracks(3)),
                node("release", "First (vinyl)", None, tracks(4)),
                node("release", "First (deluxe)", None, tracks(5)),
            ]),
            node("album", "Second", None, vec![
                node("release", "Second (CD)", None, tracks(2)),
                node("release", "Second (digital)", None, tracks(2)),
            ]),
        ],
    });
    let added = app.post("/api/v1/title", artist).await.expect(StatusCode::CREATED);
    assert_eq!(added["items"].as_array().unwrap().len(), 2 + 5 + 3 + 4 + 5 + 2 + 2);
    let (lossless, portable) = (&added["versions"][0], &added["versions"][1]);
    let id = added["id"].as_i64().unwrap();

    // On adding, the first release of each album is the chosen one, in every version.
    for version in [lossless, portable] {
        for album in ["First", "Second"] {
            let releases = below(&added, item(&added, "album", album));
            let chosen: Vec<_> = releases.iter().filter(|r| monitored_in(r, version)).collect();
            assert_eq!(chosen.len(), 1, "{album} in {}", version["name"]);
            assert_eq!(chosen[0]["name"], format!("{album} (CD)"));
        }
    }

    // Choosing the deluxe release of the first album in one version gives up the CD there,
    // with its tracks, and changes nothing in the other version or the other album.
    let deluxe = item(&added, "release", "First (deluxe)")["id"].clone();
    app.put(
        &format!("/api/v1/version/{}/monitored", lossless["id"]),
        json!({ "itemIds": [deluxe], "monitored": true, "withDescendants": true }),
    )
    .await
    .expect(StatusCode::NO_CONTENT);
    let after = app.get(&format!("/api/v1/title/{id}")).await.expect(StatusCode::OK);
    let state = |name: &str, version: &Value| monitored_in(item(&after, "release", name), version);
    assert!(state("First (deluxe)", lossless) && !state("First (CD)", lossless));
    assert!(state("First (CD)", portable) && !state("First (deluxe)", portable));
    assert!(state("Second (CD)", lossless));
    let deluxe_tracks = below(&after, item(&after, "release", "First (deluxe)"));
    assert_eq!(deluxe_tracks.len(), 5);
    assert!(deluxe_tracks.iter().all(|t| monitored_in(t, lossless)));

    // A release is given up only by choosing another; two releases of one album at once,
    // or releases of another title, are refused.
    let refused = app
        .put(
            &format!("/api/v1/version/{}/monitored", lossless["id"]),
            json!({ "itemIds": [deluxe], "monitored": false, "withDescendants": false }),
        )
        .await;
    assert_eq!(refused.error(StatusCode::CONFLICT), "conflict");
    let two = [
        item(&after, "release", "First (CD)")["id"].clone(),
        item(&after, "release", "First (vinyl)")["id"].clone(),
    ];
    let refused = app
        .put(
            &format!("/api/v1/version/{}/monitored", lossless["id"]),
            json!({ "itemIds": two, "monitored": true, "withDescendants": false }),
        )
        .await;
    assert_eq!(refused.error(StatusCode::BAD_REQUEST), "invalid");

    // A release added later to an album that has a chosen one is not chosen; a new album's
    // first release is.
    let second_album = item(&after, "album", "Second")["id"].clone();
    app.post(
        &format!("/api/v1/title/{id}/items"),
        json!({ "parentId": second_album, "items": [node("release", "Second (tape)", None, tracks(1))] }),
    )
    .await
    .expect(StatusCode::CREATED);
    app.post(
        &format!("/api/v1/title/{id}/items"),
        json!({ "parentId": null, "items": [node("album", "Third", None, vec![
            node("release", "Third (CD)", None, tracks(1)),
            node("release", "Third (vinyl)", None, tracks(1)),
        ])] }),
    )
    .await
    .expect(StatusCode::CREATED);
    let last = app.get(&format!("/api/v1/title/{id}")).await.expect(StatusCode::OK);
    for version in [lossless, portable] {
        assert!(!monitored_in(item(&last, "release", "Second (tape)"), version));
        assert!(monitored_in(item(&last, "release", "Third (CD)"), version));
        assert!(!monitored_in(item(&last, "release", "Third (vinyl)"), version));
    }
    // Tracks hang below releases, releases below albums, and nothing deeper is taken.
    let track = below(&last, item(&last, "release", "Third (CD)"))[0]["id"].clone();
    let deeper = app
        .post(
            &format!("/api/v1/title/{id}/items"),
            json!({ "parentId": track, "items": [node("track", "x", Some(9), vec![])] }),
        )
        .await;
    assert_eq!(deeper.error(StatusCode::BAD_REQUEST), "invalid");
    let listed = app.get("/api/v1/library/artist").await.expect(StatusCode::OK);
    assert_eq!(
        (listed["total"].clone(), listed["records"][0]["name"].clone()),
        (json!(1), json!("The Band"))
    );
    app.stop().await;
}

/// A version carries the settings its media type declares, complete with defaults, and tags
/// of its own; changing them changes only what is given, and wrong ones are refused.
#[tokio::test]
async fn a_version_has_settings_and_tags_of_its_own() {
    let app = App::start().await;
    let tv = root(&app, "series", "tv").await;
    let tag =
        app.post("/api/v1/tag", json!({ "label": "kids" })).await.expect(StatusCode::CREATED)["id"].clone();
    let other =
        app.post("/api/v1/tag", json!({ "label": "4k" })).await.expect(StatusCode::CREATED)["id"].clone();
    let series = json!({
        "mediaType": "series", "foreignId": "tvdb:1", "name": "Show",
        "versions": [{ "name": "HD", "rootFolderId": tv["id"], "data": { "seasonFolder": false }, "tags": [tag] }],
    });
    let added = app.post("/api/v1/title", series).await.expect(StatusCode::CREATED);
    let version = &added["versions"][0];
    assert_eq!(version["data"], json!({ "seasonFolder": false, "monitorNewItems": "all" }));
    assert_eq!(version["tags"], json!([tag]));
    assert_eq!(added["tags"], json!([]), "the version's tags are not the title's");

    let at = format!("/api/v1/version/{}", version["id"]);
    let changed = app.put(&at, json!({ "data": { "monitorNewItems": "none" }, "tags": [other] })).await;
    let changed = changed.expect(StatusCode::OK);
    assert_eq!(changed["data"], json!({ "seasonFolder": false, "monitorNewItems": "none" }));
    assert_eq!(changed["tags"], json!([other]));
    for (wrong, why) in [
        (json!({ "data": { "monitorNewItems": "sometimes" } }), "a value that is not one of the choices"),
        (json!({ "data": { "seasonFolder": "yes" } }), "text where a switch belongs"),
        (json!({ "data": { "unknown": 1 } }), "a setting the media type does not declare"),
        (json!({ "data": [1] }), "settings that are not an object"),
        (json!({ "tags": [9999] }), "a tag that does not exist"),
    ] {
        assert_eq!(app.put(&at, wrong).await.error(StatusCode::BAD_REQUEST), "invalid", "{why}");
    }
    let kept = app.get(&format!("/api/v1/title/{}", added["id"])).await.expect(StatusCode::OK);
    assert_eq!(kept["versions"][0]["data"], changed["data"]);
    assert_eq!(kept["versions"][0]["tags"], json!([other]));
    // A tag in use by a version counts as used, and is not deleted while the version
    // carries it; taken off the version, it can be.
    let details = app.get("/api/v1/tag/detail").await.expect(StatusCode::OK);
    let used = details.as_array().unwrap().iter().find(|d| d["id"] == other).unwrap();
    assert_eq!(used["usageCount"], 1, "{used}");
    let refused = app.delete(&format!("/api/v1/tag/{other}")).await;
    assert_eq!(refused.error(StatusCode::CONFLICT), "conflict");
    let still = app.get(&format!("/api/v1/title/{}", added["id"])).await.expect(StatusCode::OK);
    assert_eq!(still["versions"][0]["tags"], json!([other]));
    app.put(&at, json!({ "tags": [] })).await.expect(StatusCode::OK);
    app.delete(&format!("/api/v1/tag/{other}")).await.expect(StatusCode::NO_CONTENT);
    let untagged = app.get(&format!("/api/v1/title/{}", added["id"])).await.expect(StatusCode::OK);
    assert_eq!(untagged["versions"][0]["tags"], json!([]));
    app.stop().await;
}

/// A version moves to another root folder, keeping its folder name or taking a new one, and a
/// version whose root folder was removed finds it again when the folder is added back.
#[tokio::test]
async fn a_version_moves_between_root_folders_and_finds_a_removed_one_again() {
    let app = App::start().await;
    let first = root(&app, "movie", "films").await;
    let second = root(&app, "movie", "films-4k").await;
    let film = json!({
        "mediaType": "movie", "foreignId": "tmdb:949", "name": "Heat", "year": 1995,
        "versions": [{ "name": "HD", "rootFolderId": first["id"] }],
    });
    let added = app.post("/api/v1/title", film).await.expect(StatusCode::CREATED);
    let at = format!("/api/v1/version/{}", added["versions"][0]["id"]);
    let base = |r: &Value| r["path"].as_str().unwrap().to_string();

    let moved = app.put(&at, json!({ "rootFolderId": second["id"] })).await.expect(StatusCode::OK);
    assert_eq!(
        (moved["rootFolderId"].clone(), moved["path"].clone()),
        (second["id"].clone(), json!(format!("{}/Heat (1995)", base(&second))))
    );
    let renamed = app.put(&at, json!({ "folder": "Heat 4K" })).await.expect(StatusCode::OK);
    assert_eq!(renamed["path"], format!("{}/Heat 4K", base(&second)));
    let whole =
        app.put(&at, json!({ "folder": format!("{}/Heat back", base(&first)) })).await.expect(StatusCode::OK);
    assert_eq!(
        (whole["rootFolderId"].clone(), whole["path"].clone()),
        (first["id"].clone(), json!(format!("{}/Heat back", base(&first))))
    );
    let outside = app.put(&at, json!({ "folder": shown(&app.dir.path().join("elsewhere/Heat")) })).await;
    assert_eq!(outside.error(StatusCode::BAD_REQUEST), "invalid");
    let mismatch =
        app.put(&at, json!({ "rootFolderId": second["id"], "folder": format!("{}/x", base(&first)) })).await;
    assert_eq!(mismatch.error(StatusCode::BAD_REQUEST), "invalid");

    // The root folder goes; the version stays where it is, without one; the folder comes back
    // and the version has it again.
    app.delete(&format!("/api/v1/rootfolder/{}", first["id"])).await.expect(StatusCode::NO_CONTENT);
    let orphaned = app.get(&format!("/api/v1/title/{}", added["id"])).await.expect(StatusCode::OK);
    assert_eq!(orphaned["versions"][0]["rootFolderId"], Value::Null);
    assert_eq!(orphaned["versions"][0]["path"], format!("{}/Heat back", base(&first)));
    let again = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": base(&first) }))
        .await
        .expect(StatusCode::CREATED);
    let title_at = format!("/api/v1/title/{}", added["id"]);
    let found = app.until(&title_at, |t| t["versions"][0]["rootFolderId"] == again["id"]).await;
    assert_eq!(found["versions"][0]["path"], format!("{}/Heat back", base(&first)));
    app.stop().await;
}

/// A title is in a library once by its foreign id in any case, and an item once below its
/// parent by number and once in its title by foreign id: in one request, across requests.
#[tokio::test]
async fn titles_and_items_are_in_a_library_once() {
    let app = App::start().await;
    let tv = root(&app, "series", "tv").await;
    let series = |foreign_id: &str, folder: &str, items: Value| {
        json!({
            "mediaType": "series", "foreignId": foreign_id, "name": "Show",
            "versions": [{ "name": "HD", "rootFolderId": tv["id"], "folder": folder }], "items": items,
        })
    };
    let added = app.post("/api/v1/title", series("tvdb:1", "a", json!([]))).await.expect(StatusCode::CREATED);
    let again = app.post("/api/v1/title", series("TVDB:1", "b", json!([]))).await;
    assert_eq!(again.error(StatusCode::CONFLICT), "conflict");

    let season = |number: i32, foreign_id: &str| json!({ "kind": "season", "number": number, "name": "S", "foreignId": foreign_id });
    for (items, why) in [
        (json!([season(1, "s:1"), season(1, "s:2")]), "one number twice in one request"),
        (json!([season(1, "s:1"), season(2, "S:1")]), "one foreign id twice in one request"),
    ] {
        let refused = app.post("/api/v1/title", series("tvdb:2", "c", items)).await;
        assert_eq!(refused.error(StatusCode::CONFLICT), "conflict", "{why}");
    }
    let items_at = format!("/api/v1/title/{}/items", added["id"]);
    app.post(&items_at, json!({ "parentId": null, "items": [season(1, "s:1")] }))
        .await
        .expect(StatusCode::CREATED);
    for (items, why) in [
        (json!([season(1, "s:9")]), "a number that is taken"),
        (json!([season(2, "S:1")]), "a foreign id that is taken"),
    ] {
        let refused = app.post(&items_at, json!({ "parentId": null, "items": items })).await;
        assert_eq!(refused.error(StatusCode::CONFLICT), "conflict", "{why}");
    }
    let stored = app.get(&format!("/api/v1/title/{}", added["id"])).await.expect(StatusCode::OK);
    assert_eq!(stored["items"].as_array().unwrap().len(), 1);
    app.stop().await;
}
