# Development

You need Rust, PowerShell 7 (`pwsh`), `make`, `watchexec`, and `cargo-nextest`.

## Run the app

`make start` runs the debug app with your development data and restarts it when
Rust files change. `DATABASE_URL` in `.env` selects the database.

| Profile | Use | Trade-off |
| --- | --- | --- |
| `dev` (default) | `make start`, tests | Backtraces show files and lines, but debuggers cannot show variables. |
| `debugging` | `cargo run --profile debugging` | Full debug info for workspace crates; slower to build and link. |
| `release` | Shipped binaries | Tuned for runtime speed, so it builds slowly. Ignores `DATABASE_URL` and `.env`: running it opens the installed app's data. |

Windows builds link with LLD, which ships with the Rust toolchain. To find slow
crates, run `cargo build --timings`.

`calendar`, `workflow`, and `storage` must not depend on GPUI. Their UI lives in
`calendar_ui` and `workflow_ui`, so UI edits do not rebuild storage and the MCP
server compiles without the UI framework. `make check` enforces this.

## Test

| Goal | Command |
| --- | --- |
| Run a few tests | `cargo t -p storage <name-substring>` |
| Test whole packages | `cargo t -p storage -p document_editor` |
| Test everything | `cargo t --workspace` |
| Check formatting, Clippy, and architecture | `make check` |
| Run Clippy alone | `cargo lint` |

`t` and `lint` are aliases in `.cargo/config.toml`. `cargo t` accepts any
[nextest](https://nexte.st) option; `--lib` or `--test <target>` compiles less.
Tests build into `target/agent-tests`, so the first run is slow and later ones
reuse it.

Search and editor changes have extra
[regression contracts and performance probes](../crates/test_support/search-testing.md).

## Agents and MCP

Each server uses its own database:

| Server | Data | Registered by |
| --- | --- | --- |
| `castle` | Installed app | [Installed app setup](agent-access.md) |
| `castle-development` | Your debug app | **Setup Castle MCP** in the debug app |
| `castle-agent-test` | `.agent-data/castle.db`, for agents to change freely | `.codex/config.toml` in this repository |

To let an agent use your development data, run `make mcp-development-build`, choose
**Setup Castle MCP** in the debug app's command palette, and restart the agent.
Setup never repoints an existing `castle-development` entry. To switch checkout
or database, turn MCP off and on in the debug app for Codex; for OpenCode, remove
the old entry and run setup again.

`make start-agent` opens the debug app on the agent test data without touching
your `.env`.

After changing the MCP server or its shared dependencies, rebuild the helper with
`make mcp-development-build` and restart the agent. This keeps all data. The
scripts behind these commands are in `scripts/mcp`.
