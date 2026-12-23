use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use entity::{note, project};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ActiveModelTrait, ActiveValue::Set, ConnectOptions, Database, DatabaseConnection};
use storage::workspace::search::{
    SearchResultKind, ensure_search_index, rebuild_search_index, search_workspace,
};

use test_support::fixtures::{EDITING as EDITING_NOTE, REFACTOR as REFACTOR_NOTE};
const QUERY_COUNT: usize = 120;
const IDLE_SAMPLE: Duration = Duration::from_secs(1);

async fn file_backed_database(directory: &Path) -> Result<DatabaseConnection> {
    let path = directory.join("search-sessions.sqlite");
    std::fs::File::create(&path)?;
    let database_url = format!("sqlite:{}", path.to_string_lossy().replace('\\', "/"));
    let mut options = ConnectOptions::new(database_url);
    options.min_connections(1).max_connections(1);
    let db = Database::connect(options).await?;
    Migrator::up(&db, None).await?;
    Ok(db)
}

#[derive(Debug)]
struct SearchCase {
    query: String,
    expected_item_id: u32,
    expected_title: String,
    expected_range: Range<usize>,
}

fn source_word_spans(contents: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut start = None;

    for (offset, ch) in contents.char_indices() {
        if ch.is_alphanumeric()
            || (unicode_normalization::char::is_combining_mark(ch) && start.is_some())
        {
            start.get_or_insert(offset);
        } else if let Some(start) = start.take() {
            spans.push(start..offset);
        }
    }

    if let Some(start) = start {
        spans.push(start..contents.len());
    }

    spans
}

fn distinct_query_windows(
    contents: &str,
    title: &str,
    item_id: u32,
    windows_per_length: usize,
    used_queries: &mut HashSet<String>,
) -> Result<Vec<SearchCase>> {
    let words = source_word_spans(contents);
    let mut cases = Vec::with_capacity(windows_per_length * 6);

    for word_count in 5..=10 {
        let mut windows = 0;
        for word_window in words.windows(word_count) {
            let query = word_window
                .iter()
                .map(|span| &contents[span.clone()])
                .collect::<Vec<_>>()
                .join(" ");
            if !used_queries.insert(query.to_lowercase()) {
                continue;
            }
            cases.push(SearchCase {
                query,
                expected_item_id: item_id,
                expected_title: title.to_string(),
                expected_range: word_window[0].start..word_window[word_count - 1].end,
            });
            windows += 1;
            if windows == windows_per_length {
                break;
            }
        }

        anyhow::ensure!(
            windows == windows_per_length,
            "search fixtures need at least {windows_per_length} distinct {word_count}-term query windows"
        );
    }

    Ok(cases)
}

#[derive(Debug)]
struct SweepMetrics {
    elapsed: Duration,
    p50_query: Duration,
    p95_query: Duration,
    queries_matching_expected_result: usize,
}

async fn run_sweep(db: &DatabaseConnection, cases: &[SearchCase]) -> Result<SweepMetrics> {
    anyhow::ensure!(
        !ensure_search_index(db).await?,
        "unchanged sessions must reuse the index"
    );
    let sweep_started = Instant::now();
    let mut query_elapsed = Vec::with_capacity(cases.len());
    let mut queries_matching_expected_result = 0;

    for case in cases {
        let query_started = Instant::now();
        let results = search_workspace(db, &case.query, 20)
            .await
            .with_context(|| format!("search query failed: {}", case.query))?;
        query_elapsed.push(query_started.elapsed());
        let result = results
            .iter()
            .find(|result| {
                result.kind == SearchResultKind::Note && result.item_id == case.expected_item_id
            })
            .with_context(|| {
                format!(
                    "query {:?} should return expected note {}",
                    case.query, case.expected_item_id
                )
            })?;
        anyhow::ensure!(
            result.title == case.expected_title,
            "query {:?} returned unexpected note title {:?}",
            case.query,
            result.title
        );
        anyhow::ensure!(
            result.match_range == Some((case.expected_range.start, case.expected_range.end)),
            "query {:?} should select independently expected byte range {:?}, got {:?}",
            case.query,
            case.expected_range,
            result.match_range
        );
        queries_matching_expected_result += 1;
        drop(results);
    }

    query_elapsed.sort_unstable();
    let p50_index = (query_elapsed.len() - 1) * 50 / 100;
    let p95_index = (query_elapsed.len() - 1) * 95 / 100;

    Ok(SweepMetrics {
        elapsed: sweep_started.elapsed(),
        p50_query: query_elapsed[p50_index],
        p95_query: query_elapsed[p95_index],
        queries_matching_expected_result,
    })
}

