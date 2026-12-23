use std::collections::{HashMap, HashSet};

use sea_orm::{
    ConnectionTrait, DbBackend, DbErr, SqliteTransactionMode, Statement, TransactionOptions,
    TransactionTrait, Value,
};

mod text_match;
pub use text_match::{
    SearchTextMatchScratch, SearchTextQuery, fold_search_text, search_text_highlight_ranges,
};

const SEARCH_INSERT_BODY_BUDGET: usize = 1024 * 1024;
const SEARCH_INSERT_DOCUMENT_LIMIT: usize = 100;
const SEARCH_SOURCE_PAGE_LIMIT: usize = 128;
const SEARCH_PREVIEW_CHARS: u32 = 5000;
const SEARCH_PREVIEW_LOOKBACK: u32 = 1200;
const SEARCH_PARENT_LOOKUP_BATCH_SIZE: usize = 900;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchResultKind {
    Note,
    Board,
    Card,
    Entry,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    pub kind: SearchResultKind,
    pub item_id: u32,
    pub open_id: u32,
    pub project_id: Option<u32>,
    pub match_range: Option<(usize, usize)>,
    /// Zero-based UTF-8 byte offset where the `preview` excerpt starts in the raw indexed body.
    /// This uses the same coordinate system as `match_range`, including CRLF bytes.
    pub preview_source_offset: Option<usize>,
    pub title: String,
    pub parent_title: Option<String>,
    pub highlighted_title: String,
    pub snippet: String,
    pub preview: String,
}

pub async fn rebuild_search_index(
    db: &(
         impl sea_orm::ConnectionTrait
         + sea_orm::TransactionTrait<Transaction = sea_orm::DatabaseTransaction>
     ),
) -> Result<(), DbErr> {
    rebuild_search_index_with_freshness(db, true)
        .await
        .map(|_| ())
}

/// Rebuilds the search index when a searchable workspace row has changed.
/// Returns true when this call rebuilt the index.
pub async fn ensure_search_index(
    db: &(impl ConnectionTrait + TransactionTrait<Transaction = sea_orm::DatabaseTransaction>),
) -> Result<bool, DbErr> {
    rebuild_search_index_with_freshness(db, false).await
}

async fn rebuild_search_index_with_freshness(
    db: &(impl ConnectionTrait + TransactionTrait<Transaction = sea_orm::DatabaseTransaction>),
    force: bool,
) -> Result<bool, DbErr> {
    if !force {
        let (source_revision, indexed_revision) = search_index_revisions(db).await?;
        if source_revision == indexed_revision {
            return Ok(false);
        }
    }

    let txn = db
        .begin_with_options(TransactionOptions {
            sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
            ..Default::default()
        })
        .await?;

    let (source_revision, indexed_revision) = search_index_revisions(&txn).await?;
    if !force && source_revision == indexed_revision {
        txn.commit().await?;
        return Ok(false);
    }

    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index",
        [],
    ))
    .await?;

    rebuild_note_search_documents(&txn).await?;
    rebuild_board_search_documents(&txn).await?;
    rebuild_card_search_documents(&txn).await?;
    rebuild_entry_search_documents(&txn).await?;

    txn.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "UPDATE castle_search_state SET indexed_revision = ? WHERE id = 1",
        [Value::from(source_revision)],
    ))
    .await?;

    txn.commit().await?;

    Ok(true)
}

async fn search_index_revisions(db: &impl ConnectionTrait) -> Result<(i64, i64), DbErr> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Sqlite,
            "SELECT source_revision, indexed_revision FROM castle_search_state WHERE id = 1",
        ))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound("search index revision row".into()))?;

    Ok((
        row.try_get("", "source_revision")?,
        row.try_get("", "indexed_revision")?,
    ))
}

async fn current_search_index_snapshot(
    db: &(impl ConnectionTrait + TransactionTrait<Transaction = sea_orm::DatabaseTransaction>),
) -> Result<sea_orm::DatabaseTransaction, DbErr> {
    loop {
        let txn = db.begin().await?;
        let (source_revision, indexed_revision) = match search_index_revisions(&txn).await {
            Ok(revisions) => revisions,
            Err(error) => {
                txn.rollback().await?;
                return Err(error);
            }
        };

        if source_revision == indexed_revision {
            return Ok(txn);
        }

        txn.rollback().await?;
        ensure_search_index(db).await?;
    }
}

async fn rebuild_note_search_documents(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let mut after_id = i64::MIN;
    loop {
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT n.id, n.project_id, n.title, length(CAST(n.cached_content AS BLOB)) AS body_bytes \
                 FROM note n \
                 WHERE n.deleted_at IS NULL \
                     AND (n.project_id IS NULL OR n.project_id IN (SELECT id FROM project WHERE deleted_at IS NULL)) \
                     AND n.id > ? \
                 ORDER BY n.id LIMIT ?",
                [
                    Value::from(after_id),
                    Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
                ],
            ))
            .await?;

        if rows.is_empty() {
            break;
        }

        let mut notes = Vec::with_capacity(rows.len());
        for row in rows {
            notes.push(NoteSearchMetadata {
                id: row.try_get("", "id")?,
                project_id: row.try_get("", "project_id")?,
                title: row.try_get("", "title")?,
                body_bytes: usize::try_from(row.try_get::<i64>("", "body_bytes")?.max(0))
                    .unwrap_or(usize::MAX),
            });
        }
        after_id = notes.last().map(|note| note.id).unwrap_or(after_id);

        let mut start = 0;
        while start < notes.len() {
            let end = search_source_batch_end(&notes, start, |note| note.body_bytes);
            let batch = &notes[start..end];
            let mut body_by_id = load_note_bodies(db, batch.iter().map(|note| note.id)).await?;
            let documents = batch
                .iter()
                .map(|note| {
                    Ok(SearchDocument {
                        item_type: "note",
                        item_id: note.id,
                        parent_id: Some(note.id),
                        project_id: note.project_id,
                        title: note.title.clone(),
                        body: body_by_id.remove(&note.id).ok_or_else(|| {
                            DbErr::RecordNotFound("note body during search rebuild".into())
                        })?,
                    })
                })
                .collect::<Result<Vec<_>, DbErr>>()?;
            insert_search_documents(db, documents).await?;
            start = end;
        }
    }

    Ok(())
}

async fn rebuild_board_search_documents(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let mut after_id = i64::MIN;
    loop {
        let rows = load_board_metadata_page(db, after_id).await?;
        if rows.is_empty() {
            break;
        }
        after_id = rows.last().map(|board| board.id).unwrap_or(after_id);

        for board in rows {
            let mut body = String::new();
            let mut after_position = i32::MIN;
            let mut after_card_id = i64::MIN;
            let mut has_card = false;
            loop {
                let cards =
                    load_board_card_metadata_page(db, board.id, after_position, after_card_id)
                        .await?;
                if cards.is_empty() {
                    break;
                }
                if let Some(last) = cards.last() {
                    after_position = last.position;
                    after_card_id = last.id;
                }

                for card in cards {
                    if has_card {
                        body.push_str("\n\n");
                    }
                    has_card = true;
                    append_search_card_header(&mut body, &card.title);
                    append_card_entries_to_body(db, card.id, &mut body).await?;
                }
            }

            insert_search_documents(
                db,
                [SearchDocument {
                    item_type: "board",
                    item_id: board.id,
                    parent_id: Some(board.id),
                    project_id: board.project_id,
                    title: board.title,
                    body,
                }],
            )
            .await?;
        }
    }

    Ok(())
}

async fn rebuild_card_search_documents(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let mut after_id = i64::MIN;
    loop {
        let cards = load_card_metadata_page(db, after_id).await?;
        if cards.is_empty() {
            break;
        }
        after_id = cards.last().map(|card| card.id).unwrap_or(after_id);

        for card in cards {
            let mut body = String::new();
            append_search_card_header(&mut body, &card.title);
            append_card_entries_to_body(db, card.id, &mut body).await?;
            insert_search_documents(
                db,
                [SearchDocument {
                    item_type: "card",
                    item_id: card.id,
                    parent_id: Some(card.board_id),
                    project_id: card.project_id,
                    title: card.title,
                    body,
                }],
            )
            .await?;
        }
    }

    Ok(())
}

async fn rebuild_entry_search_documents(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let mut after_id = i64::MIN;
    loop {
        let entries = load_entry_search_metadata_page(db, after_id).await?;
        if entries.is_empty() {
            break;
        }
        after_id = entries.last().map(|entry| entry.id).unwrap_or(after_id);

        let mut start = 0;
        while start < entries.len() {
            let end = search_source_batch_end(&entries, start, |entry| entry.body_bytes);
            let batch = &entries[start..end];
            let mut body_by_id = load_entry_bodies(db, batch.iter().map(|entry| entry.id)).await?;
            let documents = batch
                .iter()
                .map(|entry| {
                    Ok(SearchDocument {
                        item_type: "entry",
                        item_id: entry.id,
                        parent_id: Some(entry.board_id),
                        project_id: entry.project_id,
                        title: entry.title.clone(),
                        body: body_by_id.remove(&entry.id).ok_or_else(|| {
                            DbErr::RecordNotFound("entry body during search rebuild".into())
                        })?,
                    })
                })
                .collect::<Result<Vec<_>, DbErr>>()?;
            insert_search_documents(db, documents).await?;
            start = end;
        }
    }

    Ok(())
}

struct NoteSearchMetadata {
    id: i64,
    project_id: Option<i64>,
    title: String,
    body_bytes: usize,
}

struct BoardSearchMetadata {
    id: i64,
    project_id: Option<i64>,
    title: String,
}

struct CardSearchMetadata {
    id: i64,
    board_id: i64,
    project_id: Option<i64>,
    title: String,
    position: i32,
}

