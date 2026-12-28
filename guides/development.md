# Development workflows

## Developer workspace

Use `make start` for your normal debug app and saved development data.
Run `make mcp-development-build` when you need its MCP helper, then choose
**Setup Castle MCP** in the app and restart your agent clients.
The app registers **castle-development** with its absolute database path.
Your `.env` and saved data stay in this workflow.

## Agent workspace

The trusted project `.codex/config.toml` registers **castle-agent-test**.
It uses `.agent-data/castle.db`, where agents can freely create, edit,
and read test records. It is independent of the developer's database.
This ignored workspace is inside the checkout, independent of Cargo's target
directory or an external cache wrapper's symlinks and cleanup.
Restart Codex after changing this project configuration.

Use `make start-agent` when an agent needs to inspect the desktop app using
the same isolated data. It sets `DATABASE_URL` only in the child process;
the repository's `.env` remains unchanged.

The agent launcher builds the helper if its staged executable is missing.
Subsequent launches reuse it without invoking Cargo. Build output is located
using Cargo's reported executable path, including custom target directories
and build-cache wrappers. Development and agent builds share the configured
Cargo cache; the agent executes a per-session copy so Windows does not lock
the staged helper during a rebuild.

Run `make mcp-agent-build` after changing MCP or shared dependencies that affect
its behavior or schema. Restart the agent's MCP connection to load the new
helper. This does not reset test data. `make mcp-development-build` uses the
same build step, so a second compilation is unnecessary.

Agent tool approval is set to `approve` only for this isolated project server.
The developer and installed server configurations are untouched.
The setting is documented in the [Codex configuration reference](https://developers.openai.com/codex/config-reference).

## Build profiles

| Profile | Use | Trade-off |
| --- | --- | --- |
| `dev` (default) | `make start`, tests | Line tables only: backtraces show Castle's files and lines, but debuggers cannot show variables. |
| `debugging` | `cargo run --profile debugging` | Full debug info for workspace crates. Builds its own dependencies and links more slowly. |
| `release` | Shipped binaries | Optimized for runtime speed with full LTO and one codegen unit, so it builds slowly. Ignores `DATABASE_URL` and `.env`, so running it opens the installed app's data. |

`.cargo/config.toml` links Windows builds with LLD, which ships with the Rust
toolchain. Keep `calendar`, `workflow` and `storage` free of GPUI: their UI
lives in `calendar_ui` and `workflow_ui`, so editing it does not rebuild
storage, and the MCP server compiles without the UI framework. The
architecture test enforces this.

To find slow crates, run `cargo build --timings`.

## Verification during iteration

| Change | Check |
| --- | --- |
| Focused behavioral tests during iteration | `make test-package PACKAGE=<name> TEST=<filter>` |
| Affected package suites before handoff | `make test-package PACKAGE="storage document_editor"`, then `make check` once |
| Documentation or public API changes | Add `DOCS=1` to `make test-package` |
| Comprehensive package verification | `make check-package PACKAGE=<name>` (formatting, Clippy, tests, doctests) |
| Broader application tests | `make test` (excludes shell and MCP) |
| MCP tools, transport, or shared storage/entity/migration contracts affecting MCP | `make test-mcp` |
| App MCP registration/setup | `make test-package PACKAGE=app` |
| Every workspace package, including shell and MCP | `make test-full` |

Format touched Rust files during iteration. `TEST` is a test-name substring;
omit it to run the selected packages' full suites. Use `TEST_TARGET=lib` to
compile only library tests, or an integration target name such as
`TEST_TARGET=architecture`. Multiple package names are space-separated inside
`PACKAGE="..."` so Cargo builds them together. Doctests run for all selected
packages when `DOCS=1`, independently of the test-name filter.

All verification test builds reuse `target/agent-tests`, including architecture,
performance, and doctests. Normal app/MCP builds keep their configured target;
Clippy keeps its existing target (mbx manages a check lane automatically).
The first test run may need to populate the new target; later runs reuse it.
An explicit `CARGO_TARGET_DIR` overrides this default. Leave it unset normally;
do not create a new target per task or subagent. Tests sharing this directory
still serialize their Cargo builds, so consolidate package suites at handoff.
Subagents run focused tests, and the coordinating agent runs the consolidated
suites and `make check` once after their changes are integrated.

Ordinary UI/editor/board iteration does not require MCP smoke tests.
Cross-package behavioral changes still need the corresponding package suites.
Follow the search/editor regression contracts when those features change.
Read the **Regression contracts** and **Verification** sections in
[`crates/test_support/search-testing.md`](../crates/test_support/search-testing.md) for those tasks.

`make bootstrap` checks required tool availability. `make bootstrap-full` also
runs `cargo check --workspace` after toolchain or dependency changes. Neither
starts, builds, or tests an MCP server.

## MCP scripts

All MCP scripts are grouped under `scripts/mcp`:

- `build.ps1`: builds the helper and stages the agent copy.
- `run-agent.ps1`: starts the isolated server; rejects database paths outside
  `.agent-data` (in-memory test databases are allowed).
- `smoke.ps1`: verifies initialization and tool discovery using an in-memory
  database, directly or through the agent launcher.

No global registration script is needed for agent testing; the project config
is the entry point. Your development data is configured through the app.
