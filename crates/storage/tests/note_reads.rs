use anyhow::Result;
use entity::{note, project};
use sea_orm::{ActiveModelTrait, ActiveValue::Set};
use storage::workspace::api::{
    GetNotesInput, NoteContentInput, ProjectNotesInput, SearchNotesInput,
};
use storage::{Store, StoreOptions};

async fn populated_store() -> Result<Store> {
    let store = Store::connect(StoreOptions::new("sqlite::memory:").connection_pool(1, 1)).await?;
    for id in 1..=125 {
        note::ActiveModel {
            id: Set(id),
            title: Set(format!("Note {id}")),
            cached_content: Set("Hello 🏰 café\r\n".repeat(1000)),
            updated_at: Set(100),
            created_at: Set(100),
            ..Default::default()
        }
        .insert(&store)
        .await?;
    }
    Ok(store)
}

#[tokio::test]
async fn default_note_listing_is_a_small_page() -> Result<()> {
    let store = populated_store().await?;
    let notes = store
        .list_notes(ProjectNotesInput {
            project_id: None,
            limit: None,
            after_id: None,
        })
        .await?;
    assert_eq!(notes.items.len(), 20);
    assert_eq!(notes.next_after_id, Some(20));
    assert_eq!(
        notes.items.iter().map(|note| note.id).collect::<Vec<_>>(),
        (1..=20).collect::<Vec<_>>()
    );
    Ok(())
}

#[tokio::test]
async fn cursor_traverses_more_than_one_hundred_notes_without_duplicates() -> Result<()> {
    let store = populated_store().await?;
    let mut after_id = None;
    let mut ids = Vec::new();
    loop {
        let page = store
            .list_notes(ProjectNotesInput {
                project_id: None,
                limit: Some(17),
                after_id,
            })
            .await?;
        assert!(page.items.len() <= 17);
        ids.extend(page.items.iter().map(|note| note.id));
        after_id = page.next_after_id;
        if after_id.is_none() {
            break;
        }
    }
    assert_eq!(ids, (1..=125).collect::<Vec<_>>());
    let end = store
        .list_notes(ProjectNotesInput {
            project_id: None,
            limit: Some(50),
            after_id: Some(125),
        })
        .await?;
    assert!(end.items.is_empty());
    assert_eq!(end.next_after_id, None);
    Ok(())
}

#[tokio::test]
async fn cursor_survives_deletion_and_pin_or_timestamp_changes() -> Result<()> {
    let store = populated_store().await?;
    note::ActiveModel {
        id: Set(1),
        deleted_at: Set(Some(101)),
        ..Default::default()
    }
    .update(&store)
    .await?;
    note::ActiveModel {
        id: Set(21),
        is_pinned: Set(true),
        updated_at: Set(999),
        ..Default::default()
    }
    .update(&store)
    .await?;
    let page = store
        .list_notes(ProjectNotesInput {
            project_id: None,
            limit: Some(2),
            after_id: Some(20),
        })
        .await?;
    assert_eq!(
        page.items.iter().map(|note| note.id).collect::<Vec<_>>(),
        vec![21, 22]
    );
    assert!(page.items[0].is_pinned);
    assert_eq!(page.next_after_id, Some(22));
    Ok(())
}

