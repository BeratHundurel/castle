use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use entity::{board, card, entry, note, project};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectOptions, ConnectionTrait, Database,
    DatabaseConnection,
};
use storage::workspace::search::{rebuild_search_index, search_workspace};

async fn file_backed_database(directory: &Path) -> Result<DatabaseConnection> {
    let path = directory.join("search-memory.sqlite");
    std::fs::File::create(&path)?;
    let database_url = format!("sqlite:{}", path.to_string_lossy().replace('\\', "/"));
    let mut options = ConnectOptions::new(database_url);
    options.min_connections(1).max_connections(1);
    let db = Database::connect(options).await?;
    Migrator::up(&db, None).await?;
    Ok(db)
}

#[tokio::test]
#[ignore = "heap measurement; run explicitly with one test thread"]
async fn file_backed_rebuild_search_index_heap_benchmark() -> Result<()> {
    const BOARD_COUNT: usize = 120;
    const CARDS_PER_BOARD: usize = 2;
    const ENTRIES_PER_CARD: usize = 2;
    const DESCRIPTION_BYTES: usize = 64 * 1024;

    let directory = tempfile::tempdir()?;
    let db = file_backed_database(directory.path()).await?;
    let project = project::ActiveModel {
        name: Set("Search memory benchmark".to_string()),
        archived: Set(false),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;

    let description = "x".repeat(DESCRIPTION_BYTES);
    let mut card_id = 1_i64;
    let mut entry_id = 1_i64;
    for board_index in 0..BOARD_COUNT {
        let board_id = board_index as i64 + 1;
        board::ActiveModel {
            id: Set(board_id),
            title: Set(format!("Board {board_index}")),
            project_id: Set(Some(project.id)),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        for card_index in 0..CARDS_PER_BOARD {
            let current_card_id = card_id;
            card_id += 1;
            card::ActiveModel {
                id: Set(current_card_id),
                title: Set(format!("Card {board_index}-{card_index}")),
                board_id: Set(board_id),
                position: Set(card_index as i32),
                ..Default::default()
            }
            .insert(&db)
            .await?;

            for entry_index in 0..ENTRIES_PER_CARD {
                entry::ActiveModel {
                    id: Set(entry_id),
                    title: Set(format!("Entry {board_index}-{card_index}-{entry_index}")),
                    description: Set(description.clone()),
                    card_id: Set(current_card_id),
                    position: Set(entry_index as i32),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                entry_id += 1;
            }
        }
    }
    drop(description);

    let measurement = test_support::start_measurement();
    let rebuild_started = Instant::now();
    rebuild_search_index(&db).await?;
    let rebuild_elapsed = rebuild_started.elapsed();
    let allocation = measurement.finish();
    let repeated_rebuild_started = Instant::now();
    rebuild_search_index(&db).await?;
    let repeated_rebuild_elapsed = repeated_rebuild_started.elapsed();
    let expected_documents = BOARD_COUNT
        + BOARD_COUNT * CARDS_PER_BOARD
        + BOARD_COUNT * CARDS_PER_BOARD * ENTRIES_PER_CARD;
    let indexed_documents = db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "SELECT COUNT(*) AS count FROM search_index",
        ))
        .await?
        .ok_or_else(|| anyhow::anyhow!("search index count query returned no row"))?
        .try_get::<i64>("", "count")? as usize;

    assert_eq!(indexed_documents, expected_documents);
    eprintln!(
        "PERF file_backed_rebuild documents={expected_documents} source_description_bytes={} elapsed_millis={} repeated_rebuild_elapsed_millis={} peak_heap_growth_bytes={} retained_heap_growth_bytes={} total_allocated_bytes={}",
        BOARD_COUNT * CARDS_PER_BOARD * ENTRIES_PER_CARD * DESCRIPTION_BYTES,
        rebuild_elapsed.as_millis(),
        repeated_rebuild_elapsed.as_millis(),
        allocation.peak_growth_bytes,
        allocation.retained_growth_bytes,
        allocation.allocated_bytes,
    );
    Ok(())
}

#[tokio::test]
#[ignore = "heap measurement; run explicitly with one test thread"]
async fn file_backed_broad_search_heap_benchmark() -> Result<()> {
    const NOTE_COUNT: usize = 128;
    const BODY_BYTES: usize = 256 * 1024;

    let directory = tempfile::tempdir()?;
    let db = file_backed_database(directory.path()).await?;
    let project = project::ActiveModel {
        name: Set("Broad search memory benchmark".to_string()),
        archived: Set(false),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    let body = format!("needle {}", "x".repeat(BODY_BYTES - "needle ".len()));

    for index in 0..NOTE_COUNT {
        note::ActiveModel {
            title: Set(format!("Broad match {index}")),
            project_id: Set(Some(project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.clone()),
            file_missing_since: Set(None),
            created_at: Set(index as i64 + 1),
            updated_at: Set(index as i64 + 1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
    }
    drop(body);
    rebuild_search_index(&db).await?;

    // Warm the file-backed SQLite page cache so this measurement reflects query
    // allocations rather than the first read of the index file.
    let warm_results = search_workspace(&db, "needle", 20).await?;
    assert_eq!(warm_results.len(), 20);
    let warm_ids = warm_results
        .iter()
        .map(|result| result.item_id)
        .collect::<Vec<_>>();
    assert_eq!(
        warm_ids
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        warm_ids.len(),
        "the warm result page should not duplicate documents"
    );
    assert!(
        warm_ids
            .iter()
            .all(|id| *id > 0 && *id <= NOTE_COUNT as u32)
    );
    drop(warm_results);

    let measurement = test_support::start_measurement();
    let search_started = Instant::now();
    let results = search_workspace(&db, "needle", 20).await?;
    let search_elapsed = search_started.elapsed();

    assert_eq!(results.len(), 20);
    let measured_ids = results
        .iter()
        .map(|result| result.item_id)
        .collect::<Vec<_>>();
    assert_eq!(measured_ids, warm_ids, "warm and measured pages must agree");
    assert!(
        results
            .iter()
            .all(|result| { result.kind == storage::workspace::search::SearchResultKind::Note })
    );
    let result_count = results.len();
    drop(measured_ids);
    drop(results);
    // This is thread-local Rust allocation data; SQLite/native allocations and
    // process memory are outside this probe. Finish after releasing result data.
    let allocation = measurement.finish();
    eprintln!(
        "PERF file_backed_broad_search notes={NOTE_COUNT} source_body_bytes={} results={} elapsed_millis={} peak_heap_growth_bytes={} retained_heap_growth_after_drop_bytes={} total_allocated_bytes={} allocator_scope=rust_test_thread",
        NOTE_COUNT * BODY_BYTES,
        result_count,
        search_elapsed.as_millis(),
        allocation.peak_growth_bytes,
        allocation.retained_growth_bytes,
        allocation.allocated_bytes,
    );
    Ok(())
}
