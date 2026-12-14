//! Titles, their items and their tracked versions, and the root folders they live under, on
//! the database under test.
#![allow(clippy::disallowed_methods)] // Tests lay out and inspect library folders directly.

mod common;

use common::{Bed, episode, film, season, show, text, version};
use mediarr_core::Error;
use mediarr_core::events::{Action, Received};
use mediarr_core::media::library::{ListQuery, NewItem, NewVersion, SortBy, VersionChange};
use mediarr_core::root_folders::NewRootFolder;

fn invalid(result: Result<impl std::fmt::Debug, Error>, needle: &str) {
    match result {
        Err(Error::Invalid(message)) => {
            assert!(message.contains(needle), "{message:?} does not mention {needle:?}")
        }
        other => panic!("expected a refusal mentioning {needle:?}, got {other:?}"),
    }
}

fn conflict(result: Result<impl std::fmt::Debug, Error>, needle: &str) {
    match result {
        Err(Error::Conflict(message)) => {
            assert!(message.contains(needle), "{message:?} does not mention {needle:?}")
        }
        other => panic!("expected a conflict mentioning {needle:?}, got {other:?}"),
    }
}

/// The next event about a title, passing over events about other resources.
async fn next_title_event(
    sub: &mut mediarr_core::events::Subscription,
) -> std::sync::Arc<mediarr_core::events::Event> {
    loop {
        match sub.recv().await {
            Received::Event(e) if e.resource == "title" => return e,
            Received::Event(_) => {}
            other => panic!("the event stream ended or skipped: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_title_is_tracked_in_several_versions_each_with_its_own_folder_profile_and_state() {
    let bed = Bed::new().await;
    let hd = bed.root("film", "films").await;
    let uhd = bed.root("film", "films-4k").await;

    let added = bed
        .library
        .add_title(film(
            "Mission: Impossible",
            1996,
            "tmdb:954",
            vec![
                NewVersion { profile_id: Some(1), ..version("1080p", hd.id) },
                NewVersion { profile_id: Some(2), monitored: false, ..version("4K", uhd.id) },
            ],
        ))
        .await
        .unwrap();
    let title = &added.title;
    assert_eq!(title.sort_name, "mission: impossible");
    assert_eq!(title.versions.len(), 2);
    let (first, second) = (&title.versions[0], &title.versions[1]);
    assert_eq!(
        (first.name.as_str(), first.position, first.profile_id, first.monitored),
        ("1080p", 0, Some(1), true)
    );
    assert_eq!(
        (second.name.as_str(), second.position, second.profile_id, second.monitored),
        ("4K", 1, Some(2), false)
    );
    assert_eq!(first.path, format!("{}/Mission - Impossible (1996)", hd.path));
    assert_eq!(second.path, format!("{}/Mission - Impossible (1996) [4K]", uhd.path));
    assert_eq!((first.root_folder_id, second.root_folder_id), (Some(hd.id), Some(uhd.id)));

    // A third version in a root folder that already holds one gets a folder of its own.
    let third = bed.library.add_version(title.id, version("Remux", hd.id)).await.unwrap();
    assert_eq!(third.position, 2);
    assert_eq!(third.path, format!("{}/Mission - Impossible (1996) [Remux]", hd.path));
    // Names are unique per title whatever their case, and so are folders.
    conflict(
        bed.library.add_version(title.id, version("remux", uhd.id)).await,
        "already has a version named",
    );
    conflict(
        bed.library
            .add_version(
                title.id,
                NewVersion { folder: Some("Mission - Impossible (1996)".into()), ..version("Extra", hd.id) },
            )
            .await,
        "used by another version",
    );

    // Each version changes on its own.
    let changed = bed
        .library
        .update_version(
            second.id,
            VersionChange { name: Some("UHD".into()), profile_id: Some(None), monitored: Some(true) },
        )
        .await
        .unwrap();
    assert_eq!((changed.name.as_str(), changed.profile_id, changed.monitored), ("UHD", None, true));
    let unchanged = bed.library.update_version(first.id, VersionChange::default()).await.unwrap();
    assert_eq!(
        (unchanged.name.as_str(), unchanged.profile_id, unchanged.monitored),
        ("1080p", Some(1), true)
    );
    conflict(
        bed.library
            .update_version(first.id, VersionChange { name: Some("uhd".into()), ..Default::default() })
            .await,
        "version with that name",
    );

    let reread = bed.library.get_title(title.id).await.unwrap().title;
    assert_eq!(
        reread.versions.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["1080p", "UHD", "Remux"]
    );
    assert!(reread.updated_at >= title.updated_at);

    // Versions go one at a time, but the last one stays until the title goes.
    bed.library.delete_version(third.id).await.unwrap();
    bed.library.delete_version(first.id).await.unwrap();
    conflict(bed.library.delete_version(second.id).await, "only version");
    assert_eq!(bed.library.get_title(title.id).await.unwrap().title.versions.len(), 1);
    assert!(matches!(bed.library.delete_version(first.id).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn items_are_monitored_separately_in_each_version() {
    let bed = Bed::new().await;
    let hd = bed.root("show", "shows").await;
    let uhd = bed.root("show", "shows-4k").await;
    let detail = bed
        .library
        .add_title(show(
            "Andor",
            "tvdb:393189",
            vec![
                season(1, vec![episode(1, "Kassa"), episode(2, "That Would Be Me")]),
                season(2, vec![episode(1, "One Year Later")]),
            ],
            vec![version("1080p", hd.id), NewVersion { monitored: false, ..version("4K", uhd.id) }],
        ))
        .await
        .unwrap();
    let (hd_v, uhd_v) = (detail.title.versions[0].id, detail.title.versions[1].id);
    assert_eq!(detail.items.len(), 5);
    // Items start in the state of the version they are tracked in.
    assert!(detail.items.iter().all(|i| i.monitored_in == [hd_v]));
    let by = |kind: &str, number: i32, parent: Option<i64>| {
        detail
            .items
            .iter()
            .find(|i| {
                i.kind == kind && i.number == Some(number) && (parent.is_none() || i.parent_id == parent)
            })
            .unwrap()
            .clone()
    };
    let s1 = by("season", 1, None);
    let s2 = by("season", 2, None);
    let s1e1 = by("episode", 1, Some(s1.id));
    let s1e2 = by("episode", 2, Some(s1.id));
    let s2e1 = by("episode", 1, Some(s2.id));
    assert_eq!((s1.parent_id, s1e1.parent_id, s2e1.parent_id), (None, Some(s1.id), Some(s2.id)));

    // A whole season in 4K, one episode dropped from 1080p.
    bed.library.set_items_monitored(uhd_v, &[s1.id], true, true).await.unwrap();
    bed.library.set_items_monitored(hd_v, &[s1e2.id], false, false).await.unwrap();
    let after = bed.library.get_title(detail.title.id).await.unwrap();
    let state = |id: i64| after.items.iter().find(|i| i.id == id).unwrap().monitored_in.clone();
    assert_eq!(state(s1.id), [hd_v, uhd_v]);
    assert_eq!(state(s1e1.id), [hd_v, uhd_v]);
    assert_eq!(state(s1e2.id), [uhd_v]);
    assert_eq!(state(s2.id), [hd_v]);
    assert_eq!(state(s2e1.id), [hd_v]);

    // Without descendants only the item itself changes.
    bed.library.set_items_monitored(hd_v, &[s2.id], false, false).await.unwrap();
    let after = bed.library.get_title(detail.title.id).await.unwrap();
    let state = |id: i64| after.items.iter().find(|i| i.id == id).unwrap().monitored_in.clone();
    assert!(state(s2.id).is_empty());
    assert_eq!(state(s2e1.id), [hd_v]);

    // New items follow each version's own state; a new version starts every item in its state.
    let new_ids =
        bed.library.add_items(detail.title.id, Some(s2.id), vec![episode(2, "Sagrona Teema")]).await.unwrap();
    let remux = bed.library.add_version(detail.title.id, version("Remux", hd.id)).await.unwrap();
    let after = bed.library.get_title(detail.title.id).await.unwrap();
    let state = |id: i64| after.items.iter().find(|i| i.id == id).unwrap().monitored_in.clone();
    assert_eq!(state(new_ids[0]), [hd_v, remux.id]);
    assert_eq!(state(s1e2.id), [uhd_v, remux.id]);
    assert_eq!(after.items.len(), 6);

    // Items of another title cannot be reached through this one's version.
    let other = bed
        .library
        .add_title(show("Other", "tvdb:1", vec![season(1, vec![])], vec![version("1080p", hd.id)]))
        .await
        .unwrap();
    invalid(
        bed.library.set_items_monitored(hd_v, &[other.items[0].id], true, false).await,
        "does not belong",
    );
    invalid(
        bed.library.add_items(detail.title.id, Some(other.items[0].id), vec![episode(1, "x")]).await,
        "does not belong",
    );

    // Removing a version removes its states and nothing else.
    bed.library.delete_version(uhd_v).await.unwrap();
    let after = bed.library.get_title(detail.title.id).await.unwrap();
    assert!(after.items.iter().all(|i| !i.monitored_in.contains(&uhd_v)));
    assert_eq!(after.items.len(), 6);
}

#[tokio::test]
async fn what_does_not_fit_a_media_type_is_refused_and_leaves_nothing_behind() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;

    let mut unknown = film("X", 2000, "x:1", vec![version("1080p", films.id)]);
    unknown.media_type = "book".into();
    invalid(bed.library.add_title(unknown).await, "known types: film, show");
    invalid(
        bed.library.add_title(film("  ", 2000, "x:1", vec![version("1080p", films.id)])).await,
        "needs a name",
    );
    invalid(
        bed.library.add_title(film("X", 2000, " ", vec![version("1080p", films.id)])).await,
        "metadata source",
    );
    invalid(bed.library.add_title(film("X", 2000, "x:1", vec![])).await, "at least one version");
    invalid(
        bed.library.add_title(film("X", 2000, "x:1", vec![version("1080p", shows.id)])).await,
        "belongs to show",
    );
    invalid(
        bed.library.add_title(film("X", 2000, "x:1", vec![version("1080p", 9999)])).await,
        "does not exist",
    );
    invalid(
        bed.library.add_title(film("X", 2000, "x:1", vec![version(" ", films.id)])).await,
        "needs a name",
    );
    invalid(
        bed.library
            .add_title(film(
                "X",
                2000,
                "x:1",
                vec![NewVersion { folder: Some("../elsewhere".into()), ..version("1080p", films.id) }],
            ))
            .await,
        "single folder",
    );
    // Films have nothing below the title; shows have seasons, then episodes, and no further.
    let mut with_items = film("X", 2000, "x:1", vec![version("1080p", films.id)]);
    with_items.items = vec![season(1, vec![])];
    invalid(bed.library.add_title(with_items).await, "no items below the title");
    invalid(
        bed.library
            .add_title(show("S", "s:1", vec![episode(1, "x")], vec![version("1080p", shows.id)]))
            .await,
        "expected a season",
    );
    let mut deep = episode(1, "x");
    deep.children = vec![episode(2, "y")];
    invalid(
        bed.library
            .add_title(show("S", "s:1", vec![season(1, vec![deep])], vec![version("1080p", shows.id)]))
            .await,
        "no items below a episode",
    );
    let nameless = NewItem { name: " ".into(), number: None, ..season(1, vec![]) };
    invalid(
        bed.library.add_title(show("S", "s:1", vec![nameless], vec![version("1080p", shows.id)])).await,
        "name or a number",
    );

    // A failure part of the way through (the second version is wrong) stores nothing at all.
    invalid(
        bed.library
            .add_title(show(
                "S",
                "s:1",
                vec![season(1, vec![episode(1, "a")])],
                vec![version("1080p", shows.id), version("4K", 9999)],
            ))
            .await,
        "does not exist",
    );
    // So does a tag that does not exist, which is only found out after everything else is written.
    let mut tagged = film("X", 2000, "x:1", vec![version("1080p", films.id)]);
    tagged.tags = vec![9999];
    invalid(bed.library.add_title(tagged).await, "tag 9999 does not exist");
    assert_eq!(
        bed.library.counts().await.unwrap().into_iter().collect::<Vec<_>>(),
        [("film".to_string(), 0), ("show".to_string(), 0)]
    );
    assert!(bed.library.version_paths().await.unwrap().is_empty());

    // The same title cannot be added twice to one library, but two media types may share an id.
    bed.library.add_title(film("Heat", 1995, "tmdb:949", vec![version("1080p", films.id)])).await.unwrap();
    conflict(
        bed.library.add_title(film("Heat again", 1995, "tmdb:949", vec![version("1080p", films.id)])).await,
        "already in the films library",
    );
    bed.library.add_title(show("Heat", "tmdb:949", vec![], vec![version("1080p", shows.id)])).await.unwrap();
    assert!(matches!(bed.library.get_title(9999).await, Err(Error::NotFound(_))));
    assert!(matches!(bed.library.add_version(9999, version("x", films.id)).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn titles_are_listed_in_pages_sorted_and_searched_per_media_type() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let anime = bed.tags.create("anime").await.unwrap();
    for (i, (name, year)) in [
        ("The Matrix", 1999),
        ("Alien", 1979),
        ("A Quiet Place", 2018),
        ("Zodiac", 2007),
        ("100% Wolf", 2020),
        ("Under_score", 2001),
    ]
    .into_iter()
    .enumerate()
    {
        let mut new = film(name, year, &format!("tmdb:{i}"), vec![version("1080p", films.id)]);
        if name == "Alien" {
            new.tags = vec![anime.id];
        }
        bed.library.add_title(new).await.unwrap();
    }
    bed.library
        .add_title(show("Alien Nation", "tvdb:1", vec![], vec![version("1080p", shows.id)]))
        .await
        .unwrap();

    let names = |page: &mediarr_core::media::library::Page<mediarr_core::media::library::Title>| {
        page.records.iter().map(|t| t.name.clone()).collect::<Vec<_>>()
    };
    let all = bed.library.list("film", &ListQuery::default()).await.unwrap();
    assert_eq!((all.total, all.page, all.page_size), (6, 1, 50));
    // Sorted without the leading article, and only this media type.
    assert_eq!(names(&all), ["100% Wolf", "Alien", "The Matrix", "A Quiet Place", "Under_score", "Zodiac"]);
    assert_eq!(all.records[1].tags, [anime.id]);
    assert!(all.records.iter().all(|t| t.versions.len() == 1 && t.media_type == "film"));

    let second =
        bed.library.list("film", &ListQuery { page: 2, page_size: 4, ..Default::default() }).await.unwrap();
    assert_eq!((second.total, names(&second)), (6, vec!["Under_score".to_string(), "Zodiac".to_string()]));
    let beyond =
        bed.library.list("film", &ListQuery { page: 9, page_size: 4, ..Default::default() }).await.unwrap();
    assert_eq!((beyond.total, beyond.records.len()), (6, 0));
    // Out-of-range paging is brought into range instead of failing.
    let clamped =
        bed.library.list("film", &ListQuery { page: 0, page_size: 0, ..Default::default() }).await.unwrap();
    assert_eq!((clamped.page, clamped.page_size, clamped.records.len()), (1, 1, 1));

    let by_year = bed
        .library
        .list("film", &ListQuery { sort_by: SortBy::Year, descending: true, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(names(&by_year)[..3], ["100% Wolf", "A Quiet Place", "Zodiac"]);
    let by_added =
        bed.library.list("film", &ListQuery { sort_by: SortBy::Added, ..Default::default() }).await.unwrap();
    assert_eq!(names(&by_added)[0], "The Matrix");

    let search = |text: &str| ListQuery { search: Some(text.into()), ..Default::default() };
    assert_eq!(names(&bed.library.list("film", &search("ALI")).await.unwrap()), ["Alien"]);
    assert_eq!(names(&bed.library.list("show", &search("ali")).await.unwrap()), ["Alien Nation"]);
    // A title is found by its name as it is written, the article it is not sorted by included.
    assert_eq!(names(&bed.library.list("film", &search("the matrix")).await.unwrap()), ["The Matrix"]);
    assert_eq!(names(&bed.library.list("film", &search("THE MAT")).await.unwrap()), ["The Matrix"]);
    assert_eq!(names(&bed.library.list("film", &search("e matrix")).await.unwrap()), ["The Matrix"]);
    assert_eq!(names(&bed.library.list("film", &search("A Quiet Place")).await.unwrap()), ["A Quiet Place"]);
    assert_eq!(names(&bed.library.list("film", &search("matrix")).await.unwrap()), ["The Matrix"]);
    assert_eq!(bed.library.list("film", &search("the alien")).await.unwrap().total, 0);
    // The characters a pattern would treat specially are searched for as themselves.
    assert_eq!(names(&bed.library.list("film", &search("%")).await.unwrap()), ["100% Wolf"]);
    assert_eq!(names(&bed.library.list("film", &search("_")).await.unwrap()), ["Under_score"]);
    assert_eq!(bed.library.list("film", &search("   ")).await.unwrap().total, 6);
    assert_eq!(bed.library.list("film", &search("nothing like this")).await.unwrap().total, 0);
    invalid(bed.library.list("book", &ListQuery::default()).await, "unknown media type");

    assert_eq!(
        bed.library.counts().await.unwrap().into_iter().collect::<Vec<_>>(),
        [("film".to_string(), 6), ("show".to_string(), 1)]
    );
}

#[tokio::test]
async fn deleting_a_title_takes_its_items_versions_and_tag_links_with_it() {
    let bed = Bed::new().await;
    let shows = bed.root("show", "shows").await;
    let keep = bed.tags.create("keep").await.unwrap();
    let mut new =
        show("Andor", "tvdb:1", vec![season(1, vec![episode(1, "Kassa")])], vec![version("1080p", shows.id)]);
    new.tags = vec![keep.id];
    let mut sub = bed.events.subscribe();
    let added = bed.library.add_title(new).await.unwrap();
    let created = next_title_event(&mut sub).await;
    assert_eq!((created.action, created.id), (Action::Created, Some(added.title.id)));
    assert_eq!(
        (&created.body["name"], &created.body["tags"]),
        (&serde_json::json!("Andor"), &serde_json::json!([keep.id]))
    );
    assert_eq!(bed.tags.detail(keep.id).await.unwrap().usage_count, 1);

    bed.library.set_tags(added.title.id, &[]).await.unwrap();
    let updated = next_title_event(&mut sub).await;
    assert_eq!((updated.action, &updated.body["tags"]), (Action::Updated, &serde_json::json!([])));
    bed.library.set_tags(added.title.id, &[keep.id]).await.unwrap();
    invalid(bed.library.set_tags(added.title.id, &[9999]).await, "9999");

    bed.library.delete_title(added.title.id).await.unwrap();
    assert!(matches!(bed.library.get_title(added.title.id).await, Err(Error::NotFound(_))));
    assert!(matches!(bed.library.delete_title(added.title.id).await, Err(Error::NotFound(_))));
    assert!(bed.library.version_paths().await.unwrap().is_empty());
    assert_eq!(
        bed.tags.detail(keep.id).await.unwrap().usage_count,
        0,
        "the tag still points at the deleted title"
    );
    // The tag itself is untouched, and the same title can be added again.
    assert_eq!(bed.tags.get(keep.id).await.unwrap().label, "keep");
    bed.library.add_title(show("Andor", "tvdb:1", vec![], vec![version("1080p", shows.id)])).await.unwrap();
    // Nothing was created on disk by any of this: tracking a version does not make its folder.
    assert_eq!(std::fs::read_dir(&shows.path).unwrap().count(), 0);
}

#[tokio::test]
async fn root_folders_must_be_usable_directories_outside_the_data_directory() {
    let bed = Bed::new().await;
    let films = bed.folder("films");
    let add = |media_type: &str, path: String| {
        bed.roots.add(NewRootFolder { media_type: media_type.into(), path, name: None })
    };

    invalid(add("book", text(&films)).await, "unknown media type");
    invalid(add("film", "films".into()).await, "not an absolute path");
    invalid(add("film", format!("{}/../films", text(&films))).await, "..");
    invalid(add("film", "/".into()).await, "root of a filesystem");
    invalid(add("film", "/usr/bin".into()).await, "is the system folder /usr/bin");
    invalid(add("film", "/usr".into()).await, "contains the system folder");
    invalid(add("film", text(&bed.base().join("missing"))).await, "cannot be used");
    std::fs::write(bed.base().join("a-file"), b"x").unwrap();
    invalid(add("film", text(&bed.base().join("a-file"))).await, "not a directory");
    // Neither inside the data directory nor around it.
    std::fs::create_dir_all(bed.fs.app_data().join("library")).unwrap();
    invalid(
        add("film", text(&bed.fs.app_data().join("library"))).await,
        "overlaps the application data directory",
    );
    invalid(add("film", text(&bed.base())).await, "overlaps the application data directory");

    let mut sub = bed.events.subscribe();
    let added = bed
        .roots
        .add(NewRootFolder {
            media_type: "film".into(),
            path: format!("{}//./", text(&films)),
            name: Some(" Main ".into()),
        })
        .await
        .unwrap();
    assert_eq!(
        (added.path.as_str(), added.name.as_str(), added.media_type.as_str()),
        (text(&films).as_str(), "Main", "film")
    );
    assert!(added.accessible);
    assert!(added.free_space.unwrap() > 0 && added.total_space.unwrap() >= added.free_space.unwrap());
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "rootFolder" && e.action == Action::Created && e.id == Some(added.id))
    );
    // The write test left nothing behind.
    assert_eq!(std::fs::read_dir(&films).unwrap().count(), 0);
    // One folder, one root folder, whatever the media type or spelling.
    conflict(add("film", text(&films)).await, "already a root folder");
    conflict(add("show", format!("{}/", text(&films))).await, "already a root folder");

    let unnamed = bed.root("show", "shows").await;
    assert_eq!(unnamed.name, "shows");
    assert_eq!(
        bed.roots.list(None).await.unwrap().iter().map(|r| r.id).collect::<Vec<_>>(),
        [added.id, unnamed.id]
    );
    assert_eq!(
        bed.roots.list(Some("show")).await.unwrap().iter().map(|r| r.id).collect::<Vec<_>>(),
        [unnamed.id]
    );
    invalid(bed.roots.list(Some("book")).await, "unknown media type");

    // A root folder that has gone away is reported, not hidden.
    std::fs::remove_dir(&unnamed.path).unwrap();
    let gone = bed.roots.get(unnamed.id).await.unwrap();
    assert!(!gone.accessible);
    assert_eq!((gone.free_space, gone.total_space), (None, None));

    // Removing a root folder is a configuration change only.
    std::fs::create_dir(films.join("Heat (1995)")).unwrap();
    std::fs::write(films.join("Heat (1995)").join("heat.mkv"), b"video").unwrap();
    bed.roots.delete(added.id).await.unwrap();
    assert!(
        matches!(sub.try_recv(), Some(Received::Event(e)) if e.resource == "rootFolder" && e.action == Action::Created)
    );
    assert!(
        matches!(sub.try_recv(), Some(Received::Event(e)) if e.resource == "rootFolder" && e.action == Action::Deleted && e.id == Some(added.id))
    );
    assert_eq!(std::fs::read(films.join("Heat (1995)").join("heat.mkv")).unwrap(), b"video");
    assert!(matches!(bed.roots.get(added.id).await, Err(Error::NotFound(_))));
    assert!(matches!(bed.roots.delete(added.id).await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn folders_no_version_uses_are_reported_as_unmapped() {
    let bed = Bed::new().await;
    let root = bed.root("film", "films").await;
    let path = std::path::PathBuf::from(&root.path);
    for name in
        ["Heat (1995)", "alien (1979)", "Zodiac (2007)", "lost+found", "@eaDir", "$RECYCLE.BIN", "Collection"]
    {
        std::fs::create_dir(path.join(name)).unwrap();
    }
    std::fs::create_dir(path.join("Collection").join("Ronin (1998)")).unwrap();
    std::fs::write(path.join("stray-file.mkv"), b"x").unwrap();

    bed.library.add_title(film("Heat", 1995, "tmdb:949", vec![version("1080p", root.id)])).await.unwrap();
    // A version below a folder keeps that folder mapped too.
    bed.library
        .add_title(film(
            "Ronin",
            1998,
            "tmdb:8195",
            vec![NewVersion { folder: Some("Ronin (1998)".into()), ..version("1080p", root.id) }],
        ))
        .await
        .unwrap();

    let described = bed.roots.get(root.id).await.unwrap();
    let names: Vec<&str> = described.unmapped_folders.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["alien (1979)", "Collection", "Zodiac (2007)"]);
    assert_eq!(described.unmapped_folders[0].path, format!("{}/alien (1979)", root.path));
    // The plain list does not walk the folders.
    assert!(bed.roots.list(None).await.unwrap()[0].unmapped_folders.is_empty());
}

#[tokio::test]
async fn free_space_is_reported_once_per_filesystem() {
    // In safe mode, so that a folder outside the bed can be a root folder without anything
    // being written into it.
    let bed = Bed::with(true).await;
    let films = bed.root("film", "films").await;
    bed.root("show", "shows").await;
    // The build's own temporary folder, which may lie on another filesystem than the bed.
    let elsewhere =
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("space-{}", std::process::id()));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = elsewhere.canonicalize().unwrap();
    let far = bed
        .roots
        .add(NewRootFolder { media_type: "film".into(), path: text(&elsewhere), name: Some("Far".into()) })
        .await
        .unwrap();
    let space = bed.roots.disk_space().await.unwrap();
    use std::os::unix::fs::MetadataExt;
    let device = |path: &str| std::fs::metadata(path).unwrap().dev();
    let far_apart = device(&films.path) != device(&far.path);
    std::fs::remove_dir(&elsewhere).unwrap();

    // The data directory and both bed folders are on one filesystem: one entry stands for
    // all three, the data directory's. The far folder has an entry of its own exactly when
    // it is on another filesystem.
    let labels: Vec<&str> = space.iter().map(|s| s.label.as_str()).collect();
    if far_apart {
        assert_eq!(labels, ["Application data", "Far"]);
        assert_eq!(space[1].path, far.path);
    } else {
        assert_eq!(labels, ["Application data"]);
    }
    assert_eq!(space[0].path, text(bed.fs.app_data()));
    assert!(space.iter().all(|s| s.free_space > 0 && s.total_space >= s.free_space));
}

#[tokio::test]
async fn in_safe_mode_adding_a_root_folder_writes_nothing_into_it() {
    use std::os::unix::fs::PermissionsExt;
    let bed = Bed::with(true).await;
    let films = bed.folder("films");
    // Read-only for everyone: a write test would fail here, and must not be attempted.
    std::fs::set_permissions(&films, std::fs::Permissions::from_mode(0o555)).unwrap();
    let before = std::fs::metadata(&films).unwrap().modified().unwrap();
    let added = bed
        .roots
        .add(NewRootFolder { media_type: "film".into(), path: text(&films), name: None })
        .await
        .unwrap();
    assert!(added.accessible);
    assert_eq!(std::fs::read_dir(&films).unwrap().count(), 0);
    assert_eq!(std::fs::metadata(&films).unwrap().modified().unwrap(), before, "the folder was written to");
    // Tracking titles is bookkeeping and still works.
    bed.library.add_title(film("Heat", 1995, "tmdb:949", vec![version("1080p", added.id)])).await.unwrap();
    assert_eq!(std::fs::read_dir(&films).unwrap().count(), 0);

    // Outside safe mode the same folder is refused, because the write test fails there: the
    // folder really is read-only.
    let normal = Bed::new().await;
    let locked = normal.folder("films");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
    invalid(
        normal.roots.add(NewRootFolder { media_type: "film".into(), path: text(&locked), name: None }).await,
        "is not writable",
    );
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&films, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A root folder is a directory, not a spelling of one: every check is made on where the path
/// leads, so a link, a second spelling or a folder inside another gets past none of them, in
/// safe mode as anywhere else.
#[tokio::test]
async fn a_root_folder_is_compared_as_a_folder_whatever_path_leads_to_it() {
    use std::os::unix::fs::symlink;
    for safe_mode in [false, true] {
        let bed = Bed::with(safe_mode).await;
        let add = |media_type: &str, path: &std::path::Path| {
            bed.roots.add(NewRootFolder { media_type: media_type.into(), path: text(path), name: None })
        };
        let films = bed.folder("films");
        let links = bed.folder("links");

        // A link to the data directory, or to a folder inside it.
        symlink(bed.fs.app_data(), links.join("data")).unwrap();
        invalid(add("film", &links.join("data")).await, "overlaps the application data directory");
        std::fs::create_dir_all(bed.fs.app_data().join("logs")).unwrap();
        symlink(bed.fs.app_data().join("logs"), links.join("logs")).unwrap();
        invalid(add("film", &links.join("logs")).await, "overlaps the application data directory");
        // A link to a system folder, and a system folder itself, also in safe mode where no
        // write test is made.
        symlink("/etc", links.join("etc")).unwrap();
        invalid(add("film", &links.join("etc")).await, "system folder");
        invalid(add("film", std::path::Path::new("/etc")).await, "is the system folder /etc");

        // What is kept is where the path leads.
        symlink(&films, links.join("films")).unwrap();
        let added = add("film", &links.join("films")).await.unwrap();
        assert_eq!(added.path, text(&films));
        // The same folder again through the link, through its own path, or for another media
        // type: one folder, one root folder.
        conflict(add("show", &links.join("films")).await, "is already a root folder");
        conflict(add("show", &films).await, "is already a root folder");
        // Nested either way, of any media type, also through a link.
        std::fs::create_dir(films.join("inner")).unwrap();
        conflict(add("show", &films.join("inner")).await, "is inside the root folder");
        symlink(films.join("inner"), links.join("inner")).unwrap();
        conflict(add("film", &links.join("inner")).await, "is inside the root folder");
        invalid(add("show", &bed.base()).await, "overlaps the application data directory");
        let outer = bed.folder("outer");
        let shows = bed.folder("outer/shows");
        add("show", &shows).await.unwrap();
        conflict(add("film", &outer).await, "contains the root folder");
        assert_eq!(bed.roots.list(None).await.unwrap().len(), 2, "safe mode {safe_mode}");
    }
}

#[tokio::test]
async fn the_folder_the_program_runs_from_cannot_be_a_root_folder() {
    let bed = Bed::new().await;
    let program = bed.folder("opt/mediarr");
    std::fs::create_dir(program.join("web")).unwrap();
    let roots = mediarr_core::root_folders::RootFolders::new(
        bed.db.db().clone(),
        bed.fs.clone(),
        bed.events.clone(),
        common::registry(),
        bed.library.clone(),
    )
    .with_program_dir(&program);
    let add = |path: std::path::PathBuf| {
        roots.add(NewRootFolder { media_type: "film".into(), path: text(&path), name: None })
    };
    let mut checked = 0;
    for (path, how) in [
        (program.clone(), "is the folder Mediarr itself runs from"),
        (program.join("web"), "is inside the folder Mediarr itself runs from"),
        (bed.base().join("opt"), "contains the folder Mediarr itself runs from"),
    ] {
        invalid(add(path).await, how);
        checked += 1;
    }
    assert_eq!(checked, 3);
    // Beside it is fine.
    add(bed.folder("opt/films")).await.unwrap();
}

#[tokio::test]
async fn names_and_paths_too_long_or_with_control_characters_are_refused_on_every_engine() {
    let bed = Bed::new().await;
    let films = bed.folder("films");
    let named = |name: String| {
        bed.roots.add(NewRootFolder { media_type: "film".into(), path: text(&films), name: Some(name) })
    };
    invalid(named("n".repeat(191)).await, "at most 190 characters");
    invalid(named("Fi\0lms".into()).await, "control characters");
    invalid(named("Fi\nlms".into()).await, "control characters");
    // A path that exists but is longer than can be stored.
    let mut deep = bed.base();
    while text(&deep).chars().count() <= 1000 {
        deep = deep.join("d".repeat(200));
    }
    std::fs::create_dir_all(&deep).unwrap();
    invalid(
        bed.roots.add(NewRootFolder { media_type: "film".into(), path: text(&deep), name: None }).await,
        "at most 1000 characters",
    );
    assert!(bed.roots.list(None).await.unwrap().is_empty());
    // The longest name that is allowed is stored, in its composed form.
    let added = named(format!("{}e\u{301}", "n".repeat(189))).await.unwrap();
    assert_eq!(added.name, format!("{}\u{e9}", "n".repeat(189)));
}

/// Deleting a root folder changes what the versions under it show, and so does adding it again:
/// both are announced for titles as well.
#[tokio::test]
async fn versions_that_lose_or_regain_their_root_folder_are_announced() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let heat = bed
        .library
        .add_title(film("Heat", 1995, "tmdb:949", vec![version("1080p", films.id)]))
        .await
        .unwrap();
    let version_of =
        |detail: &mediarr_core::media::library::TitleDetail| detail.title.versions[0].root_folder_id;
    assert_eq!(version_of(&heat), Some(films.id));

    let mut sub = bed.events.subscribe();
    bed.roots.delete(films.id).await.unwrap();
    let mut seen = Vec::new();
    while let Some(Received::Event(e)) = sub.try_recv() {
        seen.push((e.resource.clone(), e.action));
    }
    assert_eq!(seen, [("rootFolder".to_string(), Action::Deleted), ("title".to_string(), Action::Sync)]);
    assert_eq!(version_of(&bed.library.get_title(heat.title.id).await.unwrap()), None);

    // A root folder nothing lived in goes without a word about titles.
    bed.roots.delete(shows.id).await.unwrap();
    assert!(matches!(sub.try_recv(), Some(Received::Event(e)) if e.resource == "rootFolder"));
    assert_eq!(sub.try_recv(), None);

    // The same folder added again, for the same media type, is the versions' root folder again.
    let again = bed
        .roots
        .add(NewRootFolder { media_type: "film".into(), path: films.path.clone(), name: None })
        .await
        .unwrap();
    assert_eq!(version_of(&bed.library.get_title(heat.title.id).await.unwrap()), Some(again.id));
    let mut seen = Vec::new();
    while let Some(Received::Event(e)) = sub.try_recv() {
        seen.push((e.resource.clone(), e.action));
    }
    assert_eq!(seen, [("rootFolder".to_string(), Action::Created), ("title".to_string(), Action::Sync)]);
    // A folder of another media type takes nothing that is not its own.
    bed.roots.delete(again.id).await.unwrap();
    let as_shows = bed
        .roots
        .add(NewRootFolder { media_type: "show".into(), path: films.path.clone(), name: None })
        .await
        .unwrap();
    assert_ne!(version_of(&bed.library.get_title(heat.title.id).await.unwrap()), Some(as_shows.id));
}

/// A title kept on another disk is often a link in the root folder; it is found like any
/// folder. A link that leads to another root folder is that root folder, not a title.
#[tokio::test]
async fn links_to_directories_are_discovered_and_other_root_folders_are_not() {
    use std::os::unix::fs::symlink;
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let elsewhere = bed.folder("other-disk/Ronin (1998)");
    let path = std::path::PathBuf::from(&films.path);
    std::fs::create_dir(path.join("Heat (1995)")).unwrap();
    symlink(&elsewhere, path.join("Ronin (1998)")).unwrap();
    symlink(&shows.path, path.join("shows")).unwrap();
    std::fs::write(bed.base().join("a-file"), b"x").unwrap();
    symlink(bed.base().join("a-file"), path.join("not-a-folder")).unwrap();
    symlink(bed.base().join("missing"), path.join("dangling")).unwrap();

    let described = bed.roots.get(films.id).await.unwrap();
    let names: Vec<&str> = described.unmapped_folders.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Heat (1995)", "Ronin (1998)"]);
}

/// Looking for unmapped folders makes one comparison per folder and a few per version, never
/// one per folder and version: with 3000 folders and 600 versions over two root folders that
/// is some thousands, where comparing each with each would be millions.
#[tokio::test]
async fn unmapped_folders_of_every_root_folder_are_found_in_work_that_grows_linearly() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let (film_dir, show_dir) = (std::path::PathBuf::from(&films.path), std::path::PathBuf::from(&shows.path));
    for n in 0..1500 {
        std::fs::create_dir(film_dir.join(format!("Film {n:04}"))).unwrap();
        std::fs::create_dir(show_dir.join(format!("Show {n:04}"))).unwrap();
    }
    for n in 0..300 {
        let mut new =
            film(&format!("Film {n:04}"), 2000, &format!("tmdb:{n}"), vec![version("1080p", films.id)]);
        new.year = None;
        bed.library.add_title(new).await.unwrap();
        let mut new =
            show(&format!("Show {n:04}"), &format!("tvdb:{n}"), vec![], vec![version("1080p", shows.id)]);
        new.year = None;
        bed.library.add_title(new).await.unwrap();
    }
    let paths = bed.library.version_paths().await.unwrap();
    assert_eq!(paths.len(), 600);

    let before = bed.roots.discovery_work();
    // One call for all root folders.
    let listed = bed.roots.list_with(None, true).await.unwrap();
    let work = bed.roots.discovery_work() - before;
    let unmapped: Vec<usize> = listed.iter().map(|r| r.unmapped_folders.len()).collect();
    assert_eq!(unmapped, [1200, 1200]);
    assert_eq!(listed[0].unmapped_folders[0].name, "Film 0300");
    // Every folder is looked at once; every version's path is walked up two steps, from its
    // own folder to its root folder.
    assert_eq!(work, 3000 + 2 * 600);
    // Without asking for them, nothing is walked.
    let plain = bed.roots.list(None).await.unwrap();
    assert!(plain.iter().all(|r| r.unmapped_folders.is_empty()));
    assert_eq!(bed.roots.discovery_work() - before, work);
}

/// Root folders are listed in one order on every engine: by their path read as text, without
/// regard to case or to how an accented letter was typed, never in the byte order of one
/// database or the collation of another.
#[tokio::test]
async fn root_folders_are_listed_in_the_same_order_on_every_engine() {
    let bed = Bed::new().await;
    let base = bed.folder("order");
    // Decomposed on purpose: the same folder name typed the other way sorts the same.
    for name in ["ab", "a-c", "b", "10", "9", "a-b-c", "abc", "E\u{301}te\u{301}", "Zz", "e"] {
        let path = base.join(name);
        std::fs::create_dir(&path).unwrap();
        bed.roots
            .add(NewRootFolder { media_type: "film".into(), path: text(&path), name: None })
            .await
            .unwrap();
    }
    let listed: Vec<String> = bed
        .roots
        .list(None)
        .await
        .unwrap()
        .into_iter()
        .map(|root| root.path.rsplit('/').next().unwrap().to_string())
        .collect();
    // Read without case and composed, the accented name begins with a letter after `z`.
    assert_eq!(listed, ["10", "9", "a-b-c", "a-c", "ab", "abc", "b", "e", "Zz", "E\u{301}te\u{301}"]);
}
