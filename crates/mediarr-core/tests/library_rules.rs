//! Rules of the library that hold however requests interleave, and the keys that identify,
//! order and find titles and items, on the database under test.
//!
//! Each concurrent test runs the same pair of requests forty times on a runtime with several
//! threads, so that the two requests really meet; a rule that holds only when they do not
//! fails here.
#![allow(clippy::disallowed_methods)] // Tests lay out library folders directly.

mod common;

use std::sync::Arc;

use common::{Bed, episode, film, season, show, text, version};
use mediarr_core::Error;
use mediarr_core::entity::{item, tag_link, title, title_version, version_item};
use mediarr_core::events::EventBus;
use mediarr_core::media::library::{Library, ListQuery, NewItem, NewTitle, NewVersion, Page, Title};
use mediarr_core::media::{ItemKind, MediaModule, MediaRegistry, MediaTypeDescriptor, SortKey};
use mediarr_core::migrations;
use mediarr_core::root_folders::{NewRootFolder, RootFolders};
use mediarr_core::tags::Tags;
use mediarr_db::MigrationSet;
use mediarr_db::sea_orm::sea_query::{Alias, Query};
use mediarr_db::sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
};

const ROUNDS: usize = 40;

fn names(page: &Page<Title>) -> Vec<String> {
    page.records.iter().map(|t| t.name.clone()).collect()
}

fn is_conflict<T>(result: &Result<T, Error>) -> bool {
    matches!(result, Err(Error::Conflict(_)))
}

async fn versions_of(bed: &Bed, title_id: i64) -> u64 {
    title_version::Entity::find()
        .filter(title_version::Column::TitleId.eq(title_id))
        .count(bed.db.conn())
        .await
        .unwrap()
}

/// "The last version of a title cannot be removed", also when the removals of its two
/// versions arrive together: one of them is refused, and one version is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_removals_at_once_leave_a_title_its_last_version() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    for round in 0..ROUNDS {
        let title = bed
            .library
            .add_title(film(
                &format!("Race {round}"),
                2000,
                &format!("r:{round}"),
                vec![version("HD", films.id), version("4K", films.id)],
            ))
            .await
            .unwrap();
        let (a, b) = (title.title.versions[0].id, title.title.versions[1].id);
        let (la, lb) = (bed.library.clone(), bed.library.clone());
        let (ra, rb) = tokio::join!(
            tokio::spawn(async move { la.delete_version(a).await }),
            tokio::spawn(async move { lb.delete_version(b).await })
        );
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        assert_eq!(versions_of(&bed, title.title.id).await, 1, "round {round}: {ra:?} {rb:?}");
        assert!(ra.is_ok() != rb.is_ok(), "round {round}: one removal goes through: {ra:?} {rb:?}");
        assert!(
            is_conflict(&ra) || is_conflict(&rb),
            "round {round}: the other is a conflict: {ra:?} {rb:?}"
        );
    }
}

/// "Every item has a state in every version": an item added while a version is being added is
/// tracked in that version too, and monitoring it there afterwards takes effect.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn items_and_versions_added_at_once_stay_in_step() {
    let bed = Bed::new().await;
    let shows = bed.root("show", "shows").await;
    for round in 0..ROUNDS {
        let title = bed
            .library
            .add_title(show(
                &format!("Race {round}"),
                &format!("r:{round}"),
                vec![season(1, vec![])],
                vec![version("HD", shows.id)],
            ))
            .await
            .unwrap();
        let (id, season_id, root) = (title.title.id, title.items[0].id, shows.id);
        let (la, lb) = (bed.library.clone(), bed.library.clone());
        let (items, added) = tokio::join!(
            tokio::spawn(async move { la.add_items(id, Some(season_id), vec![episode(1, "new")]).await }),
            tokio::spawn(async move { lb.add_version(id, version("4K", root)).await })
        );
        let (item, added) = (items.unwrap().unwrap()[0], added.unwrap().unwrap());

        let item_ids: Vec<i64> = item::Entity::find()
            .filter(item::Column::TitleId.eq(id))
            .all(bed.db.conn())
            .await
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect();
        let states = version_item::Entity::find()
            .filter(version_item::Column::ItemId.is_in(item_ids.clone()))
            .count(bed.db.conn())
            .await
            .unwrap();
        assert_eq!(states, 2 * item_ids.len() as u64, "round {round}: an item has no state in a version");

        bed.library.set_items_monitored(added.id, &[item], true, false).await.unwrap();
        let after = bed.library.get_title(id).await.unwrap();
        let state = &after.items.iter().find(|x| x.id == item).unwrap().monitored_in;
        assert!(state.contains(&added.id), "round {round}: monitoring answered Ok and changed nothing");
    }
}