#[tokio::test]
async fn inactive_projects_are_filtered_before_the_page_limit() -> Result<()> {
    let store = populated_store().await?;
    for (id, archived, deleted_at) in [(1, true, None), (2, false, Some(101)), (3, false, None)] {
        project::ActiveModel {
            id: Set(id),
            name: Set(format!("Project {id}")),
            archived: Set(archived),
            deleted_at: Set(deleted_at),
            ..Default::default()
        }
        .insert(&store)
        .await?;
    }
    for (id, project_id) in [(1, 1), (2, 2), (3, 3)] {
        note::ActiveModel {
            id: Set(id),
            project_id: Set(Some(project_id)),
            ..Default::default()
        }
        .update(&store)
        .await?;
    }
    let page = store
        .list_notes(ProjectNotesInput {
            project_id: None,
            limit: Some(2),
            after_id: None,
        })
        .await?;
    assert_eq!(
        page.items.iter().map(|note| note.id).collect::<Vec<_>>(),
        vec![3, 4]
    );
    assert_eq!(page.next_after_id, Some(4));
    assert_eq!(page.items[0].project_name.as_deref(), Some("Project 3"));
    let filtered = store
        .list_notes(ProjectNotesInput {
            project_id: Some(3),
            limit: Some(2),
            after_id: None,
        })
        .await?;
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].id, 3);
    assert_eq!(filtered.next_after_id, None);
    let search = store
        .search_notes(SearchNotesInput {
            query: "Hello".to_string(),
            project_id: None,
            limit: Some(2),
            after_id: None,
        })
        .await?;
    assert_eq!(
        search.items.iter().map(|note| note.id).collect::<Vec<_>>(),
        vec![3, 4]
    );
    assert_eq!(search.next_after_id, Some(4));
    Ok(())
}

