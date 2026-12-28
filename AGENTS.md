# Castle

Rust notes and Kanban app built with GPUI Kit (`gpui-kit`).

## Working agreement

- For GPUI framework work, load the `gpui` skill and only the references the change needs. Check APIs in current source, not memory.
- Own state by behavior/lifecycle; controlled-value copies need a sync contract.
- Use domain/GPUI names. No `unwrap()` or comments repeating code.
- Apply reversible, low-risk changes without confirmation; retain undo/recovery.
- Avoid cold builds: run tests with the `cargo t` alias, which reuses `target/agent-tests`, and leave `CARGO_TARGET_DIR` unset.

## Conventions

- Prefer GPUI Kit semantic controls, shared components, and shared `Action`s; one command implementation serves toolbar, menu, context menu, and shortcut.
- Keep `render` declarative and side-effect-free: stable domain `ElementId`s; no per-frame entities, subscriptions, or focus handles; no persistence, network, or `cx.notify()` loops in render, prepaint, or observers. Use `RenderOnce` for values and `Entity<T>` only for persistent behavior.
- Use `cx.theme()` and rem helpers; reserve raw colors, radii, and `px(...)` for token definitions, measured geometry, or platform boundaries. Handle focus, keyboard, disabled, overlay, and accessibility explicitly.
- Keep scrollbar overlays outside the scrolled content, bound to the scroll owner's viewport. Verify top/bottom reachability and overlay anchoring; wheel movement or a clickable track alone proves neither.
- Model async as pending/success/failure and discard stale revisions. Run SeaORM/SQLx on Tokio and apply results on the foreground executor, never blocking it.

## Verification

- Give reproducible bugs an independent regression test at the lowest proving layer: pure state/geometry, then context, then `VisualTestContext`. Cover pointer and keyboard paths, identity, focus, disabled, empty/loading/failure states, and resource release where relevant. No script regression suites.
- While iterating: `cargo t -p <package> <filter>`, keeping the same `-p` set to avoid rebuilds. Subagents run only this.
- Before handoff: `cargo t -p a -p b` for all affected packages, then `make check` once. Include `castle-mcp` only when MCP or the storage contracts it uses change.
- Report automated and visual checks separately.
- For search or editor navigation changes, follow `crates/test_support/search-testing.md`.

## Data and MCP

- Use **castle-agent-test** and `make start-agent`; both use `.agent-data`, where reads/writes need no approval. After MCP changes, run `make mcp-development-build` and restart the connection.
- Access saved development or installed-app data only when requested, and never copy it into tests by default. Release builds ignore `DATABASE_URL` and open the installed app's data.
- Test client setup with temporary config fixtures, not global configuration. JSON-RPC goes to stdout, diagnostics to stderr.