/// Version names are unique per title, whatever their case, also when two arrive together.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_versions_of_one_name_added_at_once_are_stored_once() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    for round in 0..ROUNDS {
        let title = bed
            .library
            .add_title(film(
                &format!("Race {round}"),
                2000,
                &format!("r:{round}"),
                vec![version("HD", films.id)],
            ))
            .await
            .unwrap();
        let id = title.title.id;
        let (la, lb) = (bed.library.clone(), bed.library.clone());
        let (one, other) = (
            NewVersion { folder: Some(format!("Race {round} a")), ..version("4K", films.id) },
            NewVersion { folder: Some(format!("Race {round} b")), ..version("4k", films.id) },
        );
        let (ra, rb) = tokio::join!(
            tokio::spawn(async move { la.add_version(id, one).await }),
            tokio::spawn(async move { lb.add_version(id, other).await })
        );
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        assert_eq!(versions_of(&bed, id).await, 2, "round {round}: {ra:?} {rb:?}");
        assert!(
            ra.is_ok() != rb.is_ok() && (is_conflict(&ra) || is_conflict(&rb)),
            "round {round}: {ra:?} {rb:?}"
        );
    }
}

/// An item is in a title once: the same season added by two requests at once is stored once
/// and the other request is told so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_item_added_at_once_is_stored_once() {
    let bed = Bed::new().await;
    let shows = bed.root("show", "shows").await;
    for round in 0..ROUNDS {
        let title = bed
            .library
            .add_title(show(
                &format!("Race {round}"),
                &format!("r:{round}"),
                vec![],
                vec![version("HD", shows.id)],
            ))
            .await
            .unwrap();
        let id = title.title.id;
        let (la, lb) = (bed.library.clone(), bed.library.clone());
        let (ra, rb) = tokio::join!(
            tokio::spawn(async move { la.add_items(id, None, vec![season(2, vec![episode(1, "a")])]).await }),
            tokio::spawn(async move { lb.add_items(id, None, vec![season(2, vec![episode(1, "a")])]).await })
        );
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        let stored =
            item::Entity::find().filter(item::Column::TitleId.eq(id)).count(bed.db.conn()).await.unwrap();
        assert_eq!(stored, 2, "round {round}: {ra:?} {rb:?}");
        assert!(
            ra.is_ok() != rb.is_ok() && (is_conflict(&ra) || is_conflict(&rb)),
            "round {round}: {ra:?} {rb:?}"
        );
    }
}

/// A title is in a library once, by its foreign id in any case: two requests at once with
/// `tmdb:N` and `TMDB:N` store one title.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_same_title_added_at_once_is_stored_once() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    for round in 0..ROUNDS {
        let (la, lb) = (bed.library.clone(), bed.library.clone());
        let lower = film(
            "Race",
            2000,
            &format!("tmdb:{round}"),
            vec![NewVersion { folder: Some(format!("{round} a")), ..version("HD", films.id) }],
        );
        let upper = film(
            "Race",
            2000,
            &format!("TMDB:{round}"),
            vec![NewVersion { folder: Some(format!("{round} b")), ..version("HD", films.id) }],
        );
        let (ra, rb) = tokio::join!(
            tokio::spawn(async move { la.add_title(lower).await }),
            tokio::spawn(async move { lb.add_title(upper).await })
        );
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        assert!(
            ra.is_ok() != rb.is_ok() && (is_conflict(&ra) || is_conflict(&rb)),
            "round {round}: {ra:?} {rb:?}"
        );
    }
    let stored = title::Entity::find().count(bed.db.conn()).await.unwrap();
    assert_eq!(stored, ROUNDS as u64);
}

