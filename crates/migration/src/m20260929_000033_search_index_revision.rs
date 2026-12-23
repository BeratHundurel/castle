use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const SOURCES: &[(&str, &[&str])] = &[
    (
        "note",
        &["title", "cached_content", "project_id", "deleted_at"],
    ),
    ("board", &["title", "project_id", "deleted_at"]),
    ("card", &["title", "board_id", "position", "deleted_at"]),
    (
        "entry",
        &[
            "title",
            "description",
            "card_id",
            "position",
            "deleted_at",
            "archived",
        ],
    ),
    ("project", &["deleted_at"]),
];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(
            "CREATE TABLE castle_search_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                source_revision INTEGER NOT NULL DEFAULT 0,
                indexed_revision INTEGER NOT NULL DEFAULT -1
            );
            INSERT INTO castle_search_state (id) VALUES (1);",
        )
        .await?;
        for (table, columns) in SOURCES {
            for operation in ["INSERT", "DELETE"] {
                db.execute_unprepared(&format!(
                    "CREATE TRIGGER castle_search_{table}_{} AFTER {operation} ON {table}
                     BEGIN UPDATE castle_search_state SET source_revision = source_revision + 1 WHERE id = 1; END;",
                    operation.to_ascii_lowercase(),
                )).await?;
            }
            let changed = columns
                .iter()
                .map(|column| format!("OLD.{column} IS NOT NEW.{column}"))
                .collect::<Vec<_>>()
                .join(" OR ");
            db.execute_unprepared(&format!(
                "CREATE TRIGGER castle_search_{table}_update AFTER UPDATE OF {} ON {table}
                 WHEN {changed}
                 BEGIN UPDATE castle_search_state SET source_revision = source_revision + 1 WHERE id = 1; END;",
                columns.join(", "),
            )).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        for (table, _) in SOURCES {
            for operation in ["insert", "update", "delete"] {
                db.execute_unprepared(&format!("DROP TRIGGER castle_search_{table}_{operation}"))
                    .await?;
            }
        }
        db.execute_unprepared("DROP TABLE castle_search_state")
            .await?;
        Ok(())
    }
}
