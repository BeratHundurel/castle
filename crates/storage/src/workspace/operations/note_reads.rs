use super::notes::{active_notes_query, bounded_limit};
use super::*;
use crate::workspace::api::{GetNotesInput, NoteContent, NoteContentInput, NoteReadResult};

#[derive(sea_orm::FromQueryResult)]
struct ContentRow {
    id: i64,
    title: String,
    cached_content: String,
    file_path: Option<String>,
    file_missing_since: Option<i64>,
    updated_at: i64,
}

fn content_query() -> sea_orm::Select<Note> {
    active_notes_query().select_only().columns([
        note::Column::Id,
        note::Column::Title,
        note::Column::CachedContent,
        note::Column::FilePath,
        note::Column::FileMissingSince,
        note::Column::UpdatedAt,
    ])
}

async fn content_chunk(note: ContentRow, offset: usize, max_chars: usize) -> Result<NoteContent> {
    let (source, file_missing) = match note.file_path {
        Some(path) => match tokio::fs::read_to_string(path).await {
            Ok(content) => (content, false),
            Err(_) => (note.cached_content, true),
        },
        None => (note.cached_content, false),
    };
    let mut chars = source.chars();
    for _ in 0..offset {
        if chars.next().is_none() {
            bail!("offset exceeds note content length");
        }
    }
    let content: String = chars.by_ref().take(max_chars).collect();
    let next_offset = chars.next().map(|_| offset + content.chars().count());
    Ok(NoteContent {
        id: note.id,
        title: note.title,
        content,
        updated_at: note.updated_at,
        file_missing: file_missing || note.file_missing_since.is_some(),
        offset,
        next_offset,
    })
}

impl<C> Store<C>
where
    C: ConnectionTrait + TransactionTrait + Send + Sync + 'static,
{
    pub async fn get_note_content(&self, input: NoteContentInput) -> Result<NoteContent> {
        let max_chars =
            bounded_limit(input.max_chars.map(|value| value as u64), 4000, 8000)? as usize;
        let note = content_query()
            .filter(note::Column::Id.eq(input.note_id))
            .into_model::<ContentRow>()
            .one(self.db.as_ref())
            .await?
            .with_context(|| format!("active note {} was not found", input.note_id))?;
        content_chunk(note, input.offset.unwrap_or(0), max_chars).await
    }

    pub async fn get_notes(&self, input: GetNotesInput) -> Result<Vec<NoteReadResult>> {
        if input.note_ids.is_empty() || input.note_ids.len() > 5 {
            bail!("note_ids must contain between 1 and 5 distinct IDs");
        }
        let unique: HashSet<_> = input.note_ids.iter().collect();
        if unique.len() != input.note_ids.len() || input.note_ids.iter().any(|id| *id < 1) {
            bail!("note_ids must contain distinct positive IDs");
        }
        let max_chars =
            bounded_limit(input.max_chars.map(|value| value as u64), 2000, 4000)? as usize;
        let mut notes: HashMap<_, _> = content_query()
            .filter(note::Column::Id.is_in(input.note_ids.iter().copied()))
            .into_model::<ContentRow>()
            .all(self.db.as_ref())
            .await?
            .into_iter()
            .map(|note| (note.id, note))
            .collect();
        let mut results = Vec::with_capacity(input.note_ids.len());
        for note_id in input.note_ids {
            let result = match notes.remove(&note_id) {
                Some(note) => content_chunk(note, 0, max_chars).await,
                None => Err(anyhow::anyhow!("active note {note_id} was not found")),
            };
            results.push(match result {
                Ok(data) => NoteReadResult {
                    note_id,
                    data: Some(data),
                    error: None,
                },
                Err(error) => NoteReadResult {
                    note_id,
                    data: None,
                    error: Some(error.to_string()),
                },
            });
        }
        Ok(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bulk_reads_use_one_query_without_loading_unrelated_state() -> Result<()> {
        let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite)
            .append_query_results([Vec::<note::Model>::new()])
            .into_connection();
        let store = Store::new(db.clone());
        let results = store
            .get_notes(GetNotesInput {
                note_ids: vec![1, 2, 3, 4, 5],
                max_chars: None,
            })
            .await?;
        assert_eq!(results.len(), 5);
        assert!(results.iter().all(|result| result.error.is_some()));
        let log = db.into_transaction_log();
        assert_eq!(log.len(), 1);
        let statement = &log[0].statements()[0];
        assert!(statement.sql.contains(" IN "));
        assert!(!statement.sql.contains("external_file_base_content"));
        assert!(!statement.sql.contains("workspace_link"));
        Ok(())
    }
}