struct Records;

impl MediaModule for Records {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: "record".into(),
            area: "records".into(),
            label: "Record".into(),
            plural: "Records".into(),
            title_label: "Artist".into(),
            title_plural: "Artists".into(),
            icon: "record".into(),
            icon_path: "M3 3h18v18H3z".into(),
            item_kinds: vec![
                ItemKind::new("album", "Album", "Albums", false),
                ItemKind::new("release", "Release", "Releases", false).exclusive(),
                ItemKind::new("track", "Track", "Tracks", true),
            ],
            default_version_name: "Standard".into(),
            title_fields: Vec::new(),
            version_fields: Vec::new(),
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
            ],
        }
    }
}

fn node(kind: &str, name: &str, number: Option<i32>, children: Vec<NewItem>) -> NewItem {
    NewItem {
        kind: kind.into(),
        number,
        name: name.into(),
        foreign_id: None,
        data: serde_json::Value::Null,
        children,
    }
}

/// A library of records, three levels deep, on the bed's database.
async fn records(bed: &Bed) -> (Library, i64) {
    let registry = MediaRegistry::new(vec![Arc::new(Records)]).unwrap();
    let events = EventBus::default();
    let tags = Tags::new(bed.db.db().clone(), events.clone());
    let library = Library::new(bed.db.db().clone(), events.clone(), tags, registry.clone());
    let roots = RootFolders::new(bed.db.db().clone(), bed.fs.clone(), events, registry, library.clone());
    let root = roots
        .add(NewRootFolder { media_type: "record".into(), path: text(&bed.folder("records")), name: None })
        .await
        .unwrap();
    (library, root.id)
}

