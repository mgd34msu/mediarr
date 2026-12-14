//! Saving settings, on the database under test.

use std::sync::Arc;

use mediarr_core::events::EventBus;
use mediarr_core::migrations;
use mediarr_core::settings::SettingsStore;
use mediarr_db::MigrationSet;
use mediarr_testkit::TestDb;
use serde_json::json;

/// Saves of one section that arrive together leave the copy in memory and the database
/// agreeing on one of them: what the running application uses is what it uses after a
/// restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saves_at_once_leave_memory_and_database_agreeing() {
    let db = TestDb::empty().await;
    db.migrate(MigrationSet::new().extend(migrations::all()).unwrap()).await.unwrap();
    let store = Arc::new(SettingsStore::load(db.db().clone(), EventBus::default()).await.unwrap());
    for round in 0..40 {
        let saves: Vec<_> = (0..4)
            .map(|writer| {
                let store = store.clone();
                tokio::spawn(async move {
                    store.set_raw("shared", json!({ "round": round, "writer": writer })).await
                })
            })
            .collect();
        for save in saves {
            save.await.unwrap().unwrap();
        }
        let in_memory = store.get_raw("shared").unwrap();
        let reloaded = SettingsStore::load(db.db().clone(), EventBus::default()).await.unwrap();
        assert_eq!(reloaded.get_raw("shared"), Some(in_memory.clone()), "round {round}");
        assert_eq!(in_memory["round"], round, "round {round}: {in_memory}");
    }
}