#[tokio::test]
async fn rejects_invalid_pagination_instead_of_silently_clamping() -> Result<()> {
    let store = populated_store().await?;
    for limit in [0, 51, 100, u64::MAX] {
        assert!(
            store
                .list_notes(ProjectNotesInput {
                    project_id: None,
                    limit: Some(limit),
                    after_id: None
                })
                .await
                .is_err()
        );
    }
    assert!(
        store
            .list_notes(ProjectNotesInput {
                project_id: None,
                limit: None,
                after_id: Some(0)
            })
            .await
            .is_err()
    );
    assert!(
        store
            .search_notes(SearchNotesInput {
                query: " ".to_string(),
                project_id: None,
                limit: None,
                after_id: None
            })
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn unicode_content_chunks_reassemble_exactly() -> Result<()> {
    let store = populated_store().await?;
    let expected = "Hello 🏰 café\r\n".repeat(3);
    note::ActiveModel {
        id: Set(1),
        cached_content: Set(expected.clone()),
        ..Default::default()
    }
    .update(&store)
    .await?;
    let mut actual = String::new();
    let mut offset = None;
    loop {
        let chunk = store
            .get_note_content(NoteContentInput {
                note_id: 1,
                offset,
                max_chars: Some(7),
            })
            .await?;
        assert!(chunk.content.chars().count() <= 7);
        actual.push_str(&chunk.content);
        offset = chunk.next_offset;
        if offset.is_none() {
            break;
        }
    }
    assert_eq!(actual, expected);
    let end = store
        .get_note_content(NoteContentInput {
            note_id: 1,
            offset: Some(expected.chars().count()),
            max_chars: None,
        })
        .await?;
    assert!(end.content.is_empty());
    assert_eq!(end.next_offset, None);
    assert!(
        store
            .get_note_content(NoteContentInput {
                note_id: 1,
                offset: Some(expected.chars().count() + 1),
                max_chars: None
            })
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn bulk_reads_are_bounded_ordered_and_report_individual_errors() -> Result<()> {
    let store = populated_store().await?;
    let results = store
        .get_notes(GetNotesInput {
            note_ids: vec![3, 999, 1],
            max_chars: Some(7),
        })
        .await?;
    assert_eq!(
        results.iter().map(|item| item.note_id).collect::<Vec<_>>(),
        vec![3, 999, 1]
    );
    assert_eq!(
        results[0].data.as_ref().map(|note| note.content.as_str()),
        Some("Hello 🏰")
    );
    assert_eq!(
        results[0].data.as_ref().and_then(|note| note.next_offset),
        Some(7)
    );
    assert!(results[1].data.is_none());
    assert!(results[1].error.is_some());
    assert!(results[2].data.is_some());
    for note_ids in [vec![], vec![1, 1], vec![0], vec![1, 2, 3, 4, 5, 6]] {
        assert!(
            store
                .get_notes(GetNotesInput {
                    note_ids,
                    max_chars: None
                })
                .await
                .is_err()
        );
    }
    for max_chars in [0, 4001, usize::MAX] {
        assert!(
            store
                .get_notes(GetNotesInput {
                    note_ids: vec![1],
                    max_chars: Some(max_chars)
                })
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn compact_reads_use_current_files_and_preserve_missing_file_fallback() -> Result<()> {
    let store = populated_store().await?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("note.md");
    tokio::fs::write(&path, "Fresh 🏰 content").await?;
    note::ActiveModel {
        id: Set(1),
        file_path: Set(Some(path.to_string_lossy().into_owned())),
        ..Default::default()
    }
    .update(&store)
    .await?;
    let fresh = store
        .get_note_content(NoteContentInput {
            note_id: 1,
            offset: None,
            max_chars: None,
        })
        .await?;
    assert_eq!(fresh.content, "Fresh 🏰 content");
    assert!(!fresh.file_missing);
    tokio::fs::remove_file(&path).await?;
    let fallback = store
        .get_note_content(NoteContentInput {
            note_id: 1,
            offset: None,
            max_chars: Some(7),
        })
        .await?;
    assert_eq!(fallback.content, "Hello 🏰");
    assert!(fallback.file_missing);
    Ok(())
}

#[tokio::test]
async fn search_cursor_and_exact_page_boundary_have_clear_completion() -> Result<()> {
    let store = populated_store().await?;
    let page = store
        .search_notes(SearchNotesInput {
            query: "HELLO".to_string(),
            project_id: None,
            limit: Some(50),
            after_id: Some(75),
        })
        .await?;
    assert_eq!(
        page.items.iter().map(|note| note.id).collect::<Vec<_>>(),
        (76..=125).collect::<Vec<_>>()
    );
    assert_eq!(page.next_after_id, None);
    let defaults = store
        .get_notes(GetNotesInput {
            note_ids: vec![1, 2, 3, 4, 5],
            max_chars: None,
        })
        .await?;
    assert!(
        defaults
            .iter()
            .all(|result| result
                .data
                .as_ref()
                .is_some_and(
                    |note| note.content.chars().count() == 2000 && note.next_offset == Some(2000)
                ))
    );
    let single = store
        .get_note_content(NoteContentInput {
            note_id: 1,
            offset: None,
            max_chars: None,
        })
        .await?;
    assert_eq!(single.content.chars().count(), 4000);
    assert_eq!(single.next_offset, Some(4000));
    for max_chars in [0, 8001, usize::MAX] {
        assert!(
            store
                .get_note_content(NoteContentInput {
                    note_id: 1,
                    offset: None,
                    max_chars: Some(max_chars)
                })
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn compact_reads_do_not_expose_trashed_or_archived_notes() -> Result<()> {
    let store = populated_store().await?;
    project::ActiveModel {
        id: Set(1),
        name: Set("Archived".to_string()),
        archived: Set(true),
        ..Default::default()
    }
    .insert(&store)
    .await?;
    note::ActiveModel {
        id: Set(1),
        project_id: Set(Some(1)),
        ..Default::default()
    }
    .update(&store)
    .await?;
    note::ActiveModel {
        id: Set(2),
        deleted_at: Set(Some(101)),
        ..Default::default()
    }
    .update(&store)
    .await?;
    let results = store
        .get_notes(GetNotesInput {
            note_ids: vec![1, 2, 3],
            max_chars: None,
        })
        .await?;
    assert!(results[0].data.is_none());
    assert!(results[0].error.is_some());
    assert!(results[1].data.is_none());
    assert!(results[1].error.is_some());
    assert_eq!(results[2].data.as_ref().map(|note| note.id), Some(3));
    for note_id in [1, 2] {
        assert!(
            store
                .get_note_content(NoteContentInput {
                    note_id,
                    offset: None,
                    max_chars: None
                })
                .await
                .is_err()
        );
    }
    let visible = store
        .list_notes(ProjectNotesInput {
            project_id: None,
            limit: Some(1),
            after_id: None,
        })
        .await?;
    assert_eq!(visible.items[0].id, 3);
    Ok(())
}
