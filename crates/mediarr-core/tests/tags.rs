//! Tags and settings on the database under test.

use mediarr_core::events::{Action, EventBus, Received};
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_core::tags::Tags;
use mediarr_core::{Error, migrations};
use mediarr_db::MigrationSet;
use mediarr_testkit::TestDb;

async fn setup() -> (TestDb, EventBus) {
    let db = TestDb::empty().await;
    db.migrate(MigrationSet::new().extend(migrations::all()).unwrap()).await.unwrap();
    (db, EventBus::default())
}

#[tokio::test]
async fn tags_are_created_normalized_listed_renamed_and_deleted() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events.clone());
    let mut sub = events.subscribe();

    let anime = tags.create("  Anime ").await.unwrap();
    assert_eq!(anime.label, "anime");
    let kids = tags.create("kids-4k").await.unwrap();
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "tag" && e.action == Action::Created && e.id == Some(anime.id))
    );

    assert_eq!(
        tags.list().await.unwrap().iter().map(|t| t.label.as_str()).collect::<Vec<_>>(),
        ["anime", "kids-4k"]
    );
    assert_eq!(tags.find_by_label("ANIME").await.unwrap(), Some(anime.clone()));
    assert_eq!(tags.ensure("Anime").await.unwrap().id, anime.id);
    assert_eq!(tags.ensure("new-one").await.unwrap().label, "new-one");

    let renamed = tags.rename(kids.id, "Family").await.unwrap();
    assert_eq!((renamed.id, renamed.label.as_str()), (kids.id, "family"));
    assert_eq!(tags.get(kids.id).await.unwrap().label, "family");

    tags.delete(anime.id).await.unwrap();
    assert!(matches!(tags.get(anime.id).await, Err(Error::NotFound(_))));
    assert!(matches!(tags.delete(anime.id).await, Err(Error::NotFound(_))));
    assert!(matches!(tags.rename(anime.id, "x").await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn duplicate_and_malformed_labels_are_refused() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events);
    let first = tags.create("anime").await.unwrap();
    let second = tags.create("other").await.unwrap();
    assert!(matches!(tags.create("ANIME").await, Err(Error::Conflict(m)) if m.contains("anime")));
    assert!(matches!(tags.rename(second.id, "anime").await, Err(Error::Conflict(_))));
    for bad in ["", "   ", "two words", "semi;colon", "slash/x", &"x".repeat(101)] {
        assert!(matches!(tags.create(bad).await, Err(Error::Invalid(_))), "{bad:?} should be refused");
    }
    assert_eq!(tags.list().await.unwrap().len(), 2);
    assert_eq!(tags.get(first.id).await.unwrap().label, "anime");
}

#[tokio::test]
async fn tags_attach_to_any_kind_of_resource_and_usage_is_reported() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events);
    let a = tags.create("a").await.unwrap();
    let b = tags.create("b").await.unwrap();
    let c = tags.create("c").await.unwrap();

    tags.set_for("title", 10, &[b.id, a.id, a.id]).await.unwrap();
    tags.set_for("title", 11, &[a.id]).await.unwrap();
    tags.set_for("indexer", 10, &[a.id, c.id]).await.unwrap();
    assert_eq!(tags.of("title", 10).await.unwrap(), [a.id, b.id]);
    assert_eq!(tags.of("indexer", 10).await.unwrap(), [a.id, c.id]);
    assert_eq!(tags.of("title", 99).await.unwrap(), Vec::<i64>::new());

    let detail = tags.detail(a.id).await.unwrap();
    assert_eq!(detail.usage_count, 3);
    assert_eq!(detail.usage["title"], [10, 11]);
    assert_eq!(detail.usage["indexer"], [10]);
    let all = tags.details().await.unwrap();
    assert_eq!(
        all.iter().map(|d| (d.label.as_str(), d.usage_count)).collect::<Vec<_>>(),
        [("a", 3), ("b", 1), ("c", 1)]
    );

    assert_eq!(tags.resources_with_any("title", &[b.id, c.id]).await.unwrap(), [10]);
    assert_eq!(tags.resources_with_any("title", &[a.id, b.id]).await.unwrap(), [10, 11]);
    assert_eq!(tags.resources_with_any("title", &[]).await.unwrap(), Vec::<i64>::new());

    // Replacing the set removes what is no longer wanted.
    tags.set_for("title", 10, &[c.id]).await.unwrap();
    assert_eq!(tags.of("title", 10).await.unwrap(), [c.id]);
    tags.clear_for("title", 11).await.unwrap();
    assert_eq!(tags.detail(a.id).await.unwrap().usage_count, 1);
}