/// "One release of an album is the monitored one in each version": two requests at once
/// that each choose another release leave exactly one of them chosen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_release_stays_the_chosen_one_when_two_are_chosen_at_once() {
    let bed = Bed::new().await;
    let (library, root) = records(&bed).await;
    for round in 0..ROUNDS {
        let tracks = || vec![node("track", "One", Some(1), vec![]), node("track", "Two", Some(2), vec![])];
        let added = library
            .add_title(NewTitle {
                media_type: "record".into(),
                foreign_id: format!("mb:{round}"),
                name: format!("Artist {round}"),
                sort_name: None,
                year: None,
                overview: None,
                data: serde_json::Value::Null,
                items: vec![node(
                    "album",
                    "Album",
                    None,
                    vec![node("release", "CD", None, tracks()), node("release", "Vinyl", None, tracks())],
                )],
                versions: vec![version("Standard", root)],
                tags: Vec::new(),
            })
            .await
            .unwrap();
        let version_id = added.title.versions[0].id;
        let release =
            |name: &str| added.items.iter().find(|i| i.kind == "release" && i.name == name).unwrap().id;
        let (cd, vinyl) = (release("CD"), release("Vinyl"));
        // On adding, one release is chosen already.
        let chosen = |detail: &mediarr_core::media::library::TitleDetail| {
            detail
                .items
                .iter()
                .filter(|i| i.kind == "release" && i.monitored_in.contains(&version_id))
                .map(|i| i.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(chosen(&added).len(), 1, "round {round}");

        let (la, lb) = (library.clone(), library.clone());
        let (ra, rb) = tokio::join!(
            tokio::spawn(async move { la.set_items_monitored(version_id, &[cd], true, true).await }),
            tokio::spawn(async move { lb.set_items_monitored(version_id, &[vinyl], true, true).await })
        );
        let (ra, rb) = (ra.unwrap(), rb.unwrap());
        assert!(ra.is_ok() && rb.is_ok(), "round {round}: {ra:?} {rb:?}");
        let after = library.get_title(added.title.id).await.unwrap();
        assert_eq!(chosen(&after).len(), 1, "round {round}: releases chosen at once: {:?}", chosen(&after));
    }
}

/// Every row below a deleted title goes with it: items, their states in each version, the
/// versions, the tags of the title and of its versions; another title keeps all of its own.
#[tokio::test]
async fn deleting_a_title_leaves_no_row_of_it_behind() {
    let bed = Bed::new().await;
    let shows = bed.root("show", "shows").await;
    let tag = bed.tags.create("kept").await.unwrap();
    let mut keep = show("Keep", "k:1", vec![season(1, vec![episode(1, "a")])], vec![version("HD", shows.id)]);
    keep.tags = vec![tag.id];
    let keep = bed.library.add_title(keep).await.unwrap();
    let mut gone = show(
        "Gone",
        "g:1",
        vec![season(1, vec![episode(1, "a"), episode(2, "b")]), season(2, vec![episode(1, "c")])],
        vec![
            NewVersion { tags: vec![tag.id], ..version("HD", shows.id) },
            NewVersion { folder: Some("Gone 4K".into()), ..version("4K", shows.id) },
        ],
    );
    gone.tags = vec![tag.id];
    let gone = bed.library.add_title(gone).await.unwrap();

    let conn = bed.db.conn();
    let counts = || async {
        (
            title::Entity::find().count(conn).await.unwrap(),
            item::Entity::find().count(conn).await.unwrap(),
            title_version::Entity::find().count(conn).await.unwrap(),
            version_item::Entity::find().count(conn).await.unwrap(),
            tag_link::Entity::find().count(conn).await.unwrap(),
        )
    };
    assert_eq!(counts().await, (2, 2 + 5, 1 + 2, 2 + 5 * 2, 1 + 2));
    bed.library.delete_title(gone.title.id).await.unwrap();
    assert_eq!(counts().await, (1, 2, 1, 2, 1));
    let left = tag_link::Entity::find().all(conn).await.unwrap();
    assert_eq!((left[0].resource_kind.as_str(), left[0].resource_id), ("title", keep.title.id));
    assert_eq!(bed.library.get_title(keep.title.id).await.unwrap().items.len(), 2);
}

/// Names are ordered and found the same way on both engines: without case, accents, a
/// leading article or punctuation, the Turkish capital I with a dot like any other I, and in
/// whichever Unicode form a name was typed.
#[tokio::test]
async fn names_are_ordered_and_found_the_same_way_on_every_engine() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let typed = [
        "Zodiac",
        "Élite",
        "eagle",
        "Ame\u{301}lie",
        "The Élite Squad",
        "Über",
        "alien",
        "E.T.",
        "Wall-E",
        "WALL·E 2",
        "Ça",
        "İstanbul",
        "ISTANBUL Nights",
        "A Bug's Life",
        "Straße",
    ];
    for (i, name) in typed.into_iter().enumerate() {
        bed.library
            .add_title(film(name, 2000, &format!("t:{i}"), vec![version("HD", films.id)]))
            .await
            .unwrap();
    }
    let all = bed.library.list("film", &ListQuery::default()).await.unwrap();
    // Upstream's sort title: punctuation removed (E.T. is "et", after "eagle"), one leading
    // article dropped, then compared without case or accents.
    assert_eq!(
        names(&all),
        [
            "alien",
            // Stored in the composed form, whichever form it was typed in.
            "Am\u{e9}lie",
            "A Bug's Life",
            "Ça",
            "eagle",
            "Élite",
            "The Élite Squad",
            "E.T.",
            "İstanbul",
            "ISTANBUL Nights",
            "Straße",
            "Über",
            "Wall-E",
            "WALL·E 2",
            "Zodiac",
        ]
    );
    let descending =
        bed.library.list("film", &ListQuery { descending: true, ..Default::default() }).await.unwrap();
    assert_eq!(names(&descending), names(&all).into_iter().rev().collect::<Vec<_>>());

    let found = |needle: &'static str| {
        let library = bed.library.clone();
        async move {
            let query = ListQuery { search: Some(needle.into()), ..Default::default() };
            names(&library.list("film", &query).await.unwrap())
        }
    };
    let mut checked = 0;
    for (needle, expected) in [
        ("the élite", &["The Élite Squad"][..]),
        ("THE ÉLITE", &["The Élite Squad"]),
        ("the e\u{301}lite", &["The Élite Squad"]),
        ("ÉLITE", &["Élite", "The Élite Squad"]),
        ("elite", &["Élite", "The Élite Squad"]),
        ("amélie", &["Am\u{e9}lie"]),
        ("AMELIE", &["Am\u{e9}lie"]),
        ("über", &["Über"]),
        ("UBER", &["Über"]),
        ("ÇA", &["Ça"]),
        ("istanbul", &["İstanbul", "ISTANBUL Nights"]),
        ("İSTANBUL", &["İstanbul", "ISTANBUL Nights"]),
        ("i\u{307}stanbul", &["İstanbul", "ISTANBUL Nights"]),
        ("ıstanbul", &["İstanbul", "ISTANBUL Nights"]),
        ("wall-e", &["Wall-E", "WALL·E 2"]),
        ("wall·e 2", &["WALL·E 2"]),
        ("strasse", &["Straße"]),
        ("STRASSE", &["Straße"]),
        ("e.t", &["E.T."]),
        ("bugs life", &["A Bug's Life"]),
    ] {
        assert_eq!(found(needle).await, expected, "search for {needle:?}");
        checked += 1;
    }
    assert_eq!(checked, 20);
}

