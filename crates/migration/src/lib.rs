pub use sea_orm_migration::prelude::*;

mod m20220101_000001_create_table;
mod m20260101_000002_add_card_position;
mod m20260522_000003_notes_and_optional_board_projects;
mod m20260604_000004_project_archive_and_position;
mod m20260604_000005_entry_position;
mod m20260604_000006_note_file_ownership;
mod m20260607_180117_full_text;
mod m20260709_000008_board_labels;
mod m20260710_000009_entry_due_date;
mod m20260710_000010_entry_checklist_items;
mod m20260712_000011_home_and_trash;
mod m20260723_000012_change_revision;
mod m20260723_000013_entry_attachments_and_reminders;
mod m20260723_000014_mcp_change_domains;
mod m20260723_000015_external_change_revisions;
mod m20260723_000016_project_folder_path;
mod m20260727_000017_note_links;
mod m20260727_000018_board_properties_and_views;
mod m20260805_000019_board_templates;
mod m20260805_000020_repair_card_board_foreign_key;
mod m20260805_000021_hide_imported_note_extensions;
mod m20260805_000022_remember_selected_board_view;
mod m20260807_000023_workspace_links;
mod m20260810_000024_external_workspace_link_revisions;
mod m20260811_000025_reindex_workspace_links;
mod m20260901_000026_workspace_reference_aliases;
mod m20260908_000027_list_workflow_roles;
mod m20260908_000028_workflows;
mod m20260908_000029_recurring_tasks;
mod m20260909_000030_entry_lifecycle_and_schedule;
mod m20260924_000031_calendar_reminders;
mod m20260927_000032_external_file_base_content;
mod m20260929_000033_search_index_revision;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20220101_000001_create_table::Migration),
            Box::new(m20260101_000002_add_card_position::Migration),
            Box::new(m20260522_000003_notes_and_optional_board_projects::Migration),
            Box::new(m20260604_000004_project_archive_and_position::Migration),
            Box::new(m20260604_000005_entry_position::Migration),
            Box::new(m20260604_000006_note_file_ownership::Migration),
            Box::new(m20260607_180117_full_text::Migration),
            Box::new(m20260709_000008_board_labels::Migration),
            Box::new(m20260710_000009_entry_due_date::Migration),
            Box::new(m20260710_000010_entry_checklist_items::Migration),
            Box::new(m20260712_000011_home_and_trash::Migration),
            Box::new(m20260723_000012_change_revision::Migration),
            Box::new(m20260723_000013_entry_attachments_and_reminders::Migration),
            Box::new(m20260723_000014_mcp_change_domains::Migration),
            Box::new(m20260723_000015_external_change_revisions::Migration),
            Box::new(m20260723_000016_project_folder_path::Migration),
            Box::new(m20260727_000017_note_links::Migration),
            Box::new(m20260727_000018_board_properties_and_views::Migration),
            Box::new(m20260805_000019_board_templates::Migration),
            Box::new(m20260805_000020_repair_card_board_foreign_key::Migration),
            Box::new(m20260805_000021_hide_imported_note_extensions::Migration),
            Box::new(m20260805_000022_remember_selected_board_view::Migration),
            Box::new(m20260807_000023_workspace_links::Migration),
            Box::new(m20260810_000024_external_workspace_link_revisions::Migration),
            Box::new(m20260811_000025_reindex_workspace_links::Migration),
            Box::new(m20260901_000026_workspace_reference_aliases::Migration),
            Box::new(m20260908_000027_list_workflow_roles::Migration),
            Box::new(m20260908_000028_workflows::Migration),
            Box::new(m20260908_000029_recurring_tasks::Migration),
            Box::new(m20260909_000030_entry_lifecycle_and_schedule::Migration),
            Box::new(m20260924_000031_calendar_reminders::Migration),
            Box::new(m20260927_000032_external_file_base_content::Migration),
            Box::new(m20260929_000033_search_index_revision::Migration),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sea_orm::{ConnectionTrait, Database, DbBackend, Statement};

    async fn card_board_reference(db: &sea_orm::DatabaseConnection) -> Result<String, DbErr> {
        let foreign_keys = db
            .query_all_raw(Statement::from_string(
                DbBackend::Sqlite,
                "PRAGMA foreign_key_list(card)",
            ))
            .await?;
        for foreign_key in foreign_keys {
            if foreign_key.try_get::<String>("", "from")? == "board_id" {
                return foreign_key.try_get("", "table");
            }
        }
        Err(DbErr::Custom(
            "card.board_id foreign key was not found".to_string(),
        ))
    }

    #[tokio::test]
    async fn optional_board_project_migration_keeps_card_reference() -> Result<(), DbErr> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, Some(3)).await?;

        assert_eq!(card_board_reference(&db).await?, "board");
        Ok(())
    }

    #[tokio::test]
    async fn latest_migration_repairs_stale_card_reference() -> Result<(), DbErr> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, Some(19)).await?;
        db.execute_unprepared(
            r#"
            PRAGMA writable_schema = ON;
            UPDATE sqlite_schema
            SET sql = replace(sql, 'REFERENCES "board"', 'REFERENCES "board_old"')
            WHERE type = 'table' AND name = 'card';
            PRAGMA writable_schema = RESET;
            "#,
        )
        .await?;
        assert_eq!(card_board_reference(&db).await?, "board_old");

        Migrator::up(&db, None).await?;

        assert_eq!(card_board_reference(&db).await?, "board");
        db.execute_unprepared(
            r#"
            INSERT INTO board (title) VALUES ('Triage');
            INSERT INTO card (title, board_id, position) VALUES ('Reported', last_insert_rowid(), 0);
            "#,
        )
        .await?;
        Ok(())
    }

    #[tokio::test]
    async fn latest_migration_removes_extensions_only_from_folder_project_notes()
    -> Result<(), DbErr> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, Some(20)).await?;
        db.execute_unprepared(
            r#"
            INSERT INTO project (id, name, folder_path, archived, position)
            VALUES (1, 'Vault', 'C:\vault', 0, 0),
                   (2, 'Castle', NULL, 0, 1);
            INSERT INTO note (
                title,
                project_id,
                file_path,
                file_managed_by_app,
                cached_content,
                created_at,
                updated_at
            )
            VALUES ('Cover Letter/Turkish Cover Letter.md', 1, 'C:\vault\Cover Letter\Turkish Cover Letter.md', 0, '', 0, 0),
                   ('Data/Palette.JSON', 1, 'C:\vault\Data\Palette.JSON', 0, '', 0, 0),
                   ('Managed.md', 1, 'C:\vault\Managed.md', 1, '', 0, 0),
                   ('Regular.md', 2, NULL, 0, '', 0, 0);
            "#,
        )
        .await?;

        Migrator::up(&db, None).await?;

        let titles = db
            .query_all_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT title FROM note ORDER BY id",
            ))
            .await?
            .into_iter()
            .map(|row| row.try_get::<String>("", "title"))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(
            titles,
            vec![
                "Cover Letter/Turkish Cover Letter",
                "Data/Palette",
                "Managed.md",
                "Regular.md",
            ]
        );
        Ok(())
    }

    #[tokio::test]
    async fn latest_migration_creates_workflow_and_recurring_task_tables() -> Result<(), DbErr> {
        let db = Database::connect("sqlite::memory:").await?;
        Migrator::up(&db, None).await?;

        db.execute_unprepared(
            r#"
            INSERT INTO board (title) VALUES ('Operations');
            INSERT INTO card (title, board_id, position)
            VALUES ('Done', last_insert_rowid(), 0);
            INSERT INTO entry (title, description, card_id, position)
            VALUES ('Ship release', '', last_insert_rowid(), 0);
            INSERT INTO workflow (
                board_id, name, definition_json, created_at, updated_at
            ) VALUES (1, 'Ship on done', '{}', 1, 1);
            INSERT INTO recurring_task (
                entry_id, rule_json, next_on, created_at, updated_at
            ) VALUES (1, '{"frequency":"weekly"}', '2026-09-15', 1, 1);
            "#,
        )
        .await?;

        let workflow_count = db
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT COUNT(*) AS count FROM workflow",
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("workflow count was missing".to_string()))?
            .try_get::<i64>("", "count")?;
        let recurring_count = db
            .query_one_raw(Statement::from_string(
                DbBackend::Sqlite,
                "SELECT COUNT(*) AS count FROM recurring_task",
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("recurring task count was missing".to_string()))?
            .try_get::<i64>("", "count")?;

        assert_eq!(workflow_count, 1);
        assert_eq!(recurring_count, 1);
        Ok(())
    }
}