struct EntrySearchMetadata {
    id: i64,
    board_id: i64,
    project_id: Option<i64>,
    title: String,
    body_bytes: usize,
}

fn search_source_batch_end<T>(
    sources: &[T],
    start: usize,
    body_bytes: impl Fn(&T) -> usize,
) -> usize {
    let mut end = start;
    let mut current_body_bytes = 0;
    while end < sources.len()
        && !should_flush_search_document_chunk(
            end - start,
            current_body_bytes,
            body_bytes(&sources[end]),
        )
    {
        current_body_bytes = current_body_bytes.saturating_add(body_bytes(&sources[end]));
        end += 1;
    }
    end
}

async fn load_note_bodies(
    db: &impl ConnectionTrait,
    ids: impl Iterator<Item = i64>,
) -> Result<HashMap<i64, String>, DbErr> {
    load_body_map(db, "note", "cached_content", ids).await
}

async fn load_entry_bodies(
    db: &impl ConnectionTrait,
    ids: impl Iterator<Item = i64>,
) -> Result<HashMap<i64, String>, DbErr> {
    load_body_map(db, "entry", "description", ids).await
}

async fn load_body_map(
    db: &impl ConnectionTrait,
    table: &str,
    body_column: &str,
    ids: impl Iterator<Item = i64>,
) -> Result<HashMap<i64, String>, DbErr> {
    let ids = ids.collect::<Vec<_>>();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }

    let placeholders = std::iter::repeat_n("?", ids.len())
        .collect::<Vec<_>>()
        .join(", ");

    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            format!("SELECT id, {body_column} AS body FROM {table} WHERE id IN ({placeholders})"),
            ids.into_iter().map(Value::from),
        ))
        .await?;

    let mut bodies = HashMap::with_capacity(rows.len());
    for row in rows {
        bodies.insert(row.try_get("", "id")?, row.try_get("", "body")?);
    }
    Ok(bodies)
}

async fn load_board_metadata_page(
    db: &impl ConnectionTrait,
    after_id: i64,
) -> Result<Vec<BoardSearchMetadata>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, project_id, title FROM board \
             WHERE deleted_at IS NULL \
                 AND (project_id IS NULL OR project_id IN (SELECT id FROM project WHERE deleted_at IS NULL)) \
                 AND id > ? ORDER BY id LIMIT ?",
            [
                Value::from(after_id),
                Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
            ],
        ))
        .await?;

    rows.into_iter()
        .map(|row| {
            Ok(BoardSearchMetadata {
                id: row.try_get("", "id")?,
                project_id: row.try_get("", "project_id")?,
                title: row.try_get("", "title")?,
            })
        })
        .collect()
}

async fn load_board_card_metadata_page(
    db: &impl ConnectionTrait,
    board_id: i64,
    after_position: i32,
    after_card_id: i64,
) -> Result<Vec<CardSearchMetadata>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, board_id, title, position FROM card \
             WHERE board_id = ? AND deleted_at IS NULL \
                 AND (position > ? OR (position = ? AND id > ?)) \
             ORDER BY position, id LIMIT ?",
            [
                Value::from(board_id),
                Value::from(after_position),
                Value::from(after_position),
                Value::from(after_card_id),
                Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
            ],
        ))
        .await?;

    rows.into_iter()
        .map(|row| {
            Ok(CardSearchMetadata {
                id: row.try_get("", "id")?,
                board_id: row.try_get("", "board_id")?,
                project_id: None,
                title: row.try_get("", "title")?,
                position: row.try_get("", "position")?,
            })
        })
        .collect()
}

async fn load_card_metadata_page(
    db: &impl ConnectionTrait,
    after_id: i64,
) -> Result<Vec<CardSearchMetadata>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT c.id, c.board_id, b.project_id, c.title \
             FROM card c JOIN board b ON b.id = c.board_id \
             WHERE c.deleted_at IS NULL AND b.deleted_at IS NULL \
                 AND (b.project_id IS NULL OR b.project_id IN (SELECT id FROM project WHERE deleted_at IS NULL)) \
                 AND c.id > ? ORDER BY c.id LIMIT ?",
            [
                Value::from(after_id),
                Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
            ],
        ))
        .await?;

    rows.into_iter()
        .map(|row| {
            Ok(CardSearchMetadata {
                id: row.try_get("", "id")?,
                board_id: row.try_get("", "board_id")?,
                project_id: row.try_get("", "project_id")?,
                title: row.try_get("", "title")?,
                position: 0,
            })
        })
        .collect()
}

async fn load_entry_search_metadata_page(
    db: &impl ConnectionTrait,
    after_id: i64,
) -> Result<Vec<EntrySearchMetadata>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT e.id, b.id AS board_id, b.project_id, e.title, \
                 length(CAST(e.description AS BLOB)) AS body_bytes \
             FROM entry e JOIN card c ON c.id = e.card_id JOIN board b ON b.id = c.board_id \
             WHERE e.deleted_at IS NULL AND e.archived = 0 AND c.deleted_at IS NULL AND b.deleted_at IS NULL \
                 AND (b.project_id IS NULL OR b.project_id IN (SELECT id FROM project WHERE deleted_at IS NULL)) \
                 AND e.id > ? ORDER BY e.id LIMIT ?",
            [
                Value::from(after_id),
                Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
            ],
        ))
        .await?;

    rows.into_iter()
        .map(|row| {
            Ok(EntrySearchMetadata {
                id: row.try_get("", "id")?,
                board_id: row.try_get("", "board_id")?,
                project_id: row.try_get("", "project_id")?,
                title: row.try_get("", "title")?,
                body_bytes: usize::try_from(row.try_get::<i64>("", "body_bytes")?.max(0))
                    .unwrap_or(usize::MAX),
            })
        })
        .collect()
}

async fn append_card_entries_to_body(
    db: &impl ConnectionTrait,
    card_id: i64,
    body: &mut String,
) -> Result<(), DbErr> {
    let mut after_position = i32::MIN;
    let mut after_id = i64::MIN;
    loop {
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT id, title, position, length(CAST(description AS BLOB)) AS body_bytes \
                 FROM entry WHERE card_id = ? AND deleted_at IS NULL AND archived = 0 \
                     AND (position > ? OR (position = ? AND id > ?)) \
                 ORDER BY position, id LIMIT ?",
                [
                    Value::from(card_id),
                    Value::from(after_position),
                    Value::from(after_position),
                    Value::from(after_id),
                    Value::from(SEARCH_SOURCE_PAGE_LIMIT as i64),
                ],
            ))
            .await?;

        if rows.is_empty() {
            break;
        }

        let entries = rows
            .into_iter()
            .map(|row| {
                Ok(EntryBodyMetadata {
                    id: row.try_get("", "id")?,
                    title: row.try_get("", "title")?,
                    position: row.try_get("", "position")?,
                    body_bytes: usize::try_from(row.try_get::<i64>("", "body_bytes")?.max(0))
                        .unwrap_or(usize::MAX),
                })
            })
            .collect::<Result<Vec<_>, DbErr>>()?;

        if let Some(last) = entries.last() {
            after_position = last.position;
            after_id = last.id;
        }

        let mut start = 0;
        while start < entries.len() {
            let end = search_source_batch_end(&entries, start, |entry| entry.body_bytes);
            let batch = &entries[start..end];
            let body_by_id = load_entry_bodies(db, batch.iter().map(|entry| entry.id)).await?;
            for entry in batch {
                let description = body_by_id.get(&entry.id).ok_or_else(|| {
                    DbErr::RecordNotFound("entry body during search rebuild".into())
                })?;
                append_search_entry_line(body, &entry.title, description);
            }
            start = end;
        }
    }

    Ok(())
}

struct EntryBodyMetadata {
    id: i64,
    title: String,
    position: i32,
    body_bytes: usize,
}

fn append_search_card_header(body: &mut String, title: &str) {
    body.push_str("## ");
    body.push_str(title);
}

fn append_search_entry_line(body: &mut String, title: &str, description: &str) {
    body.push_str("\n- ");
    body.push_str(title);
    if !description.trim().is_empty() {
        body.push_str(": ");
        body.push_str(description);
    }
}

pub async fn search_workspace(
    db: &(
         impl sea_orm::ConnectionTrait
         + sea_orm::TransactionTrait<Transaction = sea_orm::DatabaseTransaction>
     ),
    query: &str,
    limit: u32,
) -> Result<Vec<SearchResult>, DbErr> {
    let Some(match_query) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let txn = current_search_index_snapshot(db).await?;
    let rows = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            SEARCH_RANK_SQL,
            [Value::from(match_query.clone()), Value::from(limit as i64)],
        ))
        .await?;
    let text_query = SearchTextQuery::new(query);
    let mut search_rows = Vec::with_capacity(rows.len());
    for row in rows {
        let item_type: String = row.try_get("", "item_type")?;
        let rowid: i64 = row.try_get("", "search_rowid")?;
        let detail = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "SELECT highlight(search_index, 4, char(1), char(2)) AS highlighted_title, \
             snippet(search_index, 5, char(1), char(2), '...', 18) AS snippet, \
             highlight(search_index, 5, char(1), char(2)) AS highlighted_body \
             FROM search_index WHERE search_index MATCH ? AND rowid = ?",
                [Value::from(match_query.clone()), Value::from(rowid)],
            ))
            .await?
            .ok_or_else(|| DbErr::RecordNotFound("ranked search document".into()))?;
        let highlighted_body: String = detail.try_get("", "highlighted_body")?;
        let (body, markers) = unmark_search_body(&highlighted_body);
        let match_range = text_query
            .best_range(&body)
            .filter(|candidate| {
                markers
                    .iter()
                    .any(|marker| candidate.start < marker.end && marker.start < candidate.end)
            })
            .or_else(|| markers.first().cloned());
        let (preview, preview_start) = search_body_excerpt(&body, &markers, match_range.as_ref());
        let is_note = item_type == "note";
        search_rows.push(SearchRow {
            item_type,
            item_id: row.try_get("", "item_id")?,
            open_id: row.try_get("", "open_id")?,
            project_id: row.try_get("", "project_id")?,
            title: row.try_get("", "title")?,
            highlighted_title: detail.try_get("", "highlighted_title")?,
            snippet: detail.try_get("", "snippet")?,
            preview,
            match_range: match_range
                .filter(|_| is_note)
                .map(|range| (range.start, range.end)),
            preview_source_offset: is_note.then_some(preview_start),
        });
    }

    let parent_titles = load_search_parent_titles(&txn, &search_rows).await?;

    let mut results = Vec::with_capacity(search_rows.len());
    for row in search_rows {
        let kind = match row.item_type.as_str() {
            "note" => SearchResultKind::Note,
            "board" => SearchResultKind::Board,
            "card" => SearchResultKind::Card,
            "entry" => SearchResultKind::Entry,
            _ => continue,
        };

        let parent_title = match &kind {
            SearchResultKind::Card => parent_titles.get(&("card", row.item_id)).cloned(),
            SearchResultKind::Entry => parent_titles.get(&("entry", row.item_id)).cloned(),
            SearchResultKind::Note | SearchResultKind::Board => None,
        };
        results.push(SearchResult {
            kind,
            item_id: row.item_id as u32,
            open_id: row.open_id as u32,
            project_id: row.project_id.map(|id| id as u32),
            match_range: row.match_range,
            preview_source_offset: row.preview_source_offset,
            parent_title,
            title: row.title,
            highlighted_title: row.highlighted_title,
            snippet: row.snippet,
            preview: row.preview,
        });
    }

    txn.commit().await?;
    Ok(results)
}