/// A title without a year has one place on both engines: first in ascending order, last in
/// descending order, as upstream orders a year of 0.
#[tokio::test]
async fn titles_without_a_year_have_the_same_place_on_every_engine() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    for (i, (name, year)) in
        [("Old", Some(1950)), ("Unknown", None), ("New", Some(2020)), ("Also unknown", None)]
            .into_iter()
            .enumerate()
    {
        let mut new = film(name, 0, &format!("t:{i}"), vec![version("HD", films.id)]);
        new.year = year;
        bed.library.add_title(new).await.unwrap();
    }
    let by_year = |descending| ListQuery { sort_by: "year".into(), descending, ..Default::default() };
    // Equal years are ordered by name, in either direction.
    assert_eq!(
        names(&bed.library.list("film", &by_year(false)).await.unwrap()),
        ["Also unknown", "Unknown", "Old", "New"]
    );
    assert_eq!(
        names(&bed.library.list("film", &by_year(true)).await.unwrap()),
        ["New", "Old", "Also unknown", "Unknown"]
    );
}

/// Text too long for its column, or with characters no name holds, is refused as invalid on
/// both engines, and nothing is stored.
#[tokio::test]
async fn text_that_does_not_fit_is_refused_alike_on_every_engine() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let fine = || film("Fine", 2000, "t:1", vec![version("HD", films.id)]);
    let item = |change: fn(&mut NewItem)| {
        let mut new = season(1, vec![]);
        change(&mut new);
        show("Show", "s:1", vec![new], vec![version("HD", shows.id)])
    };
    let mut refused = 0;
    for (what, new) in [
        ("a name of 501 characters", NewTitle { name: "x".repeat(501), ..fine() }),
        ("a sort name of 501 characters", NewTitle { sort_name: Some("s".repeat(501)), ..fine() }),
        ("a foreign id of 191 characters", NewTitle { foreign_id: "f".repeat(191), ..fine() }),
        ("a name with NUL", NewTitle { name: "Nul\0Name".into(), ..fine() }),
        ("a name with a line break", NewTitle { name: "Two\nLines".into(), ..fine() }),
        ("a name with an escape", NewTitle { name: "Esc\u{1b}[31m".into(), ..fine() }),
        ("an overview of 20 001 characters", NewTitle { overview: Some("o".repeat(20_001)), ..fine() }),
        ("an overview with NUL", NewTitle { overview: Some("a\0b".into()), ..fine() }),
        ("an item name of 501 characters", item(|i| i.name = "n".repeat(501))),
        ("an item foreign id of 191 characters", item(|i| i.foreign_id = Some("f".repeat(191)))),
        ("an item name with NUL", item(|i| i.name = "a\0b".into())),
        (
            "a version name of 101 characters",
            NewTitle { versions: vec![version(&"v".repeat(101), films.id)], ..fine() },
        ),
        (
            "a version folder with NUL",
            NewTitle {
                versions: vec![NewVersion { folder: Some("a\0b".into()), ..version("HD", films.id) }],
                ..fine()
            },
        ),
    ] {
        let result = bed.library.add_title(new).await;
        assert!(
            matches!(result, Err(Error::Invalid(_))),
            "{what}: expected a refusal as invalid, got {result:?}"
        );
        refused += 1;
    }
    assert_eq!(refused, 13);
    assert_eq!(title::Entity::find().count(bed.db.conn()).await.unwrap(), 0);
    // Overviews keep their line breaks and tabs, and a name at its limit is stored whole.
    let kept = bed
        .library
        .add_title(NewTitle { name: "é".repeat(500), overview: Some("one\n\ttwo".into()), ..fine() })
        .await
        .unwrap();
    assert_eq!((kept.title.name.chars().count(), kept.title.overview.as_deref()), (500, Some("one\n\ttwo")));
}