async fn emit_idle_phase(phase: &str) {
    eprintln!("SEARCH_SESSION_PHASE {phase}_idle_begin");
    tokio::time::sleep(IDLE_SAMPLE).await;
    eprintln!("SEARCH_SESSION_PHASE {phase}_idle_end");
}

#[tokio::test]
async fn repeated_realistic_searches_preserve_results_after_prior_results_are_dropped() -> Result<()>
{
    let directory = tempfile::tempdir()?;
    let db = file_backed_database(directory.path()).await?;
    let refactor = note::ActiveModel {
        title: Set("Refactor fixture".to_string()),
        cached_content: Set(REFACTOR_NOTE.to_string()),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    rebuild_search_index(&db).await?;
    let mut used_queries = HashSet::new();
    let cases = distinct_query_windows(
        REFACTOR_NOTE,
        "Refactor fixture",
        refactor.id as u32,
        QUERY_COUNT / 6,
        &mut used_queries,
    )?;
    assert_eq!(cases.len(), QUERY_COUNT);
    for _ in 0..2 {
        assert_eq!(
            run_sweep(&db, &cases)
                .await?
                .queries_matching_expected_result,
            QUERY_COUNT
        );
    }
    Ok(())
}

#[tokio::test]
#[ignore = "process memory and statement-cache benchmark; run explicitly with one test thread"]
async fn distinct_search_sessions_memory_and_latency_benchmark() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let db = file_backed_database(directory.path()).await?;
    let project = project::ActiveModel {
        name: Set("Search session benchmark".to_string()),
        archived: Set(false),
        position: Set(0),
        ..Default::default()
    }
    .insert(&db)
    .await?;

    let mut note_ids = Vec::new();
    for (index, (title, content)) in [
        ("Refactor search fixture", REFACTOR_NOTE),
        ("Editing search fixture", EDITING_NOTE),
    ]
    .into_iter()
    .enumerate()
    {
        let note = note::ActiveModel {
            title: Set(title.to_string()),
            project_id: Set(Some(project.id)),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(content.to_string()),
            file_missing_since: Set(None),
            created_at: Set(index as i64 + 1),
            updated_at: Set(index as i64 + 1),
            ..Default::default()
        }
        .insert(&db)
        .await?;
        note_ids.push(note.id as u32);
    }

    let mut used_queries = HashSet::new();
    let cases_per_fixture = QUERY_COUNT / 12;
    let mut cases = distinct_query_windows(
        REFACTOR_NOTE,
        "Refactor search fixture",
        note_ids[0],
        cases_per_fixture,
        &mut used_queries,
    )?;
    cases.extend(distinct_query_windows(
        EDITING_NOTE,
        "Editing search fixture",
        note_ids[1],
        cases_per_fixture,
        &mut used_queries,
    )?);
    assert_eq!(cases.len(), QUERY_COUNT);
    rebuild_search_index(&db).await?;

    emit_idle_phase("baseline").await;

    let first_sweep = run_sweep(&db, &cases).await?;
    eprintln!(
        "SEARCH_SESSION_SWEEP index=1 queries={} hits={} total_ms={} p50_query_us={} p95_query_us={}",
        cases.len(),
        first_sweep.queries_matching_expected_result,
        first_sweep.elapsed.as_millis(),
        first_sweep.p50_query.as_micros(),
        first_sweep.p95_query.as_micros(),
    );
    emit_idle_phase("after_first_sweep").await;

    let second_sweep = run_sweep(&db, &cases).await?;
    eprintln!(
        "SEARCH_SESSION_SWEEP index=2 queries={} hits={} total_ms={} p50_query_us={} p95_query_us={}",
        cases.len(),
        second_sweep.queries_matching_expected_result,
        second_sweep.elapsed.as_millis(),
        second_sweep.p50_query.as_micros(),
        second_sweep.p95_query.as_micros(),
    );
    emit_idle_phase("after_second_sweep").await;

    anyhow::ensure!(
        first_sweep.queries_matching_expected_result == QUERY_COUNT,
        "every query must resolve to its independently expected fixture note and source range"
    );
    anyhow::ensure!(
        second_sweep.queries_matching_expected_result == QUERY_COUNT,
        "the repeated sweep must preserve each expected fixture note and source range"
    );

    Ok(())
}