fn unmark_search_body(marked: &str) -> (String, Vec<std::ops::Range<usize>>) {
    let mut body = String::with_capacity(marked.len());
    let mut markers = Vec::new();
    let mut start = None;
    for ch in marked.chars() {
        match ch {
            '\u{1}' => start = Some(body.len()),
            '\u{2}' => {
                if let Some(start) = start.take() {
                    markers.push(start..body.len());
                }
            }
            _ => body.push(ch),
        }
    }
    (body, markers)
}

fn search_body_excerpt(
    body: &str,
    markers: &[std::ops::Range<usize>],
    target: Option<&std::ops::Range<usize>>,
) -> (String, usize) {
    let anchor = target.map(|range| range.start).unwrap_or(0);
    let start = body[..anchor]
        .char_indices()
        .rev()
        .nth(SEARCH_PREVIEW_LOOKBACK as usize - 1)
        .map(|(offset, _)| offset)
        .unwrap_or(0);

    let end = body[start..]
        .char_indices()
        .nth(SEARCH_PREVIEW_CHARS as usize)
        .map(|(offset, _)| start + offset)
        .unwrap_or(body.len())
        .max(target.map(|range| range.end).unwrap_or(0));

    let mut preview = String::with_capacity(end - start);
    let mut cursor = start;
    for marker in markers
        .iter()
        .filter(|range| range.start < end && range.end > start)
    {
        let marker_start = marker.start.max(start);
        let marker_end = marker.end.min(end);
        preview.push_str(&body[cursor..marker_start]);
        preview.push('\u{1}');
        preview.push_str(&body[marker_start..marker_end]);
        preview.push('\u{2}');
        cursor = marker_end;
    }
    preview.push_str(&body[cursor..end]);
    (preview, start)
}

async fn load_search_parent_titles(
    db: &impl ConnectionTrait,
    search_rows: &[SearchRow],
) -> Result<HashMap<(&'static str, i64), String>, DbErr> {
    let card_ids = search_rows
        .iter()
        .filter(|row| row.item_type == "card")
        .map(|row| row.item_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();

    let entry_ids = search_rows
        .iter()
        .filter(|row| row.item_type == "entry")
        .map(|row| row.item_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();

    let mut parent_titles = HashMap::with_capacity(card_ids.len() + entry_ids.len());

    for batch in card_ids.chunks(SEARCH_PARENT_LOOKUP_BATCH_SIZE) {
        let placeholders = std::iter::repeat_n("?", batch.len())
            .collect::<Vec<_>>()
            .join(", ");

        let sql = format!(
            "SELECT card.id AS item_id, board.title AS board_title \
             FROM card \
             JOIN board ON board.id = card.board_id \
             LEFT JOIN project ON project.id = board.project_id \
                 AND project.archived = 0 AND project.deleted_at IS NULL \
             WHERE card.id IN ({placeholders}) \
                 AND card.deleted_at IS NULL \
                 AND board.deleted_at IS NULL \
                 AND (board.project_id IS NULL OR project.id IS NOT NULL)"
        );

        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                sql,
                batch.iter().copied().map(Value::from),
            ))
            .await?;

        for row in rows {
            parent_titles.insert(
                ("card", row.try_get("", "item_id")?),
                row.try_get("", "board_title")?,
            );
        }
    }

    for batch in entry_ids.chunks(SEARCH_PARENT_LOOKUP_BATCH_SIZE) {
        let placeholders = std::iter::repeat_n("?", batch.len())
            .collect::<Vec<_>>()
            .join(", ");

        let sql = format!(
            "SELECT entry.id AS item_id, board.title AS board_title, card.title AS list_title \
             FROM entry \
             JOIN card ON card.id = entry.card_id \
             JOIN board ON board.id = card.board_id \
             LEFT JOIN project ON project.id = board.project_id \
                 AND project.archived = 0 AND project.deleted_at IS NULL \
             WHERE entry.id IN ({placeholders}) \
                 AND entry.deleted_at IS NULL \
                 AND card.deleted_at IS NULL \
                 AND board.deleted_at IS NULL \
                 AND (board.project_id IS NULL OR project.id IS NOT NULL)"
        );

        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Sqlite,
                sql,
                batch.iter().copied().map(Value::from),
            ))
            .await?;

        for row in rows {
            let item_id = row.try_get("", "item_id")?;
            let board_title: String = row.try_get("", "board_title")?;
            let list_title: String = row.try_get("", "list_title")?;
            parent_titles.insert(("entry", item_id), format!("{board_title} / {list_title}"));
        }
    }

    Ok(parent_titles)
}

const SEARCH_RANK_SQL: &str = r"WITH matched AS (
            SELECT
                search_index.rowid AS search_rowid,
                item_type,
                item_id,
                parent_id,
                project_id,
                title,
                bm25(search_index) AS relevance,
                instr(highlight(search_index, 4, char(1), char(2)), char(1)) > 0 AS title_match
            FROM search_index
            WHERE search_index MATCH ?
        ), deduplicated AS (
            SELECT candidate.*
            FROM matched AS candidate
            WHERE NOT (
                (candidate.item_type = 'card'
                    AND candidate.title_match = 0
                    AND EXISTS (
                        SELECT 1
                        FROM matched AS descendant
                        JOIN entry AS nested_entry
                            ON nested_entry.id = descendant.item_id
                        WHERE descendant.item_type = 'entry'
                            AND nested_entry.card_id = candidate.item_id
                    ))
                OR (candidate.item_type = 'board'
                    AND candidate.title_match = 0
                    AND EXISTS (
                        SELECT 1
                        FROM matched AS descendant
                        WHERE descendant.item_type IN ('card', 'entry')
                            AND descendant.parent_id = candidate.item_id
                    ))
            )
        ) SELECT *, COALESCE(parent_id, item_id) AS open_id FROM deduplicated ORDER BY relevance, search_rowid LIMIT ?";

fn search_card_body(title: &str, entries: Option<&[EntrySearchSource]>) -> String {
    let mut body = String::with_capacity(search_card_body_capacity(title, entries));
    append_search_card_body(&mut body, title, entries);
    body
}

fn append_search_card_body(body: &mut String, title: &str, entries: Option<&[EntrySearchSource]>) {
    body.push_str("## ");
    body.push_str(title);

    if let Some(entries) = entries {
        for entry in entries {
            body.push_str("\n- ");
            body.push_str(&entry.title);

            if !entry.description.trim().is_empty() {
                body.push_str(": ");
                body.push_str(&entry.description);
            }
        }
    }
}

fn search_board_body(
    cards: &[(i64, i64, String, i32)],
    board_cards: Option<&[CardSearchSource]>,
    entries_by_card: &HashMap<i64, Vec<EntrySearchSource>>,
) -> String {
    let Some(board_cards) = board_cards else {
        return String::new();
    };

    let mut body = String::with_capacity(
        board_cards
            .iter()
            .map(|card| {
                let (card_id, _, card_title, _) = &cards[card.index];
                search_card_body_capacity(
                    card_title,
                    entries_by_card.get(card_id).map(Vec::as_slice),
                ) + 2
            })
            .sum::<usize>()
            .saturating_sub(2),
    );

    for (index, card) in board_cards.iter().enumerate() {
        if index > 0 {
            body.push_str("\n\n");
        }

        let (card_id, _, card_title, _) = &cards[card.index];
        append_search_card_body(
            &mut body,
            card_title,
            entries_by_card.get(card_id).map(Vec::as_slice),
        );
    }

    body
}

fn search_card_body_capacity(title: &str, entries: Option<&[EntrySearchSource]>) -> usize {
    let entries_capacity = entries
        .map(|entries| {
            entries
                .iter()
                .map(|entry| {
                    let description_capacity = if entry.description.trim().is_empty() {
                        0
                    } else {
                        2 + entry.description.len()
                    };

                    3 + entry.title.len() + description_capacity
                })
                .sum::<usize>()
        })
        .unwrap_or(0);

    3 + title.len() + entries_capacity
}

