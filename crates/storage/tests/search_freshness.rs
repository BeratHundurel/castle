use anyhow::{Context, Result};
use entity::{board, card, entry, note, project};
use migration::{Migrator, MigratorTrait};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, Database, DatabaseConnection, DbBackend,
    Statement, Value,
};
use storage::workspace::search::{ensure_search_index, search_workspace};

async fn database() -> Result<DatabaseConnection> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;
    Ok(db)
}

async fn insert_note(
    db: &DatabaseConnection,
    title: &str,
    content: &str,
    project_id: Option<i64>,
) -> Result<i64> {
    let note = note::ActiveModel {
        title: Set(title.to_string()),
        project_id: Set(project_id),
        file_path: Set(None),
        file_managed_by_app: Set(false),
        cached_content: Set(content.to_string()),
        file_missing_since: Set(None),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(note.id)
}

async fn revisions(db: &DatabaseConnection) -> Result<(i64, i64)> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT source_revision, indexed_revision FROM castle_search_state WHERE id = 1",
        ))
        .await?
        .context("search index revision row should exist")?;
    Ok((
        row.try_get("", "source_revision")?,
        row.try_get("", "indexed_revision")?,
    ))
}

async fn note_match_count(db: &DatabaseConnection, term: &str) -> Result<i64> {
    item_match_count(db, "note", term).await
}

async fn item_match_count(db: &DatabaseConnection, item_type: &str, term: &str) -> Result<i64> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT COUNT(*) AS count FROM search_index \
             WHERE search_index MATCH ? AND item_type = ?",
            [Value::from(term), Value::from(item_type)],
        ))
        .await?
        .context("search index count query should return a row")?;
    Ok(row.try_get("", "count")?)
}

async fn insert_board_tree(db: &DatabaseConnection, archived: bool) -> Result<()> {
    board::ActiveModel {
        id: Set(1),
        title: Set("boardoldtoken".to_string()),
        ..Default::default()
    }
    .insert(db)
    .await?;
    card::ActiveModel {
        id: Set(1),
        title: Set("cardoldtoken".to_string()),
        board_id: Set(1),
        position: Set(0),
        ..Default::default()
    }
    .insert(db)
    .await?;
    entry::ActiveModel {
        id: Set(1),
        title: Set("Entry title".to_string()),
        description: Set("entryoldtoken archivemarkertoken".to_string()),
        card_id: Set(1),
        position: Set(0),
        archived: Set(archived),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(())
}

#[tokio::test]
async fn search_index_is_built_once_until_a_search_source_changes() -> Result<()> {
    let db = database().await?;
    insert_note(&db, "Freshness baseline", "baseline search marker", None).await?;

    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "baseline").await?, 1);
    let built_revisions = revisions(&db).await?;
    assert_eq!(built_revisions.0, built_revisions.1);

    assert!(!ensure_search_index(&db).await?);
    assert_eq!(revisions(&db).await?, built_revisions);
    Ok(())
}

#[tokio::test]
async fn search_index_tracks_raw_content_updates_and_deletions() -> Result<()> {
    let db = database().await?;
    let note_id = insert_note(&db, "Before revision", "oldsearchtoken", None).await?;
    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "oldsearchtoken").await?, 1);
    let built_revisions = revisions(&db).await?;

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "UPDATE note SET title = ?, cached_content = ? WHERE id = ?",
        [
            Value::from("After revision"),
            Value::from("newsearchtoken"),
            Value::from(note_id),
        ],
    ))
    .await?;
    let changed_revisions = revisions(&db).await?;
    assert!(changed_revisions.0 > built_revisions.0);
    assert_eq!(changed_revisions.1, built_revisions.1);

    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "oldsearchtoken").await?, 0);
    assert_eq!(note_match_count(&db, "newsearchtoken").await?, 1);
    let updated_revisions = revisions(&db).await?;
    assert_eq!(updated_revisions.0, updated_revisions.1);
    assert!(!ensure_search_index(&db).await?);
    assert_eq!(revisions(&db).await?, updated_revisions);

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM note WHERE id = ?",
        [Value::from(note_id)],
    ))
    .await?;
    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "newsearchtoken").await?, 0);
    let deleted_revisions = revisions(&db).await?;
    assert_eq!(deleted_revisions.0, deleted_revisions.1);
    assert!(!ensure_search_index(&db).await?);
    assert_eq!(revisions(&db).await?, deleted_revisions);
    Ok(())
}

#[tokio::test]
async fn search_workspace_refreshes_if_source_changes_after_an_earlier_ensure() -> Result<()> {
    let db = database().await?;
    let note_id = insert_note(
        &db,
        "Before search session update",
        "oldsessionsearchtoken",
        None,
    )
    .await?;
    assert!(ensure_search_index(&db).await?);

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "UPDATE note SET title = ?, cached_content = ? WHERE id = ?",
        [
            Value::from("After search session update"),
            Value::from("newsessionsearchtoken"),
            Value::from(note_id),
        ],
    ))
    .await?;

    let new_results = search_workspace(&db, "newsessionsearchtoken", 10).await?;
    assert_eq!(new_results.len(), 1);
    assert_eq!(new_results[0].title, "After search session update");
    assert!(
        search_workspace(&db, "oldsessionsearchtoken", 10)
            .await?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn search_index_tracks_project_visibility_changes() -> Result<()> {
    let db = database().await?;
    let project = project::ActiveModel {
        name: Set("Search visibility project".to_string()),
        archived: Set(false),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    insert_note(
        &db,
        "Visible note",
        "visibilitysearchtoken",
        Some(project.id),
    )
    .await?;
    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "visibilitysearchtoken").await?, 1);
    let built_revisions = revisions(&db).await?;

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "UPDATE project SET deleted_at = ? WHERE id = ?",
        [Value::from(42_i64), Value::from(project.id)],
    ))
    .await?;
    let changed_revisions = revisions(&db).await?;
    assert!(changed_revisions.0 > built_revisions.0);
    assert_eq!(changed_revisions.1, built_revisions.1);

    assert!(ensure_search_index(&db).await?);
    assert_eq!(note_match_count(&db, "visibilitysearchtoken").await?, 0);
    let hidden_revisions = revisions(&db).await?;
    assert_eq!(hidden_revisions.0, hidden_revisions.1);
    assert!(!ensure_search_index(&db).await?);
    assert_eq!(revisions(&db).await?, hidden_revisions);
    Ok(())
}