/// A page past every list is refused as invalid, and up to it an empty page, never a crash
/// or a wrong page.
#[tokio::test]
async fn page_numbers_beyond_any_list_are_answered_not_crashed_on() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    bed.library.add_title(film("Only", 2000, "t:1", vec![version("HD", films.id)])).await.unwrap();
    let max = mediarr_core::paging::MAX_PAGE;
    for (page, page_size) in [(max, 1000), (max, 1), (max, u64::MAX), (2, u64::MAX), (max / 2, 1000)] {
        let page =
            bed.library.list("film", &ListQuery { page, page_size, ..Default::default() }).await.unwrap();
        assert_eq!((page.total, page.records.len()), (1, 0), "page {}", page.page);
    }
    for page in [max + 1, u64::MAX, i64::MAX as u64, (i64::MAX as u64) + 1] {
        let library = bed.library.clone();
        let outcome = tokio::spawn(async move {
            library.list("film", &ListQuery { page, page_size: 1000, ..Default::default() }).await
        })
        .await
        .expect("listing does not panic");
        assert!(matches!(outcome, Err(Error::Invalid(_))), "page {page}: {outcome:?}");
    }
}

/// The same season or episode twice in one request, or a second time later, or two items
/// with one foreign id in any case: refused as a conflict, and nothing of the request stored.
#[tokio::test]
async fn an_item_is_in_a_title_once() {
    let bed = Bed::new().await;
    let shows = bed.root("show", "shows").await;
    let mut twice = season(1, vec![episode(1, "Pilot"), episode(1, "Pilot")]);
    twice.foreign_id = Some("tvdb:season:1".into());
    let within = bed.library.add_title(show("Dup", "s:1", vec![twice], vec![version("HD", shows.id)])).await;
    assert!(is_conflict(&within), "{within:?}");
    let mut one = season(1, vec![]);
    one.foreign_id = Some("tvdb:season:1".into());
    let mut other = season(2, vec![]);
    other.foreign_id = Some("TVDB:Season:1".into());
    let cased =
        bed.library.add_title(show("Dup", "s:1", vec![one, other], vec![version("HD", shows.id)])).await;
    assert!(is_conflict(&cased), "{cased:?}");
    assert_eq!(title::Entity::find().count(bed.db.conn()).await.unwrap(), 0);

    let mut first = season(1, vec![episode(1, "a")]);
    first.foreign_id = Some("tvdb:7".into());
    let title =
        bed.library.add_title(show("Dup", "s:2", vec![first], vec![version("HD", shows.id)])).await.unwrap();
    let id = title.title.id;
    let season_id = title.items.iter().find(|i| i.kind == "season").unwrap().id;
    let again = bed.library.add_items(id, None, vec![season(1, vec![])]).await;
    assert!(is_conflict(&again), "{again:?}");
    let episode_again = bed.library.add_items(id, Some(season_id), vec![episode(1, "b")]).await;
    assert!(is_conflict(&episode_again), "{episode_again:?}");
    let mut same_source = season(3, vec![]);
    same_source.foreign_id = Some("TVDB:7".into());
    let by_foreign_id = bed.library.add_items(id, None, vec![same_source]).await;
    assert!(is_conflict(&by_foreign_id), "{by_foreign_id:?}");
    // Numbers count per parent: episode 1 of another season is another episode.
    bed.library.add_items(id, None, vec![season(2, vec![episode(1, "a")])]).await.unwrap();
    assert_eq!(bed.library.get_title(id).await.unwrap().items.len(), 4);
}