fn fts_query(query: &str) -> Option<String> {
    let raw_terms = text_match::word_spans(query)
        .map(|range| &query[range])
        .collect::<Vec<_>>();

    let multi_term = raw_terms.len() > 1;
    let last_term_index = raw_terms.len().saturating_sub(1);
    let mut terms = raw_terms
        .iter()
        .enumerate()
        .filter_map(|(index, term)| fts_query_term(term, multi_term, index == last_term_index))
        .collect::<Vec<_>>();

    if terms.is_empty() {
        terms = raw_terms.iter().map(|term| format!("\"{term}\"")).collect();
    }

    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

fn fts_query_term(term: &str, multi_term: bool, is_last_term: bool) -> Option<String> {
    let char_count = term.chars().count();

    if multi_term && char_count == 1 {
        return None;
    }

    if multi_term && char_count <= 2 && !is_last_term {
        Some(format!("\"{term}\""))
    } else {
        Some(format!("\"{term}\"*"))
    }
}

struct SearchDocument {
    item_type: &'static str,
    item_id: i64,
    parent_id: Option<i64>,
    project_id: Option<i64>,
    title: String,
    body: String,
}

struct SearchRow {
    item_type: String,
    item_id: i64,
    open_id: i64,
    project_id: Option<i64>,
    title: String,
    highlighted_title: String,
    snippet: String,
    preview: String,
    match_range: Option<(usize, usize)>,
    preview_source_offset: Option<usize>,
}

struct EntrySearchSource {
    id: i64,
    title: String,
    description: String,
    position: i32,
}

struct CardSearchSource {
    index: usize,
    id: i64,
}

async fn insert_search_documents(
    db: &impl ConnectionTrait,
    documents: impl IntoIterator<Item = SearchDocument>,
) -> Result<(), DbErr> {
    let mut chunk = Vec::with_capacity(SEARCH_INSERT_DOCUMENT_LIMIT);
    let mut chunk_body_bytes = 0;

    for document in documents {
        if should_flush_search_document_chunk(chunk.len(), chunk_body_bytes, document.body.len()) {
            insert_search_document_chunk(db, &mut chunk).await?;
            chunk_body_bytes = 0;
        }

        chunk_body_bytes = chunk_body_bytes.saturating_add(document.body.len());
        chunk.push(document);
    }

    if !chunk.is_empty() {
        insert_search_document_chunk(db, &mut chunk).await?;
    }

    Ok(())
}

fn should_flush_search_document_chunk(
    current_documents: usize,
    current_body_bytes: usize,
    next_body_bytes: usize,
) -> bool {
    current_documents > 0
        && (current_documents >= SEARCH_INSERT_DOCUMENT_LIMIT
            || current_body_bytes.saturating_add(next_body_bytes) > SEARCH_INSERT_BODY_BUDGET)
}

async fn insert_search_document_chunk(
    db: &impl ConnectionTrait,
    chunk: &mut Vec<SearchDocument>,
) -> Result<(), DbErr> {
    let placeholders = std::iter::repeat_n("(?, ?, ?, ?, ?, ?)", chunk.len())
        .collect::<Vec<_>>()
        .join(", ");

    let sql = format!(
        "INSERT INTO search_index
                 (item_type, item_id, parent_id, project_id, title, body)
              VALUES {placeholders}"
    );

    let mut values: Vec<Value> = Vec::with_capacity(chunk.len() * 6);

    for doc in chunk.drain(..) {
        values.push(doc.item_type.into());
        values.push(doc.item_id.into());
        values.push(doc.parent_id.into());
        values.push(doc.project_id.into());
        values.push(doc.title.into());
        values.push(doc.body.into());
    }

    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        sql,
        values,
    ))
    .await?;

    Ok(())
}

pub async fn delete_search_item(
    db: &impl ConnectionTrait,
    item_type: &str,
    item_id: u32,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = ? AND item_id = ?",
        [
            Value::from(item_type.to_string()),
            Value::from(item_id as i64),
        ],
    ))
    .await?;
    Ok(())
}

pub async fn remove_note_from_index(db: &impl ConnectionTrait, note_id: u32) -> Result<(), DbErr> {
    delete_search_item(db, "note", note_id).await
}

pub async fn remove_board_subtree_from_index(
    db: &impl ConnectionTrait,
    board_id: u32,
) -> Result<(), DbErr> {
    delete_board_search_documents(db, board_id as i64).await
}

pub async fn remove_card_subtree_from_index(
    db: &impl ConnectionTrait,
    card_id: u32,
) -> Result<(), DbErr> {
    let board_id = card_board_id(db, card_id as i64).await?;
    delete_card_search_documents(db, card_id as i64).await?;
    if let Some(board_id) = board_id {
        refresh_board_search_document(db, board_id).await?;
    }
    Ok(())
}

pub async fn remove_entry_from_index(
    db: &impl ConnectionTrait,
    entry_id: u32,
) -> Result<(), DbErr> {
    let parents = entry_parent_ids(db, entry_id as i64).await?;
    delete_search_item(db, "entry", entry_id).await?;
    if let Some((card_id, board_id)) = parents {
        refresh_card_search_document(db, card_id).await?;
        refresh_board_search_document(db, board_id).await?;
    }
    Ok(())
}

pub async fn remove_project_subtree_from_index(
    db: &impl ConnectionTrait,
    project_id: u32,
) -> Result<(), DbErr> {
    delete_project_search_documents(db, project_id as i64).await
}

pub async fn index_restored_note(db: &impl ConnectionTrait, note_id: u32) -> Result<(), DbErr> {
    delete_search_item(db, "note", note_id).await?;
    if let Some(document) = visible_note_search_document(db, note_id as i64).await? {
        insert_search_documents(db, [document]).await?;
    }
    Ok(())
}

pub async fn index_restored_board_subtree(
    db: &impl ConnectionTrait,
    board_id: u32,
) -> Result<(), DbErr> {
    delete_board_search_documents(db, board_id as i64).await?;
    index_visible_board_subtree(db, board_id as i64).await
}

pub async fn index_restored_card_subtree(
    db: &impl ConnectionTrait,
    card_id: u32,
) -> Result<(), DbErr> {
    delete_card_search_documents(db, card_id as i64).await?;
    index_visible_card_subtree(db, card_id as i64).await
}

pub async fn index_restored_entry(db: &impl ConnectionTrait, entry_id: u32) -> Result<(), DbErr> {
    delete_search_item(db, "entry", entry_id).await?;
    if let Some((document, card_id, board_id)) =
        visible_entry_search_document(db, entry_id as i64).await?
    {
        insert_search_documents(db, [document]).await?;
        refresh_card_search_document(db, card_id).await?;
        refresh_board_search_document(db, board_id).await?;
    }
    Ok(())
}

pub async fn index_restored_project_subtree(
    db: &impl ConnectionTrait,
    project_id: u32,
) -> Result<(), DbErr> {
    delete_project_search_documents(db, project_id as i64).await?;
    index_visible_project_subtree(db, project_id as i64).await
}

async fn delete_board_search_documents(
    db: &impl ConnectionTrait,
    board_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'board' AND item_id = ?",
        [Value::from(board_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'card' AND item_id IN (SELECT id FROM card WHERE board_id = ?)",
        [Value::from(board_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'entry' AND item_id IN (SELECT e.id FROM entry e JOIN card c ON c.id = e.card_id WHERE c.board_id = ?)",
        [Value::from(board_id)],
    ))
    .await?;
    Ok(())
}

async fn delete_card_search_documents(
    db: &impl ConnectionTrait,
    card_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'card' AND item_id = ?",
        [Value::from(card_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'entry' AND item_id IN (SELECT id FROM entry WHERE card_id = ?)",
        [Value::from(card_id)],
    ))
    .await?;
    Ok(())
}

async fn delete_project_search_documents(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'note' AND item_id IN (SELECT id FROM note WHERE project_id = ?)",
        [Value::from(project_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'board' AND item_id IN (SELECT id FROM board WHERE project_id = ?)",
        [Value::from(project_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'card' AND item_id IN (SELECT c.id FROM card c JOIN board b ON b.id = c.board_id WHERE b.project_id = ?)",
        [Value::from(project_id)],
    ))
    .await?;
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'entry' AND item_id IN (SELECT e.id FROM entry e JOIN card c ON c.id = e.card_id JOIN board b ON b.id = c.board_id WHERE b.project_id = ?)",
        [Value::from(project_id)],
    ))
    .await?;
    Ok(())
}

async fn card_board_id(db: &impl ConnectionTrait, card_id: i64) -> Result<Option<i64>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT board_id FROM card WHERE id = ?",
            [Value::from(card_id)],
        ))
        .await?;

    match row {
        Some(row) => Ok(Some(row.try_get::<i64>("", "board_id")?)),
        None => Ok(None),
    }
}

async fn entry_parent_ids(
    db: &impl ConnectionTrait,
    entry_id: i64,
) -> Result<Option<(i64, i64)>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT e.card_id AS card_id, c.board_id AS board_id FROM entry e JOIN card c ON c.id = e.card_id WHERE e.id = ?",
            [Value::from(entry_id)],
        ))
        .await?;

    match row {
        Some(row) => Ok(Some((
            row.try_get::<i64>("", "card_id")?,
            row.try_get::<i64>("", "board_id")?,
        ))),
        None => Ok(None),
    }
}

async fn visible_note_search_document(
    db: &impl ConnectionTrait,
    note_id: i64,
) -> Result<Option<SearchDocument>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, project_id, title, cached_content FROM note WHERE id = ? AND deleted_at IS NULL AND (project_id IS NULL OR project_id IN (SELECT id FROM project WHERE deleted_at IS NULL))",
            [Value::from(note_id)],
        ))
        .await?;

    match row {
        Some(row) => Ok(Some(SearchDocument {
            item_type: "note",
            item_id: row.try_get::<i64>("", "id")?,
            parent_id: Some(note_id),
            project_id: row.try_get::<Option<i64>>("", "project_id")?,
            title: row.try_get::<String>("", "title")?,
            body: row.try_get::<String>("", "cached_content")?,
        })),
        None => Ok(None),
    }
}

