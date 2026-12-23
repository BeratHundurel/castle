use anyhow::Result;
use entity::{board, card, entry};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};
use storage::workspace::search::{SearchResultKind, search_workspace};

#[tokio::test]
async fn search_ranks_matching_entries_once_and_applies_the_limit_after_deduplication() -> Result<()>
{
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;

    board::ActiveModel {
        id: Set(7),
        title: Set("Writing board".to_string()),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    card::ActiveModel {
        id: Set(3),
        title: Set("Drafts".to_string()),
        board_id: Set(7),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;

    for (id, title, description, position) in [
        (
            20,
            "Single occurrence",
            "rankneedle sole occurrence in body",
            0,
        ),
        (
            10,
            "Repeated occurrence",
            "rankneedle occurs rankneedle occurs rankneedle",
            1,
        ),
    ] {
        entry::ActiveModel {
            id: Set(id),
            title: Set(title.to_string()),
            description: Set(description.to_string()),
            card_id: Set(3),
            position: Set(position),
            ..Default::default()
        }
        .insert(&db)
        .await?;
    }

    let results = search_workspace(&db, "rankneedle", 20).await?;
    assert_eq!(
        results
            .iter()
            .map(|result| (result.kind.clone(), result.item_id))
            .collect::<Vec<_>>(),
        vec![(SearchResultKind::Entry, 10), (SearchResultKind::Entry, 20),],
        "the more frequent entry match should rank first and aggregate ancestors should be deduplicated"
    );
    assert_eq!(
        results
            .iter()
            .map(|result| result.item_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        results.len(),
        "each matching entry should be returned once"
    );

    let limited = search_workspace(&db, "rankneedle", 1).await?;
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].kind, SearchResultKind::Entry);
    assert_eq!(limited[0].item_id, 10);

    Ok(())
}
