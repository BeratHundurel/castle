use super::*;
use crate::workspace::api::{NoteSummary, NotesPage, ProjectNotesInput};
use sea_orm::{JoinType, RelationTrait};

pub(super) fn bounded_limit(value: Option<u64>, default: u64, maximum: u64) -> Result<u64> {
    let value = value.unwrap_or(default);
    if !(1..=maximum).contains(&value) {
        bail!("limit must be between 1 and {maximum}");
    }
    Ok(value)
}

pub(super) fn active_notes_query() -> sea_orm::Select<Note> {
    Note::find()
        .join(JoinType::LeftJoin, note::Relation::Project.def())
        .filter(note::Column::DeletedAt.is_null())
        .filter(
            Condition::any().add(note::Column::ProjectId.is_null()).add(
                Condition::all()
                    .add(project::Column::Id.is_not_null())
                    .add(project::Column::DeletedAt.is_null())
                    .add(project::Column::Archived.eq(false)),
            ),
        )
}

fn note_summary_query() -> sea_orm::Select<Note> {
    active_notes_query()
        .select_only()
        .columns([
            note::Column::Id,
            note::Column::Title,
            note::Column::ProjectId,
            note::Column::IsPinned,
            note::Column::UpdatedAt,
        ])
        .column_as(project::Column::Name, "project_name")
}

