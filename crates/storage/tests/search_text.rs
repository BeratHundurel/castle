use anyhow::{Context as _, Result};
use entity::note;
use migration::{Migrator, MigratorTrait};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};
use std::collections::BTreeMap;
use storage::workspace::search::{rebuild_search_index, search_workspace};

use test_support::fixtures::{BOARD_REFERENCES, EDITING, REFACTOR, THE_BUG};

#[tokio::test]
async fn identifier_parts_found_by_fts_are_highlighted_in_rendered_text() -> Result<()> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;
    let body = "Use `card_id` when creating the entry.";
    note::ActiveModel {
        title: Set("Identifiers".into()),
        cached_content: Set(body.into()),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    rebuild_search_index(&db).await?;
    for (query, selected) in [("id", "id"), ("card id", "card_id"), ("card_id", "card_id")] {
        let result = search_workspace(&db, query, 20)
            .await?
            .into_iter()
            .next()
            .context("FTS finds identifier parts")?;
        let (start, end) = result.match_range.context("identifier source range")?;
        assert_eq!(&body[start..end], selected);
        let rendered = "Use card_id when creating the entry.";
        let ranges = storage::workspace::search::search_text_highlight_ranges(rendered, query);
        assert_eq!(
            ranges.len(),
            1,
            "preview must highlight the FTS hit for {query}"
        );
        assert_eq!(&rendered[ranges[0].clone()], selected);
    }
    Ok(())
}

#[tokio::test]
async fn fts_source_ranges_cover_independent_unicode_punctuation_and_repeated_phrase_cases()
-> Result<()> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;
    let body = concat!(
        "Başlangıç 東京 🧭\r\n\r\n",
        "Café — 東京 and the owner-name field uses `card_id`.\r\n\r\n",
        "The first draft said What was learned from the report.\r\n",
        "The final section says What we learned matters."
    );
    note::ActiveModel {
        title: Set("Unicode and punctuation search fixture".into()),
        cached_content: Set(body.into()),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    rebuild_search_index(&db).await?;

    let cases = [
        ("cafe 東京", "Café — 東京"),
        ("owner name", "owner-name"),
        ("card id", "card_id"),
        ("What we learned", "What we learned"),
        ("What we learn", "What we learned"),
    ];
    for (query, expected_source) in cases {
        let result = search_workspace(&db, query, 20)
            .await?
            .into_iter()
            .next()
            .with_context(|| format!("FTS should find the fixture for {query:?}"))?;
        assert_eq!(
            result.kind,
            storage::workspace::search::SearchResultKind::Note
        );
        assert_eq!(result.title, "Unicode and punctuation search fixture");
        let start = body
            .rfind(expected_source)
            .with_context(|| format!("expected source span for {query:?}"))?;
        assert_eq!(
            result.match_range,
            Some((start, start + expected_source.len())),
            "independent byte offsets for {query:?}"
        );
        assert!(body.is_char_boundary(start));
        assert!(body.is_char_boundary(start + expected_source.len()));
    }

    Ok(())
}

#[tokio::test]
async fn realistic_markdown_corpus_keeps_preview_and_source_selection_in_agreement() -> Result<()> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;
    let cases = [
        (
            "Refactor",
            REFACTOR,
            "and `PartialEq, Eq` where appropriate",
        ),
        (
            "Editing",
            EDITING,
            "Paste a link without leaving the keyboard",
        ),
        ("The Bug", THE_BUG, "What we learned"),
        (
            "References",
            BOARD_REFERENCES,
            "human-readable workspace references",
        ),
    ];
    for (title, body, _) in cases {
        note::ActiveModel {
            title: Set(title.into()),
            cached_content: Set(body.into()),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
    }
    rebuild_search_index(&db).await?;
    for (title, body, phrase) in cases {
        for query in [phrase.to_string(), phrase.to_uppercase()] {
            let result = search_workspace(&db, &query, 20)
                .await?
                .into_iter()
                .find(|result| result.title == title)
                .context("fixture search result")?;
            let (start, end) = result.match_range.context("source selection")?;
            assert_eq!(&body[start..end], phrase, "query {query}");
            let offset = result
                .preview_source_offset
                .context("excerpt source offset")?;
            let preview = result.preview.replace(['\u{1}', '\u{2}'], "");
            assert!(body[offset..].starts_with(&preview));
            assert_eq!(&preview[start - offset..end - offset], phrase);
        }
    }
    Ok(())
}

#[tokio::test]
async fn distinct_searches_reuse_bounded_prepared_statement_shapes() -> Result<()> {
    let empty_rows = || Vec::<BTreeMap<String, sea_orm::Value>>::new();
    let clean_search_revision = || {
        vec![BTreeMap::from([
            ("source_revision".to_string(), sea_orm::Value::from(0_i64)),
            ("indexed_revision".to_string(), sea_orm::Value::from(0_i64)),
        ])]
    };
    let db = sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite)
        .append_query_results([
            clean_search_revision(),
            empty_rows(),
            clean_search_revision(),
            empty_rows(),
        ])
        .into_connection();
    search_workspace(&db, "and PartialEq Eq where appropriate", 20).await?;
    search_workspace(&db, "the root fix was still incomplete", 20).await?;
    let log = db.into_transaction_log();
    let searches = log
        .iter()
        .flat_map(|transaction| transaction.statements())
        .filter(|statement| statement.sql.starts_with("WITH matched AS"))
        .collect::<Vec<_>>();
    let first = searches[0];
    let second = searches[1];
    assert!(
        first.sql.len() < 8192,
        "search SQL should stay bounded: {} bytes",
        first.sql.len()
    );
    assert_eq!(
        first.sql, second.sql,
        "distinct query text must not accumulate compiled SQL programs"
    );
    assert_ne!(first.values, second.values);
    Ok(())
}

#[tokio::test]
async fn formatted_query_selects_the_whole_phrase_and_preserves_preview_case() -> Result<()> {
    let db = Database::connect("sqlite::memory:").await?;
    Migrator::up(&db, None).await?;
    note::ActiveModel {
        title: Set("Refactor".into()),
        cached_content: Set(REFACTOR.into()),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    rebuild_search_index(&db).await?;

    let expected = "and `PartialEq, Eq` where appropriate";
    for query in [expected, "AND PartialEq, Eq WHERE appropriate"] {
        let result = search_workspace(&db, query, 20)
            .await?
            .into_iter()
            .next()
            .context("formatted phrase should match the fixture")?;
        let (start, end) = result.match_range.context("source phrase range")?;
        assert_eq!(&REFACTOR[start..end], expected, "query: {query}");
        let plain_preview = result.preview.replace(['\u{1}', '\u{2}'], "");
        assert!(
            plain_preview.contains(expected),
            "preview must preserve source case"
        );
    }
    Ok(())
}
