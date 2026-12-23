# Search and editor verification

Shared documents are described in [the fixture README](assets/markdown/README.md).

## Regression contracts

- **Search:** correct result identity, ranking, deduplication, limits, complete
  source selections, and preview agreement. A nonempty result is insufficient.
- **Formatting:** preserve original case and UTF-8 offsets across accents,
  identifiers, punctuation, emphasis, code, links, blockquotes, tables, and CRLF.
- **Freshness:** reuse an unchanged index; reflect saved editor/card changes and
  concurrent refreshes; exclude deleted/archived items; roll back failed rebuilds.
- **Navigation:** target the real heading or phrase, preserve source, keep the
  destination visible, and let the latest request win during loading or resize.
  Pending retries must yield to typing, pointer input, and user scrolling.
- **Editor integration:** outline pointer/keyboard paths, painted heading feedback,
  all twelve Editing headings and split mappings, final headings, focus restoration,
  save-to-search freshness, and the app's actual key bindings.
- **Resources:** closing/replacing search releases the parsed preview entity;
  repeated queries keep SQL shape and matcher allocations bounded.

Use literal expected phrases and independently located destinations. Never derive
the oracle from the matcher/parser being changed. Preserve these missions rather
than internal helper names or exact pixel centering.

Fixtures use isolated databases/settings/save directories. Drain and quit GPUI
test apps while their Tokio runtime is alive. Review failures against intended
behavior before changing production code or an expectation.

## Verification

Run the affected package lanes, then workspace checks:

| Change | Package lane |
| --- | --- |
| Index, ranking, matching, freshness | `make check-package PACKAGE=storage` |
| Search preview/controller/lifecycle | `make check-package PACKAGE=command_palette` |
| Editor/outline/navigation/save | `make check-package PACKAGE=document_editor` |
| Bindings / dialog focus / tab ownership | `app` / `shell` respectively |

Finish with `make check` and `make test-full`. Canonical lane details are in
`AGENTS.md`.

## Performance probes

Normal tests enforce structural SQL/allocation budgets and resource release.
Keep machine-dependent latency and process memory measurements in explicit probes.

```sh
make test-perf PACKAGE=storage TEST_TARGET=search_sessions TEST=distinct_search_sessions_memory_and_latency_benchmark IGNORED=1
make test-perf PACKAGE=storage TEST_TARGET=search_memory TEST=file_backed_broad_search_heap_benchmark IGNORED=1
```

The session probe checks the expected note/title/source span for two sweeps of
120 distinct queries across Refactor and Editing. Results are dropped after each
query; the connection stays open. Sample only the `search_sessions-*` child
during its three marked idle phases to compare working set/private bytes,
excluding Cargo and compilers.

The broad-search probe validates identities and drops results before measuring
retained **thread-local Rust allocations**. It excludes SQLite/native allocations,
other threads, and process working set. Neither probe measures the complete app.

## Manual acceptance

After rebuilding and restarting Castle:

1. In Refactor, search for `and PartialEq, Eq where appropriate`, including
   uppercase and backtick variants. Preview and opened source should preserve
   case and highlight the complete formatted phrase.
2. In Board References, search for `What a great start to be here`. Select the
   phrase, not the later `start`.
3. Search for `What we learned` and the Editing heading `Paste a link without
   leaving the keyboard`. Open results with the note new, already open, or
   scrolled elsewhere. The destination should be immediately visible.
4. Save changes while search stays open, then change the query. Old text should
   disappear and new text become searchable without reopening search.
5. Alternate short/long queries, previews, note openings, and search closures.
   Idle memory should settle across batches; assess typing separately from
   the intentional 80 ms debounce. Content changes can require an index rebuild.
6. Search Drawing Board for `In the future`: identify the card, preview its
   description, and open it inside its board.
