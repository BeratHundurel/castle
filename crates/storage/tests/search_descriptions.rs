use anyhow::{Context as _, Result};
use entity::{board, card, entry};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};
use storage::board::commands::update_board_card;
use storage::workspace::search::{SearchResultKind, search_workspace};

use test_support::fixtures::DRAWING_BOARD_DESCRIPTION as DESCRIPTION;

async fn database_with_repro_card() -> Result<sea_orm::DatabaseConnection> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;

    board::ActiveModel {
        id: Set(7),
        title: Set("Creative work".to_string()),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    card::ActiveModel {
        id: Set(1),
        title: Set("Ideas".to_string()),
        board_id: Set(7),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    entry::ActiveModel {
        id: Set(24),
        title: Set("Drawing Board".to_string()),
        description: Set(DESCRIPTION.trim_end().to_string()),
        card_id: Set(1),
        position: Set(0),
        due_on: Set(Some("2026-09-30".to_string())),
        reminder_enabled: Set(true),
        archived: Set(false),
        ..Default::default()
    }
    .insert(&db)
    .await?;

    Ok(db)
}

#[tokio::test]
async fn description_only_card_search_returns_the_card_result() -> Result<()> {
    let db = database_with_repro_card().await?;

    let results = search_workspace(&db, "In the future", 20).await?;

    assert_eq!(
        results.len(),
        1,
        "a description-only match should resolve to one card"
    );
    let result = results
        .first()
        .context("description-only query should return a search result")?;
    assert_eq!(result.kind, SearchResultKind::Entry);
    assert_eq!(result.item_id, 24);
    assert_eq!(result.open_id, 7);
    assert_eq!(result.title, "Drawing Board");
    assert_eq!(
        result.parent_title.as_deref(),
        Some("Creative work / Ideas")
    );
    let preview = result.preview.replace(['\u{1}', '\u{2}'], "");
    let snippet = result.snippet.replace(['\u{1}', '\u{2}'], "");
    assert!(preview.contains("In the future"));
    assert!(snippet.contains("In the future"));
    let marked_phrase = "\u{1}In\u{2} \u{1}the\u{2} \u{1}future\u{2}";
    assert!(
        result.preview.contains(marked_phrase),
        "preview should retain all three FTS term ranges"
    );
    assert!(
        result.snippet.contains(marked_phrase),
        "snippet should retain all three FTS term ranges"
    );

    Ok(())
}

#[tokio::test]
async fn saved_card_description_is_refreshed_before_the_next_search() -> Result<()> {
    let db = database_with_repro_card().await?;

    let initial = search_workspace(&db, "In the future", 20).await?;
    assert_eq!(
        initial.len(),
        1,
        "the initial search builds the index on demand"
    );
    assert_eq!(initial[0].item_id, 24);

    update_board_card(
        &db,
        24,
        "Drawing Board".to_string(),
        "We should have an drawing board like excalidraw. Later, interactive workflow elements can run user-created flows.".to_string(),
        1,
    )
    .await?;

    let old_description_results = search_workspace(&db, "In the future", 20).await?;
    assert!(
        old_description_results.is_empty(),
        "a saved description change should remove stale search hits"
    );
    let new_description_results = search_workspace(&db, "interactive workflow", 20).await?;
    assert_eq!(new_description_results.len(), 1);
    assert_eq!(new_description_results[0].kind, SearchResultKind::Entry);
    assert_eq!(new_description_results[0].item_id, 24);
    let preview = new_description_results[0]
        .preview
        .replace(['\u{1}', '\u{2}'], "");
    assert!(preview.contains("interactive workflow"));

    Ok(())
}