async fn visible_entry_search_document(
    db: &impl ConnectionTrait,
    entry_id: i64,
) -> Result<Option<(SearchDocument, i64, i64)>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT e.id AS id, e.title AS title, e.description AS description, c.id AS card_id, c.board_id AS board_id, b.project_id AS project_id FROM entry e JOIN card c ON c.id = e.card_id JOIN board b ON b.id = c.board_id LEFT JOIN project p ON p.id = b.project_id WHERE e.id = ? AND e.deleted_at IS NULL AND e.archived = 0 AND c.deleted_at IS NULL AND b.deleted_at IS NULL AND (b.project_id IS NULL OR p.deleted_at IS NULL)",
            [Value::from(entry_id)],
        ))
        .await?;

    match row {
        Some(row) => {
            let board_id: i64 = row.try_get("", "board_id")?;
            let card_id: i64 = row.try_get("", "card_id")?;
            Ok(Some((
                SearchDocument {
                    item_type: "entry",
                    item_id: row.try_get("", "id")?,
                    parent_id: Some(board_id),
                    project_id: row.try_get("", "project_id")?,
                    title: row.try_get("", "title")?,
                    body: row.try_get("", "description")?,
                },
                card_id,
                board_id,
            )))
        }
        None => Ok(None),
    }
}

async fn board_search_body(
    db: &impl ConnectionTrait,
    board_id: i64,
) -> Result<Option<(String, Option<i64>, String)>, DbErr> {
    let board = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, project_id, title FROM board WHERE id = ? AND deleted_at IS NULL AND (project_id IS NULL OR project_id IN (SELECT id FROM project WHERE deleted_at IS NULL))",
            [Value::from(board_id)],
        ))
        .await?;

    let board = match board {
        Some(board) => board,
        None => return Ok(None),
    };
    let project_id: Option<i64> = board.try_get("", "project_id")?;
    let title: String = board.try_get("", "title")?;

    let card_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, board_id, title, position FROM card WHERE board_id = ? AND deleted_at IS NULL ORDER BY position ASC, id ASC",
            [Value::from(board_id)],
        ))
        .await?;

    let mut cards = Vec::with_capacity(card_rows.len());
    for row in card_rows {
        cards.push((
            row.try_get::<i64>("", "id")?,
            row.try_get::<i64>("", "board_id")?,
            row.try_get::<String>("", "title")?,
            row.try_get::<i32>("", "position")?,
        ));
    }

    let entries_by_card = entries_by_card_for_board(db, board_id).await?;
    let sources = cards
        .iter()
        .enumerate()
        .map(|(index, (id, _, _, _))| CardSearchSource { index, id: *id })
        .collect::<Vec<_>>();

    let mut ordered_sources = sources;
    ordered_sources.sort_by_key(|card| {
        let (_, _, _, position) = cards[card.index];
        (position, card.id)
    });
    let body = search_board_body(&cards, Some(ordered_sources.as_slice()), &entries_by_card);
    Ok(Some((title, project_id, body)))
}

async fn entries_by_card_for_board(
    db: &impl ConnectionTrait,
    board_id: i64,
) -> Result<HashMap<i64, Vec<EntrySearchSource>>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT e.id AS id, e.card_id AS card_id, e.title AS title, e.description AS description, e.position AS position FROM entry e WHERE e.deleted_at IS NULL AND e.archived = 0 AND e.card_id IN (SELECT id FROM card WHERE board_id = ? AND deleted_at IS NULL) ORDER BY e.position ASC, e.id ASC",
            [Value::from(board_id)],
        ))
        .await?;

    let mut entries_by_card: HashMap<i64, Vec<EntrySearchSource>> = HashMap::new();
    for row in rows {
        let card_id: i64 = row.try_get("", "card_id")?;
        entries_by_card
            .entry(card_id)
            .or_default()
            .push(EntrySearchSource {
                id: row.try_get("", "id")?,
                title: row.try_get("", "title")?,
                description: row.try_get("", "description")?,
                position: row.try_get("", "position")?,
            });
    }
    for entries in entries_by_card.values_mut() {
        entries.sort_by_key(|entry| (entry.position, entry.id));
    }
    Ok(entries_by_card)
}

async fn refresh_board_search_document(
    db: &impl ConnectionTrait,
    board_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'board' AND item_id = ?",
        [Value::from(board_id)],
    ))
    .await?;
    if let Some((title, project_id, body)) = board_search_body(db, board_id).await? {
        insert_search_documents(
            db,
            [SearchDocument {
                item_type: "board",
                item_id: board_id,
                parent_id: Some(board_id),
                project_id,
                title,
                body,
            }],
        )
        .await?;
    }
    Ok(())
}

async fn refresh_card_search_document(
    db: &impl ConnectionTrait,
    card_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Sqlite,
        "DELETE FROM search_index WHERE item_type = 'card' AND item_id = ?",
        [Value::from(card_id)],
    ))
    .await?;
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT c.id AS id, c.board_id AS board_id, c.title AS title, b.project_id AS project_id FROM card c JOIN board b ON b.id = c.board_id LEFT JOIN project p ON p.id = b.project_id WHERE c.id = ? AND c.deleted_at IS NULL AND b.deleted_at IS NULL AND (b.project_id IS NULL OR p.deleted_at IS NULL)",
            [Value::from(card_id)],
        ))
        .await?;
    let row = match row {
        Some(row) => row,
        None => return Ok(()),
    };
    let board_id: i64 = row.try_get("", "board_id")?;
    let project_id: Option<i64> = row.try_get("", "project_id")?;
    let title: String = row.try_get("", "title")?;
    let entry_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, title, description, position FROM entry WHERE card_id = ? AND deleted_at IS NULL AND archived = 0 ORDER BY position ASC, id ASC",
            [Value::from(card_id)],
        ))
        .await?;
    let mut entries = Vec::with_capacity(entry_rows.len());
    for row in entry_rows {
        entries.push(EntrySearchSource {
            id: row.try_get("", "id")?,
            title: row.try_get("", "title")?,
            description: row.try_get("", "description")?,
            position: row.try_get("", "position")?,
        });
    }
    entries.sort_by_key(|entry| (entry.position, entry.id));
    let body = search_card_body(&title, Some(entries.as_slice()));
    insert_search_documents(
        db,
        [SearchDocument {
            item_type: "card",
            item_id: card_id,
            parent_id: Some(board_id),
            project_id,
            title,
            body,
        }],
    )
    .await?;
    Ok(())
}

async fn index_visible_board_subtree(
    db: &impl ConnectionTrait,
    board_id: i64,
) -> Result<(), DbErr> {
    let board = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, project_id, title FROM board WHERE id = ? AND deleted_at IS NULL AND (project_id IS NULL OR project_id IN (SELECT id FROM project WHERE deleted_at IS NULL))",
            [Value::from(board_id)],
        ))
        .await?;
    let board = match board {
        Some(board) => board,
        None => return Ok(()),
    };
    let project_id: Option<i64> = board.try_get("", "project_id")?;
    let title: String = board.try_get("", "title")?;

    let card_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, board_id, title, position FROM card WHERE board_id = ? AND deleted_at IS NULL ORDER BY position ASC, id ASC",
            [Value::from(board_id)],
        ))
        .await?;
    let mut cards = Vec::with_capacity(card_rows.len());
    for row in card_rows {
        cards.push((
            row.try_get::<i64>("", "id")?,
            row.try_get::<i64>("", "board_id")?,
            row.try_get::<String>("", "title")?,
            row.try_get::<i32>("", "position")?,
        ));
    }
    let entries_by_card = entries_by_card_for_board(db, board_id).await?;
    let sources = cards
        .iter()
        .enumerate()
        .map(|(index, (id, _, _, _))| CardSearchSource { index, id: *id })
        .collect::<Vec<_>>();
    let mut ordered_sources = sources;
    ordered_sources.sort_by_key(|card| {
        let (_, _, _, position) = cards[card.index];
        (position, card.id)
    });
    let board_body = search_board_body(&cards, Some(ordered_sources.as_slice()), &entries_by_card);
    insert_search_documents(
        db,
        [SearchDocument {
            item_type: "board",
            item_id: board_id,
            parent_id: Some(board_id),
            project_id,
            title,
            body: board_body,
        }],
    )
    .await?;

    for (card_id, _, card_title, _) in &cards {
        let entries = entries_by_card.get(card_id).map(Vec::as_slice);
        let body = search_card_body(card_title, entries);
        insert_search_documents(
            db,
            [SearchDocument {
                item_type: "card",
                item_id: *card_id,
                parent_id: Some(board_id),
                project_id,
                title: card_title.clone(),
                body,
            }],
        )
        .await?;
    }

    for entries in entries_by_card.values() {
        for entry in entries {
            insert_search_documents(
                db,
                [SearchDocument {
                    item_type: "entry",
                    item_id: entry.id,
                    parent_id: Some(board_id),
                    project_id,
                    title: entry.title.clone(),
                    body: entry.description.clone(),
                }],
            )
            .await?;
        }
    }
    Ok(())
}