impl<C> Store<C>
where
    C: ConnectionTrait + TransactionTrait + Send + Sync + 'static,
{
    pub async fn list_notes(&self, input: ProjectNotesInput) -> Result<NotesPage> {
        if let Some(project_id) = input.project_id {
            self.active_project(project_id).await?;
        }
        let mut query = note_summary_query();
        if let Some(project_id) = input.project_id {
            query = query.filter(note::Column::ProjectId.eq(project_id));
        }
        self.notes_page(query, input.limit, input.after_id).await
    }

    async fn notes_page(
        &self,
        mut query: sea_orm::Select<Note>,
        limit: Option<u64>,
        after_id: Option<i64>,
    ) -> Result<NotesPage> {
        let limit = bounded_limit(limit, 20, 50)? as usize;
        if let Some(after_id) = after_id {
            if after_id < 1 {
                bail!("after_id must be a positive note ID");
            }
            query = query.filter(note::Column::Id.gt(after_id));
        }
        let mut items = query
            .order_by_asc(note::Column::Id)
            .limit((limit + 1) as u64)
            .into_model::<NoteSummary>()
            .all(self.db.as_ref())
            .await?;
        let has_more = items.len() > limit;
        items.truncate(limit);
        let next_after_id = if has_more {
            items.last().map(|item| item.id)
        } else {
            None
        };
        Ok(NotesPage {
            items,
            next_after_id,
        })
    }

    pub async fn get_note(&self, note_id: i64) -> Result<NoteDetail> {
        let note = self.active_note(note_id).await?;
        self.note_detail(note).await
    }

    pub async fn get_note_links(&self, note_id: i64) -> Result<NoteLinksDetail> {
        let links = crate::note::links::load_note_links(self.db.as_ref(), note_id).await?;
        Ok(NoteLinksDetail {
            inbound: links.inbound.into_iter().map(note_link_detail).collect(),
            outbound: links.outbound.into_iter().map(note_link_detail).collect(),
            unresolved: links
                .unresolved
                .into_iter()
                .map(unresolved_link_detail)
                .collect(),
        })
    }

    pub async fn search_notes(&self, input: SearchNotesInput) -> Result<NotesPage> {
        let query_text = input.query.trim();
        if query_text.is_empty() {
            bail!("query must not be empty");
        }
        if let Some(project_id) = input.project_id {
            self.active_project(project_id).await?;
        }
        let mut query = note_summary_query().filter(
            Condition::any()
                .add(note::Column::Title.contains(query_text))
                .add(note::Column::CachedContent.contains(query_text)),
        );

        if let Some(project_id) = input.project_id {
            query = query.filter(note::Column::ProjectId.eq(project_id));
        }

        self.notes_page(query, input.limit, input.after_id).await
    }

    pub async fn create_note(&self, input: CreateNoteInput) -> Result<NoteDetail> {
        let title = required_text(input.title, "note title")?;
        let project_name = match input.project_id {
            Some(project_id) => Some(self.active_project(project_id).await?.name),
            None => None,
        };
        let now = now_ts();
        let txn = self.db.as_ref().begin().await?;
        let note = note::ActiveModel {
            title: Set(title),
            project_id: Set(input.project_id),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(input.content.clone()),
            file_missing_since: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&txn)
        .await?;
        crate::note::links::index_note_links_in_connection(
            &txn,
            note.id,
            &input.content,
            note.updated_at,
        )
        .await?;
        txn.commit().await?;
        let related_items = self.related_items_for_note(note.id).await?;
        Ok(NoteDetail {
            id: note.id,
            title: note.title,
            content: input.content,
            project_id: note.project_id,
            project_name,
            file_path: note.file_path,
            file_managed_by_app: note.file_managed_by_app,
            file_missing: false,
            is_pinned: note.is_pinned,
            created_at: note.created_at,
            updated_at: note.updated_at,
            related_items,
        })
    }

    pub async fn update_note(&self, input: UpdateNoteInput) -> Result<NoteDetail> {
        if input.title.is_none() && input.content.is_none() && input.is_pinned.is_none() {
            bail!("provide title, content, or is_pinned to update the note");
        }
        let mut note = self.active_note(input.note_id).await?;
        if let Some(expected) = input.expected_updated_at
            && expected != note.updated_at
        {
            bail!(
                "note {} changed since it was read; expected updated_at {}, current value is {}",
                note.id,
                expected,
                note.updated_at
            );
        }

        if let Some(content) = input.content.as_ref()
            && let Some(file_path) = note.file_path.as_ref()
        {
            let path = PathBuf::from(file_path);
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(path, content).await?;
        }

        let new_title = input
            .title
            .map(|title| required_text(title, "note title"))
            .transpose()?;
        if let Some(new_title) = new_title.as_deref().filter(|title| *title != note.title) {
            let note_id = u32::try_from(note.id)
                .with_context(|| format!("note id {} cannot be renamed", note.id))?;
            crate::workspace::persist_workspace_title(
                self.db.as_ref(),
                crate::workspace::WorkspaceTitleTarget::Note(note_id),
                new_title.to_string(),
            )
            .await?;
            note = self.active_note(input.note_id).await?;
        }
        let content_for_index = input.content.clone();
        let current_updated_at = note.updated_at;
        let mut active: note::ActiveModel = note.into();
        if let Some(content) = input.content {
            active.cached_content = Set(content);
            active.file_missing_since = Set(None);
        }
        if let Some(is_pinned) = input.is_pinned {
            active.is_pinned = Set(is_pinned);
        }
        active.updated_at = Set(next_updated_at(current_updated_at));
        let txn = self.db.as_ref().begin().await?;
        let note = active.update(&txn).await?;
        if let Some(content) = content_for_index {
            crate::note::links::index_note_links_in_connection(
                &txn,
                note.id,
                &content,
                note.updated_at,
            )
            .await?;
        }
        txn.commit().await?;
        self.note_detail(note).await
    }

    pub async fn move_note(&self, input: MoveNoteInput) -> Result<NoteDetail> {
        if let Some(project_id) = input.project_id {
            self.active_project(project_id).await?;
        }
        let note = self.active_note(input.note_id).await?;
        let note = note::ActiveModel {
            id: Set(note.id),
            project_id: Set(input.project_id),
            updated_at: Set(next_updated_at(note.updated_at)),
            ..Default::default()
        }
        .update(self.db.as_ref())
        .await?;
        self.note_detail(note).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn listing_uses_one_summary_query_with_only_one_lookahead_row() -> Result<()> {
        let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite)
            .append_query_results([Vec::<note::Model>::new()])
            .into_connection();
        let store = Store::new(db.clone());
        store
            .list_notes(ProjectNotesInput {
                project_id: None,
                limit: None,
                after_id: Some(100),
            })
            .await?;
        let log = db.into_transaction_log();
        assert_eq!(log.len(), 1);
        let statement = &log[0].statements()[0];
        assert!(!statement.sql.contains("cached_content"));
        assert!(!statement.sql.contains("external_file_base_content"));
        assert!(!statement.sql.contains("file_path"));
        assert!(!statement.sql.contains("OFFSET"));
        assert!(!statement.sql.contains("COUNT"));
        assert!(statement.sql.contains("LEFT JOIN"));
        assert!(statement.sql.contains("LIMIT"));
        assert_eq!(
            statement.values,
            Some(sea_orm::Values(vec![
                false.into(),
                100_i64.into(),
                21_u64.into()
            ]))
        );
        Ok(())
    }
}