#[tokio::test]
async fn attaching_an_unknown_tag_changes_nothing_and_a_tag_in_use_is_not_deleted() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events.clone());
    let a = tags.create("a").await.unwrap();
    let b = tags.create("b").await.unwrap();
    tags.set_for("title", 1, &[a.id, b.id]).await.unwrap();
    tags.set_for("title", 7, &[a.id]).await.unwrap();
    tags.set_for("indexer", 3, &[a.id]).await.unwrap();

    assert!(
        matches!(tags.set_for("title", 1, &[a.id, 9999]).await, Err(Error::Invalid(m)) if m.contains("9999"))
    );
    assert_eq!(tags.of("title", 1).await.unwrap(), [a.id, b.id]);

    // As in Sonarr and Radarr, a tag that something carries is not deleted, and the refusal
    // says what carries it.
    let mut sub = events.subscribe();
    match tags.delete(a.id).await {
        Err(Error::Conflict(message)) => assert_eq!(
            message,
            "the tag a is still in use and cannot be deleted; it is carried by 1 of kind indexer (ids 3) and 2 of kind title (ids 1, 7)"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(tags.get(a.id).await.unwrap().label, "a");
    assert_eq!(tags.of("title", 1).await.unwrap(), [a.id, b.id], "nothing was detached");
    assert_eq!(tags.detail(a.id).await.unwrap().usage_count, 3);
    assert_eq!(sub.try_recv(), None, "nothing changed, so nothing was announced");

    // Taken off everything that carries it, it is deleted.
    tags.set_for("title", 1, &[b.id]).await.unwrap();
    tags.clear_for("title", 7).await.unwrap();
    tags.clear_for("indexer", 3).await.unwrap();
    tags.delete(a.id).await.unwrap();
    assert!(matches!(tags.get(a.id).await, Err(Error::NotFound(_))));
    assert_eq!(tags.of("title", 1).await.unwrap(), [b.id]);
}

/// A label is one text however it was typed: in Unicode's composed form (one character for a
/// letter with its accent) or decomposed (the letter, then the accent).
#[tokio::test]
async fn both_unicode_forms_of_a_label_are_one_tag() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events);
    let composed = "caf\u{e9}";
    let decomposed = "cafe\u{301}";
    let cafe = tags.create(decomposed).await.unwrap();
    assert_eq!(cafe.label, composed, "decomposed input is accepted and stored composed");
    assert!(matches!(tags.create(composed).await, Err(Error::Conflict(_))));
    assert!(matches!(tags.create("CAFE\u{301}").await, Err(Error::Conflict(_))));
    assert_eq!(tags.find_by_label(composed).await.unwrap(), Some(cafe.clone()));
    assert_eq!(tags.find_by_label(decomposed).await.unwrap(), Some(cafe.clone()));
    assert_eq!(tags.ensure("Caf\u{c9}").await.unwrap().id, cafe.id);

    // Letters whose lower case is a letter and a mark, and scripts that write vowels as marks.
    let mut checked = 0;
    for (typed, stored) in [
        ("\u{130}stanbul", "i\u{307}stanbul"),
        ("\u{939}\u{93f}\u{902}\u{926}\u{940}", "\u{939}\u{93f}\u{902}\u{926}\u{940}"),
        ("A\u{30a}ngstr\u{f6}m", "\u{e5}ngstr\u{f6}m"),
    ] {
        assert_eq!(tags.create(typed).await.unwrap().label, stored, "{typed}");
        checked += 1;
    }
    assert_eq!(checked, 3);
    // A mark on its own, or after a dash, is no letter.
    for bad in ["\u{301}", "a-\u{301}b", "a\u{200b}b"] {
        assert!(matches!(tags.create(bad).await, Err(Error::Invalid(_))), "{bad:?}");
    }
    // The length is counted on the composed form.
    assert!(tags.create(&"e\u{301}".repeat(100)).await.is_ok());
    assert_eq!(tags.list().await.unwrap().len(), 5);
}

/// The audit's example: the same labels came back in a different order from each engine.
#[tokio::test]
async fn tags_are_listed_in_the_same_order_on_every_engine() {
    let (db, events) = setup().await;
    let tags = Tags::new(db.db().clone(), events);
    for label in ["ab", "a-c", "b", "10", "9", "a-b-c", "abc", "\u{e9}t\u{e9}", "zz", "e"] {
        tags.create(label).await.unwrap();
    }
    let expected = ["10", "9", "a-b-c", "a-c", "ab", "abc", "b", "e", "zz", "\u{e9}t\u{e9}"];
    let listed: Vec<String> = tags.list().await.unwrap().into_iter().map(|t| t.label).collect();
    assert_eq!(listed, expected);
    let detailed: Vec<String> = tags.details().await.unwrap().into_iter().map(|t| t.label).collect();
    assert_eq!(detailed, expected);
}

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Sample {
    retention_days: u32,
    name: String,
}
impl Default for Sample {
    fn default() -> Self {
        Self { retention_days: 7, name: "default".into() }
    }
}
impl Section for Sample {
    const KEY: &'static str = "sample";
    fn validate(&self) -> Result<(), String> {
        if self.retention_days == 0 { Err("retention must be at least one day".into()) } else { Ok(()) }
    }
}

#[tokio::test]
async fn settings_sections_default_validate_persist_and_announce_changes() {
    let (db, events) = setup().await;
    let store = SettingsStore::load(db.db().clone(), events.clone()).await.unwrap();
    assert_eq!(store.get::<Sample>(), Sample::default());

    let mut sub = events.subscribe();
    store.set(&Sample { retention_days: 30, name: "mine".into() }).await.unwrap();
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "settings/sample" && e.body["retentionDays"] == 30)
    );
    assert!(
        matches!(store.set(&Sample { retention_days: 0, name: "x".into() }).await, Err(Error::Invalid(m)) if m.contains("retention"))
    );
    store.set(&Sample { retention_days: 31, name: "mine".into() }).await.unwrap();

    // A second store reads what the first saved.
    let reloaded = SettingsStore::load(db.db().clone(), events.clone()).await.unwrap();
    assert_eq!(reloaded.get::<Sample>(), Sample { retention_days: 31, name: "mine".into() });

    // A document saved by an older version, missing a field, loads with that field's default.
    store.set_raw("sample", serde_json::json!({"name": "old"})).await.unwrap();
    assert_eq!(store.get::<Sample>(), Sample { retention_days: 7, name: "old".into() });
    // A document that no longer fits falls back to defaults instead of failing.
    store.set_raw("sample", serde_json::json!({"retentionDays": "many"})).await.unwrap();
    assert_eq!(store.get::<Sample>(), Sample::default());
}