async fn index_visible_card_subtree(db: &impl ConnectionTrait, card_id: i64) -> Result<(), DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT c.id AS id, c.board_id AS board_id, c.title AS title, b.project_id AS project_id FROM card c JOIN board b ON b.id = c.board_id LEFT JOIN project p ON p.id = b.project_id WHERE c.id = ? AND c.deleted_at IS NULL AND b.deleted_at IS NULL AND (b.project_id IS NULL OR p.deleted_at IS NULL)",
            [Value::from(card_id)],
        ))
        .await?;
    let row = match row {
        Some(row) => row,
        None => return Ok(()),
    };
    let board_id: i64 = row.try_get("", "board_id")?;
    let project_id: Option<i64> = row.try_get("", "project_id")?;
    let title: String = row.try_get("", "title")?;
    let entry_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, title, description, position FROM entry WHERE card_id = ? AND deleted_at IS NULL AND archived = 0 ORDER BY position ASC, id ASC",
            [Value::from(card_id)],
        ))
        .await?;
    let mut entries = Vec::with_capacity(entry_rows.len());
    for row in entry_rows {
        entries.push(EntrySearchSource {
            id: row.try_get("", "id")?,
            title: row.try_get("", "title")?,
            description: row.try_get("", "description")?,
            position: row.try_get("", "position")?,
        });
    }
    entries.sort_by_key(|entry| (entry.position, entry.id));
    let card_body = search_card_body(&title, Some(entries.as_slice()));
    insert_search_documents(
        db,
        [SearchDocument {
            item_type: "card",
            item_id: card_id,
            parent_id: Some(board_id),
            project_id,
            title,
            body: card_body,
        }],
    )
    .await?;
    for entry in &entries {
        insert_search_documents(
            db,
            [SearchDocument {
                item_type: "entry",
                item_id: entry.id,
                parent_id: Some(board_id),
                project_id,
                title: entry.title.clone(),
                body: entry.description.clone(),
            }],
        )
        .await?;
    }
    refresh_board_search_document(db, board_id).await
}