#[tokio::test]
async fn search_index_tracks_board_card_and_entry_changes() -> Result<()> {
    let db = database().await?;
    insert_board_tree(&db, false).await?;
    assert!(ensure_search_index(&db).await?);
    assert_eq!(item_match_count(&db, "board", "boardoldtoken").await?, 1);
    assert_eq!(item_match_count(&db, "card", "cardoldtoken").await?, 1);
    assert_eq!(item_match_count(&db, "entry", "entryoldtoken").await?, 1);

    let mut previous_revision = revisions(&db).await?.0;
    for (sql, old_term, new_term, item_type) in [
        (
            "UPDATE board SET title = 'boardnewtoken' WHERE id = 1",
            "boardoldtoken",
            "boardnewtoken",
            "board",
        ),
        (
            "UPDATE card SET title = 'cardnewtoken' WHERE id = 1",
            "cardoldtoken",
            "cardnewtoken",
            "card",
        ),
        (
            "UPDATE entry SET description = 'entrynewtoken' WHERE id = 1",
            "entryoldtoken",
            "entrynewtoken",
            "entry",
        ),
    ] {
        db.execute_unprepared(sql).await?;
        let stale_revisions = revisions(&db).await?;
        assert!(stale_revisions.0 > previous_revision);
        assert_eq!(stale_revisions.1, previous_revision);
        assert!(ensure_search_index(&db).await?);
        assert_eq!(item_match_count(&db, item_type, old_term).await?, 0);
        assert_eq!(item_match_count(&db, item_type, new_term).await?, 1);
        let current_revisions = revisions(&db).await?;
        assert_eq!(current_revisions.0, current_revisions.1);
        previous_revision = current_revisions.0;
    }
    Ok(())
}

#[tokio::test]
async fn search_index_excludes_archived_entries_and_their_aggregate_matches() -> Result<()> {
    let db = database().await?;
    insert_board_tree(&db, false).await?;
    assert!(ensure_search_index(&db).await?);
    assert_eq!(
        item_match_count(&db, "entry", "archivemarkertoken").await?,
        1
    );
    assert_eq!(
        item_match_count(&db, "card", "archivemarkertoken").await?,
        1
    );
    assert_eq!(
        item_match_count(&db, "board", "archivemarkertoken").await?,
        1
    );

    let built_revisions = revisions(&db).await?;
    db.execute_unprepared("UPDATE entry SET archived = 1 WHERE id = 1")
        .await?;
    let stale_revisions = revisions(&db).await?;
    assert!(stale_revisions.0 > built_revisions.0);
    assert_eq!(stale_revisions.1, built_revisions.1);

    assert!(ensure_search_index(&db).await?);
    for item_type in ["entry", "card", "board"] {
        assert_eq!(
            item_match_count(&db, item_type, "archivemarkertoken").await?,
            0
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_rebuild_rolls_back_index_replacement_and_revision() -> Result<()> {
    let db = database().await?;
    let note_id = insert_note(&db, "Before failure", "preservedsearchtoken", None).await?;
    assert!(ensure_search_index(&db).await?);

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "UPDATE note SET title = ?, cached_content = ? WHERE id = ?",
        [
            Value::from("After failure"),
            Value::from("replacementsearchtoken"),
            Value::from(note_id),
        ],
    ))
    .await?;
    let stale_revisions = revisions(&db).await?;
    db.execute_unprepared("DROP TABLE entry").await?;

    assert!(ensure_search_index(&db).await.is_err());
    assert_eq!(revisions(&db).await?, stale_revisions);
    assert_eq!(note_match_count(&db, "preservedsearchtoken").await?, 1);
    assert_eq!(note_match_count(&db, "replacementsearchtoken").await?, 0);
    Ok(())
}

#[tokio::test]
async fn concurrent_ensures_only_rebuild_once() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("search-freshness.sqlite");
    std::fs::File::create(&path)?;
    let database_url = format!("sqlite:{}", path.to_string_lossy().replace('\\', "/"));
    let mut options = sea_orm::ConnectOptions::new(database_url);
    options.min_connections(1).max_connections(2);
    let db = Database::connect(options).await?;
    Migrator::up(&db, None).await?;
    insert_note(&db, "Concurrent ensure", "concurrentsearchtoken", None).await?;

    let (first, second) = tokio::join!(ensure_search_index(&db), ensure_search_index(&db));
    let rebuilt = [first?, second?]
        .into_iter()
        .filter(|did_rebuild| *did_rebuild)
        .count();
    assert_eq!(rebuilt, 1);
    assert_eq!(note_match_count(&db, "concurrentsearchtoken").await?, 1);
    let current_revisions = revisions(&db).await?;
    assert_eq!(current_revisions.0, current_revisions.1);
    Ok(())
}