/// Rows stored before the keys existed that the keys would refuse: the migration keeps both,
/// gives the older its key, and leaves the newer without one, so that no third can come.
#[tokio::test]
async fn the_key_migration_keeps_rows_that_were_duplicates_before_it() {
    let db = mediarr_testkit::TestDb::empty().await;
    // Everything before the key migration; it and what follows it are applied below.
    let at = migrations::all().iter().position(|m| m.name() == "core_0008_library_keys").unwrap();
    let before: Vec<_> = migrations::all().into_iter().take(at).collect();
    db.migrate(MigrationSet::new().extend(before).unwrap()).await.unwrap();

    let conn = db.conn();
    let now = mediarr_db::now();
    for (id, foreign_id) in [(1, "tmdb:1"), (2, "TMDB:1"), (3, "tmdb:2")] {
        let insert = Query::insert()
            .into_table(Alias::new("title"))
            .columns(
                ["id", "media_type", "foreign_id", "name", "sort_name", "data", "added_at", "updated_at"]
                    .map(Alias::new),
            )
            .values_panic([
                id.into(),
                "film".into(),
                foreign_id.into(),
                format!("Film {id}").into(),
                format!("film {id}").into(),
                serde_json::json!({}).into(),
                now.into(),
                now.into(),
            ])
            .to_owned();
        conn.execute(&insert).await.unwrap();
    }
    for (id, number, foreign_id) in [(10, 1, Some("tvdb:a")), (11, 1, None), (12, 2, Some("TVDB:A"))] {
        let insert = Query::insert()
            .into_table(Alias::new("item"))
            .columns(["id", "title_id", "kind", "number", "name", "foreign_id", "data"].map(Alias::new))
            .values_panic([
                id.into(),
                3.into(),
                "season".into(),
                number.into(),
                format!("Season {number}").into(),
                foreign_id.map(String::from).into(),
                serde_json::json!({}).into(),
            ])
            .to_owned();
        conn.execute(&insert).await.unwrap();
    }

    db.migrate(MigrationSet::new().extend(migrations::all()).unwrap()).await.unwrap();
    let titles = title::Entity::find().order_by_asc(title::Column::Id).all(conn).await.unwrap();
    let keys: Vec<_> = titles.iter().map(|t| t.foreign_key.as_deref()).collect();
    assert_eq!(keys, [Some("tmdb:1"), None, Some("tmdb:2")]);
    let items = item::Entity::find().order_by_asc(item::Column::Id).all(conn).await.unwrap();
    let keys: Vec<_> = items.iter().map(|i| (i.number_key, i.foreign_key.as_deref())).collect();
    assert_eq!(keys, [(Some(1), Some("tvdb:a")), (None, None), (Some(2), None)]);
    assert!(titles.iter().all(|t| !t.search_key.is_empty() && !t.sort_key.is_empty()));
}