async fn index_visible_project_subtree(
    db: &impl ConnectionTrait,
    project_id: i64,
) -> Result<(), DbErr> {
    let project = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id FROM project WHERE id = ? AND deleted_at IS NULL",
            [Value::from(project_id)],
        ))
        .await?;
    if project.is_none() {
        return Ok(());
    }

    let note_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id, project_id, title, cached_content FROM note WHERE project_id = ? AND deleted_at IS NULL",
            [Value::from(project_id)],
        ))
        .await?;
    for row in note_rows {
        let id: i64 = row.try_get("", "id")?;
        insert_search_documents(
            db,
            [SearchDocument {
                item_type: "note",
                item_id: id,
                parent_id: Some(id),
                project_id: row.try_get("", "project_id")?,
                title: row.try_get("", "title")?,
                body: row.try_get("", "cached_content")?,
            }],
        )
        .await?;
    }

    let board_rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT id FROM board WHERE project_id = ? AND deleted_at IS NULL",
            [Value::from(project_id)],
        ))
        .await?;
    for row in board_rows {
        let board_id: i64 = row.try_get("", "id")?;
        index_visible_board_subtree(db, board_id).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use super::{
        SEARCH_INSERT_BODY_BUDGET, SEARCH_SOURCE_PAGE_LIMIT, SearchResultKind, fts_query,
        rebuild_search_index, search_workspace, should_flush_search_document_chunk,
    };
    use crate::test_alloc;
    use anyhow::{Context as _, Result};
    use entity::{board, card, entry, note, project};
    use migration::{Migrator, MigratorTrait};
    use sea_orm::{
        ActiveModelTrait, ActiveValue::Set, ConnectionTrait, Database, DbBackend, MockDatabase,
        Value,
    };

    fn clean_search_revision_row() -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("source_revision".to_string(), Value::from(0_i64)),
            ("indexed_revision".to_string(), Value::from(0_i64)),
        ])
    }

    #[test]
    fn search_insert_batches_cap_accumulated_large_bodies() {
        let document_body = SEARCH_INSERT_BODY_BUDGET / 2 + 1;

        assert!(!should_flush_search_document_chunk(0, 0, document_body));
        assert!(should_flush_search_document_chunk(
            1,
            document_body,
            document_body
        ));
        assert!(!should_flush_search_document_chunk(
            0,
            0,
            SEARCH_INSERT_BODY_BUDGET + 1
        ));
    }

    #[tokio::test]
    async fn streamed_rebuild_preserves_search_documents() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let project = project::ActiveModel {
            name: Set("Search proof".to_string()),
            archived: Set(false),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        note::ActiveModel {
            id: Set(1),
            title: Set("Note title".to_string()),
            project_id: Set(Some(project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("Note body".to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        board::ActiveModel {
            id: Set(1),
            title: Set("Board title".to_string()),
            project_id: Set(Some(project.id)),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        card::ActiveModel {
            id: Set(1),
            title: Set("List title".to_string()),
            board_id: Set(1),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        entry::ActiveModel {
            id: Set(1),
            title: Set("Entry title".to_string()),
            description: Set("Entry description".to_string()),
            card_id: Set(1),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        let deleted_project = project::ActiveModel {
            name: Set("Deleted search hierarchy".to_string()),
            archived: Set(false),
            position: Set(1),
            deleted_at: Set(Some(1)),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        note::ActiveModel {
            id: Set(2),
            title: Set("Excluded note".to_string()),
            project_id: Set(Some(deleted_project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("Excluded body".to_string()),
            file_missing_since: Set(None),
            created_at: Set(2),
            updated_at: Set(2),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        board::ActiveModel {
            id: Set(2),
            title: Set("Excluded board".to_string()),
            project_id: Set(Some(deleted_project.id)),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        card::ActiveModel {
            id: Set(2),
            title: Set("Excluded list".to_string()),
            board_id: Set(2),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        entry::ActiveModel {
            id: Set(2),
            title: Set("Excluded entry".to_string()),
            description: Set("Excluded description".to_string()),
            card_id: Set(2),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        rebuild_search_index(&db).await?;

        let rows = db
            .query_all_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Sqlite,
                "SELECT item_type, title, body FROM search_index ORDER BY rowid",
            ))
            .await?;
        let documents = rows
            .into_iter()
            .map(|row| {
                Ok::<_, sea_orm::DbErr>((
                    row.try_get::<String>("", "item_type")?,
                    row.try_get::<String>("", "title")?,
                    row.try_get::<String>("", "body")?,
                ))
            })
            .collect::<std::result::Result<Vec<_>, _>>()?;

        assert_eq!(
            documents,
            vec![
                (
                    "note".to_string(),
                    "Note title".to_string(),
                    "Note body".to_string(),
                ),
                (
                    "board".to_string(),
                    "Board title".to_string(),
                    "## List title\n- Entry title: Entry description".to_string(),
                ),
                (
                    "card".to_string(),
                    "List title".to_string(),
                    "## List title\n- Entry title: Entry description".to_string(),
                ),
                (
                    "entry".to_string(),
                    "Entry title".to_string(),
                    "Entry description".to_string(),
                ),
            ]
        );

        let results = search_workspace(&db, "title", 16).await?;
        let list = results
            .iter()
            .find(|result| result.kind == SearchResultKind::Card)
            .context("list search result")?;
        assert_eq!(list.item_id, 1);
        assert_eq!(list.parent_title.as_deref(), Some("Board title"));
        let card = results
            .iter()
            .find(|result| result.kind == SearchResultKind::Entry)
            .context("card search result")?;
        assert_eq!(card.item_id, 1);
        assert_eq!(
            card.parent_title.as_deref(),
            Some("Board title / List title")
        );

        Ok(())
    }

    #[tokio::test]
    async fn streamed_rebuild_preserves_documents_across_source_pages() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        const ITEM_COUNT: i64 = SEARCH_SOURCE_PAGE_LIMIT as i64 + 1;
        board::ActiveModel {
            id: Set(1),
            title: Set("Page boundary board".to_string()),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        for id in 1..=ITEM_COUNT {
            note::ActiveModel {
                id: Set(id),
                title: Set(format!("Page note {id}")),
                project_id: Set(None),
                file_path: Set(None),
                file_managed_by_app: Set(false),
                cached_content: Set(format!("note boundary marker {id}")),
                file_missing_since: Set(None),
                created_at: Set(id),
                updated_at: Set(id),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            card::ActiveModel {
                id: Set(id),
                title: Set(format!("Page card {id}")),
                board_id: Set(1),
                position: Set(id as i32),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            entry::ActiveModel {
                id: Set(id),
                title: Set(format!("Page entry {id}")),
                description: Set(format!("entry boundary marker {id}")),
                card_id: Set(id),
                position: Set(0),
                ..Default::default()
            }
            .insert(&db)
            .await?;
        }

        for _ in 0..2 {
            rebuild_search_index(&db).await?;
            let rows = db
                .query_all_raw(sea_orm::Statement::from_string(
                    sea_orm::DbBackend::Sqlite,
                    "SELECT item_type, COUNT(*) AS document_count, COUNT(DISTINCT item_id) AS unique_count \
                     FROM search_index GROUP BY item_type",
                ))
                .await?;
            let mut index_counts = HashMap::new();
            for row in rows {
                index_counts.insert(
                    row.try_get::<String>("", "item_type")?,
                    (
                        row.try_get::<i64>("", "document_count")?,
                        row.try_get::<i64>("", "unique_count")?,
                    ),
                );
            }

            assert_eq!(index_counts.get("note"), Some(&(ITEM_COUNT, ITEM_COUNT)));
            assert_eq!(index_counts.get("board"), Some(&(1, 1)));
            assert_eq!(index_counts.get("card"), Some(&(ITEM_COUNT, ITEM_COUNT)));
            assert_eq!(index_counts.get("entry"), Some(&(ITEM_COUNT, ITEM_COUNT)));
        }

        let results = search_workspace(&db, "boundary marker 129", 20).await?;
        assert!(results.iter().any(|result| {
            result.kind == SearchResultKind::Entry && result.item_id == ITEM_COUNT as u32
        }));

        Ok(())
    }

    #[tokio::test]
    async fn search_prefers_matching_board_entries_over_aggregate_ancestors() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        board::ActiveModel {
            id: Set(1),
            title: Set("Product roadmap".to_string()),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        card::ActiveModel {
            id: Set(1),
            title: Set("In progress".to_string()),
            board_id: Set(1),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        entry::ActiveModel {
            id: Set(1),
            title: Set("Design keyboard flow".to_string()),
            description: Set("Validate fuzzy search behavior for the product roadmap".to_string()),
            card_id: Set(1),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let results = search_workspace(&db, "fuzzy search", 20).await?;

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].kind, SearchResultKind::Entry);
        assert_eq!(results[0].title, "Design keyboard flow");
        assert_eq!(
            results[0].parent_title.as_deref(),
            Some("Product roadmap / In progress")
        );
        assert_eq!(results[0].open_id, 1);

        let limited_results = search_workspace(&db, "fuzzy search", 1).await?;
        assert_eq!(limited_results.len(), 1);
        assert_eq!(limited_results[0].kind, SearchResultKind::Entry);

        let entry_title_results = search_workspace(&db, "keyboard", 20).await?;
        assert_eq!(entry_title_results.len(), 1);
        assert_eq!(entry_title_results[0].kind, SearchResultKind::Entry);

        let list_title_results = search_workspace(&db, "progress", 20).await?;
        assert_eq!(list_title_results.len(), 1);
        assert_eq!(list_title_results[0].kind, SearchResultKind::Card);

        let independent_title_results = search_workspace(&db, "roadmap", 20).await?;
        assert_eq!(independent_title_results.len(), 2);
        assert!(
            independent_title_results
                .iter()
                .any(|result| result.kind == SearchResultKind::Board)
        );
        assert!(
            independent_title_results
                .iter()
                .any(|result| result.kind == SearchResultKind::Entry)
        );

        Ok(())
    }

    #[tokio::test]
    async fn search_workspace_preserves_empty_results_without_catalog_items() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        assert!(search_workspace(&db, "missing", 20).await?.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn search_workspace_matches_short_partial_terms_in_a_phrase() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        note::ActiveModel {
            title: Set("What the checklist should cover".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("Review the checklist before release".to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let partial = search_workspace(&db, "what th", 20).await?;
        let complete = search_workspace(&db, "what the", 20).await?;

        assert_eq!(partial.len(), 1);
        assert_eq!(partial[0].title, "What the checklist should cover");
        assert_eq!(partial, complete);

        Ok(())
    }

    #[tokio::test]
    async fn note_search_results_include_utf8_match_ranges_for_body_hits() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "Başlangıç 東京 🧭\n\nWhat the user asked for";
        note::ActiveModel {
            title: Set("Search range note".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        note::ActiveModel {
            title: Set("A title containing Needle".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("This body does not contain that word".to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "what th", 10).await?.remove(0);
        let match_start = body
            .find("What")
            .expect("matched word should be in note body");
        assert_eq!(
            result.match_range,
            Some((match_start, match_start + "What the".len()))
        );

        let prefix_result = search_workspace(&db, "th", 10)
            .await?
            .into_iter()
            .find(|result| result.title == "Search range note")
            .expect("partial word should match the note body");
        let prefix_start = body
            .find("the")
            .expect("prefix match should be in note body");
        assert_eq!(
            prefix_result.match_range,
            Some((prefix_start, prefix_start + "the".len()))
        );

        let title_match = search_workspace(&db, "needle", 10).await?.remove(0);
        assert_eq!(title_match.match_range, None);

        Ok(())
    }

    #[tokio::test]
    async fn note_search_range_includes_a_contiguous_multi_word_query() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "## What we learned\n\nThe note body continues here.";
        note::ActiveModel {
            title: Set("The Bug".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "what we learned", 10)
            .await?
            .into_iter()
            .next()
            .expect("the note should match the full query");
        let phrase_start = body
            .find("What we learned")
            .expect("the matching phrase should be in the note body");
        assert_eq!(
            result.match_range,
            Some((phrase_start, phrase_start + "What we learned".len()))
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_search_range_does_not_treat_unicode_suffix_as_a_word_boundary() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "What thé is visible";
        note::ActiveModel {
            title: Set("Unicode prefix search".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What th", 10)
            .await?
            .into_iter()
            .next()
            .expect("the indexed Unicode prefix should match");
        assert_eq!(result.match_range, Some((0, "What thé".len())));

        Ok(())
    }

    #[tokio::test]
    async fn note_search_range_prefers_full_query_phrase_over_later_anchor_term() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "## Readable Board References\n\nWhat a great start to be here.\n\n## Fast writing\n\nUse /board, /list, /card, or /board-view at the start of a line or after whitespace.";
        note::ActiveModel {
            title: Set("Readable Board References Showcase".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What a great start to be here", 10)
            .await?
            .into_iter()
            .next()
            .expect("the note should match the phrase");
        let phrase_start = body
            .find("What a great start to be here")
            .expect("the matching phrase should be in the note body");
        assert_eq!(
            result.match_range,
            Some((
                phrase_start,
                phrase_start + "What a great start to be here".len()
            ))
        );
        let preview_source_offset = result
            .preview_source_offset
            .expect("body matches should include a preview source offset");
        assert!(preview_source_offset <= phrase_start);
        assert!(body.is_char_boundary(preview_source_offset));
        assert!(
            result
                .preview
                .replace(['\u{1}', '\u{2}'], "")
                .to_ascii_lowercase()
                .contains("what a great start to be here"),
            "the preview excerpt should include the selected query phrase"
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_search_range_follows_the_selected_anchor_past_earlier_scatter() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "## What happened? We learned.\n\n## What we learned\n\n## What we learned";
        note::ActiveModel {
            title: Set("Repeated search phrase".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What we learned", 10)
            .await?
            .into_iter()
            .next()
            .expect("the note should match the repeated phrase");
        let phrase_start = body
            .find("What we learned")
            .expect("the first complete phrase should be in the note body");
        assert_eq!(
            result.match_range,
            Some((phrase_start, phrase_start + "What we learned".len()))
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_search_finds_exact_phrase_after_many_anchor_hits_in_a_long_body() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = format!(
            "{}{}\nWhat we learned",
            "learned ".repeat(300),
            "padding ".repeat(9000),
        );
        assert!(body.len() > 65_536);
        note::ActiveModel {
            title: Set("Long search note".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.clone()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What we learned", 10)
            .await?
            .into_iter()
            .next()
            .expect("the note should match the phrase after the repeated anchors");
        let phrase_start = body
            .rfind("What we learned")
            .expect("the exact phrase should be present at the end");
        assert_eq!(
            result.match_range,
            Some((phrase_start, phrase_start + "What we learned".len()))
        );
        assert!(
            result
                .preview
                .replace(['\u{1}', '\u{2}'], "")
                .to_ascii_lowercase()
                .contains("what we learned")
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_search_phrase_range_uses_utf8_byte_offsets() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "Başlangıç 東京 🧭\n\n## What we learned";
        note::ActiveModel {
            title: Set("Unicode search phrase".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What we learned", 10)
            .await?
            .into_iter()
            .next()
            .expect("the note should match the phrase after multibyte text");
        let phrase_start = body
            .find("What we learned")
            .expect("the phrase should be in the note body");
        assert_eq!(
            result.match_range,
            Some((phrase_start, phrase_start + "What we learned".len()))
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_search_phrase_range_accepts_unicode_punctuation_boundaries() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let body = "📌 What we learned— and applied";
        note::ActiveModel {
            title: Set("Unicode punctuation search".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let result = search_workspace(&db, "What we learned", 10)
            .await?
            .into_iter()
            .next()
            .expect("the phrase before Unicode punctuation should match");
        let phrase_start = body
            .find("What we learned")
            .expect("the phrase should be in the note body");
        assert_eq!(
            result.match_range,
            Some((phrase_start, phrase_start + "What we learned".len()))
        );

        Ok(())
    }

    #[tokio::test]
    async fn punctuation_only_search_does_not_return_unrelated_items() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;
        note::ActiveModel {
            title: Set("A note that does not match punctuation".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("Ordinary searchable note content".to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        assert!(search_workspace(&db, "---", 20).await?.is_empty());

        Ok(())
    }

    #[tokio::test]
    async fn search_workspace_skips_catalog_for_empty_results() -> Result<()> {
        let empty_rows = || Vec::<BTreeMap<String, Value>>::new();
        let db = MockDatabase::new(DbBackend::Sqlite)
            .append_query_results([vec![clean_search_revision_row()], empty_rows()])
            .into_connection();

        assert!(search_workspace(&db, "missing", 20).await?.is_empty());

        let log = db.into_transaction_log();
        assert_eq!(
            log.iter()
                .flat_map(|transaction| transaction.statements())
                .filter(|statement| statement.sql.starts_with("WITH matched AS"))
                .count(),
            1
        );

        Ok(())
    }

    #[tokio::test]
    async fn note_and_board_search_results_skip_parent_lookup() -> Result<()> {
        let rank = |item_type: &str, item_id: i64, title: &str| {
            BTreeMap::from([
                ("search_rowid".to_string(), Value::from(item_id)),
                ("item_type".to_string(), Value::from(item_type)),
                ("item_id".to_string(), Value::from(item_id)),
                ("open_id".to_string(), Value::from(item_id)),
                ("project_id".to_string(), Value::from(Option::<i64>::None)),
                ("title".to_string(), Value::from(title)),
            ])
        };
        let detail = || {
            BTreeMap::from([
                ("highlighted_title".to_string(), Value::from("title")),
                ("snippet".to_string(), Value::from("matched text")),
                (
                    "highlighted_body".to_string(),
                    Value::from("\u{1}matched\u{2} text"),
                ),
            ])
        };
        let db = MockDatabase::new(DbBackend::Sqlite)
            .append_query_results([
                vec![clean_search_revision_row()],
                vec![rank("note", 1, "Note"), rank("board", 2, "Board")],
                vec![detail()],
                vec![detail()],
            ])
            .into_connection();
        let results = search_workspace(&db, "match", 20).await?;
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| result.parent_title.is_none()));
        let log = db.into_transaction_log();
        assert!(
            !log.iter()
                .flat_map(|transaction| transaction.statements())
                .any(|statement| statement.sql.contains("FROM card")
                    || statement.sql.contains("FROM entry")),
            "notes and boards do not load catalog parents"
        );
        Ok(())
    }

    #[tokio::test]
    async fn multi_word_preview_is_anchored_at_term_cooccurrence() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let filler = "The preliminary note was just filler text. ".repeat(160);
        let body = format!(
            "{filler}\n\n## Why the first root fix was still not enough\n\nThe first repair attempt was incomplete, so the root cause survived the fix."
        );
        assert!(body.len() > 6000);
        note::ActiveModel {
            title: Set("The Bug".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let results = search_workspace(&db, "the root fix was", 10).await?;
        assert_eq!(results.len(), 1);
        let plain_preview = results[0].preview.replace(['\u{1}', '\u{2}'], "");
        assert!(
            plain_preview.contains("first root fix"),
            "preview should cover the co-occurrence region, preview starts with: {}",
            plain_preview.chars().take(200).collect::<String>()
        );
        Ok(())
    }

    #[tokio::test]
    async fn multi_word_preview_prefers_late_cluster_over_early_scatter() -> Result<()> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let filler =
            "Restarting Castle fixed everything. The root cause analysis was routine work. "
                .repeat(120);
        let body = format!(
            "{filler}\n\n## Why the first root fix was still not enough\n\nThe first repair attempt was incomplete."
        );
        assert!(body.len() > 9000);
        note::ActiveModel {
            title: Set("The Bug".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        rebuild_search_index(&db).await?;

        let results = search_workspace(&db, "root fix was", 10).await?;
        assert_eq!(results.len(), 1);
        let plain_preview = results[0].preview.replace(['\u{1}', '\u{2}'], "");
        assert!(
            plain_preview.contains("first root fix"),
            "preview should cover the late co-occurrence region, preview starts with: {}",
            plain_preview.chars().take(200).collect::<String>()
        );
        Ok(())
    }

    #[tokio::test]
    #[ignore = "single-thread performance regression; run with --ignored --exact --test-threads=1"]
    async fn note_search_skips_unrelated_workspace_catalog() -> Result<()> {
        use std::time::Instant;

        const UNRELATED_NOTE_COUNT: usize = 1_024;
        const TITLE_PADDING_BYTES: usize = 128;
        const BASELINE_ELAPSED_MICROS: u128 = 6_212;
        const BASELINE_ALLOCATED_BYTES: usize = 554_997;
        const BASELINE_PEAK_GROWTH_BYTES: usize = 305_077;

        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;
        let project = project::ActiveModel {
            name: Set("Search baseline".to_string()),
            archived: Set(false),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        note::ActiveModel {
            id: Set(1),
            title: Set("Unique signalneedle target".to_string()),
            project_id: Set(Some(project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(String::new()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        let padding = "x".repeat(TITLE_PADDING_BYTES);
        for index in 0..UNRELATED_NOTE_COUNT {
            note::ActiveModel {
                title: Set(format!("Unrelated note {index} {padding}")),
                project_id: Set(Some(project.id)),
                file_path: Set(None),
                file_managed_by_app: Set(false),
                cached_content: Set(String::new()),
                file_missing_since: Set(None),
                created_at: Set(index as i64 + 2),
                updated_at: Set(index as i64 + 2),
                ..Default::default()
            }
            .insert(&db)
            .await?;
        }
        rebuild_search_index(&db).await?;

        let started = Instant::now();
        let allocation = test_alloc::start_measurement();
        let results = search_workspace(&db, "signalneedle", 20).await?;
        let allocation = allocation.finish();
        let elapsed = started.elapsed();

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].title, "Unique signalneedle target");
        assert!(
            allocation.allocated_bytes < BASELINE_ALLOCATED_BYTES,
            "note search allocated {} bytes, expected less than the catalog-loading baseline of {BASELINE_ALLOCATED_BYTES}",
            allocation.allocated_bytes,
        );
        assert!(
            allocation.peak_growth_bytes < BASELINE_PEAK_GROWTH_BYTES,
            "note search peak heap growth was {} bytes, expected less than the catalog-loading baseline of {BASELINE_PEAK_GROWTH_BYTES}",
            allocation.peak_growth_bytes,
        );
        assert!(
            elapsed.as_micros() < BASELINE_ELAPSED_MICROS,
            "note search took {} µs, expected less than the catalog-loading baseline of {BASELINE_ELAPSED_MICROS} µs",
            elapsed.as_micros(),
        );
        eprintln!(
            "PERF note_search unrelated_notes={UNRELATED_NOTE_COUNT} title_bytes={} hits={} baseline_elapsed_micros={BASELINE_ELAPSED_MICROS} elapsed_micros={} baseline_allocated_bytes={BASELINE_ALLOCATED_BYTES} allocated_bytes={} baseline_peak_heap_growth_bytes={BASELINE_PEAK_GROWTH_BYTES} peak_heap_growth_bytes={}",
            UNRELATED_NOTE_COUNT * TITLE_PADDING_BYTES,
            results.len(),
            elapsed.as_micros(),
            allocation.allocated_bytes,
            allocation.peak_growth_bytes,
        );
        Ok(())
    }

    #[tokio::test]
    #[ignore = "performance proof; run explicitly with one test thread"]
    async fn rebuild_search_index_heap_benchmark() -> Result<()> {
        const BOARD_COUNT: usize = 120;
        const CARDS_PER_BOARD: usize = 2;
        const ENTRIES_PER_CARD: usize = 2;
        const DESCRIPTION_BYTES: usize = 64 * 1024;

        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let project = project::ActiveModel {
            name: Set("Search benchmark".to_string()),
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
        let allocation = test_alloc::start_measurement();
        rebuild_search_index(&db).await?;
        let allocation = allocation.finish();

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
        println!(
            "documents={expected_documents} source_description_bytes={} peak_heap_growth_bytes={} retained_heap_growth_bytes={} total_allocated_bytes={}",
            BOARD_COUNT * CARDS_PER_BOARD * ENTRIES_PER_CARD * DESCRIPTION_BYTES,
            allocation.peak_growth_bytes,
            allocation.retained_growth_bytes,
            allocation.allocated_bytes,
        );

        Ok(())
    }

    #[tokio::test]
    #[ignore = "performance proof; run explicitly with one test thread"]
    async fn deleted_hierarchy_filter_heap_benchmark() -> Result<()> {
        const EXCLUDED_NOTE_COUNT: usize = 64;
        const BODY_BYTES: usize = 1024 * 1024;

        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        let active_project = project::ActiveModel {
            name: Set("Active".to_string()),
            archived: Set(false),
            position: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        let deleted_project = project::ActiveModel {
            name: Set("Deleted".to_string()),
            archived: Set(false),
            position: Set(1),
            deleted_at: Set(Some(1)),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        note::ActiveModel {
            id: Set(1),
            title: Set("Indexed note".to_string()),
            project_id: Set(Some(active_project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("active".to_string()),
            file_missing_since: Set(None),
            created_at: Set(0),
            updated_at: Set(0),
            ..Default::default()
        }
        .insert(&db)
        .await?;

        let body = "x".repeat(BODY_BYTES);
        for index in 0..EXCLUDED_NOTE_COUNT {
            note::ActiveModel {
                id: Set(index as i64 + 2),
                title: Set(format!("Excluded note {index}")),
                project_id: Set(Some(deleted_project.id)),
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
        let allocation = test_alloc::start_measurement();
        rebuild_search_index(&db).await?;
        let allocation = allocation.finish();

        let indexed_documents = db
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Sqlite,
                "SELECT COUNT(*) AS count FROM search_index",
            ))
            .await?
            .ok_or_else(|| anyhow::anyhow!("search index count query returned no row"))?
            .try_get::<i64>("", "count")?;

        assert_eq!(indexed_documents, 1);
        println!(
            "excluded_note_body_bytes={} peak_heap_growth_bytes={} total_allocated_bytes={}",
            EXCLUDED_NOTE_COUNT * BODY_BYTES,
            allocation.peak_growth_bytes,
            allocation.allocated_bytes,
        );

        Ok(())
    }

    #[test]
    fn fts_query_splits_hyphenated_terms() {
        assert_eq!(
            fts_query("edge-case"),
            Some(r#""edge"* "case"*"#.to_string())
        );
    }

    #[test]
    fn fts_query_ignores_repeated_punctuation() {
        assert_eq!(
            fts_query("Rust / GPUI: search"),
            Some(r#""Rust"* "GPUI"* "search"*"#.to_string())
        );
    }

    #[test]
    fn fts_query_does_not_prefix_single_letter_terms_in_phrases() {
        assert_eq!(
            fts_query("This is a working"),
            Some(r#""This"* "is" "working"*"#.to_string())
        );
    }

    #[test]
    fn fts_query_keeps_single_letter_query_searchable() {
        assert_eq!(fts_query("a"), Some(r#""a"*"#.to_string()));
    }

    #[test]
    fn fts_query_prefixes_a_partial_short_final_term() {
        assert_eq!(fts_query("ui state"), Some(r#""ui" "state"*"#.to_string()));
        assert_eq!(fts_query("what th"), Some(r#""what"* "th"*"#.to_string()));
    }

    #[test]
    fn fts_query_falls_back_to_exact_single_letter_terms() {
        assert_eq!(fts_query("a i"), Some(r#""a" "i""#.to_string()));
    }

    #[test]
    fn fts_query_preserves_unicode_term_boundaries() {
        assert_eq!(
            fts_query("café 東京"),
            Some(r#""café"* "東京"*"#.to_string())
        );
    }

    #[test]
    fn fts_query_rejects_punctuation_only_queries() {
        assert_eq!(fts_query("---"), None);
    }
}
