# Castle

Rust notes and Kanban app built with GPUI Kit (`gpui-kit`).

## Working agreement

- Inspect affected code/tests; use current source APIs. Consult re-exports/component docs only when needed.
- For GPUI framework work, load `gpui`; read only references needed for the change.
- Own state by behavior/lifecycle; controlled-value copies need a sync contract.
- Use domain/GPUI names; split unclear ownership. No `unwrap()` or comments repeating code.
- Apply reversible, low-risk changes without confirmation; retain undo/recovery.

## Castle Conventions

- Prefer GPUI Kit semantic controls, shared components, and shared `Action`s; one command implementation serves toolbar, menu, context menu, and shortcut. Avoid one-off variants and hacks.
- Keep `render` declarative and side-effect-free: stable domain `ElementId`s, no per-frame retained entities/subscriptions/focus handles, `RenderOnce` for values and `Entity<T>` only for persistent behavior. No persistence/network requests or `cx.notify()` loops in render, prepaint, or observers.
- Use `cx.theme()` plus rem helpers; reserve raw colors, radii, and `px(...)` for token definitions, measured geometry, or platform boundaries. Make focus, keyboard, disabled, overlay, and accessibility explicit.
- Keep scrollbar overlays outside content that receives the scroll offset, using the scroll owner's viewport bounds. For scrolling changes, verify top/bottom reachability and fixed overlay geometry relative to the viewport; wheel movement or a clickable track alone does not prove correct anchoring. See the `gpui` layout/scrolling reference.
- Model async as pending/success/failure, discard stale revisions, and never block the foreground executor: run SeaORM/SQLx on Tokio, apply results on the foreground executor.
- Test the lowest proving layer (pure state/geometry, then context, then `VisualTestContext`), covering pointer and keyboard paths, identity, focus, disabled, and empty/loading/failure states.

## Verification

- Add independent regressions for reproducible application bugs; preserve correctness/resource release. No script regression suites. Report automated and visual checks separately.
- During iteration, format touched Rust files and run focused behavioral tests: `make test-package PACKAGE=<name> TEST=<filter>` (optional `TEST_TARGET=lib` or an integration target).
- Before handoff, batch affected package suites with `make test-package PACKAGE="a b"`, then run `make check` once. Add `DOCS=1` for doc/public API changes; `make check-package` remains an opt-in comprehensive check. Tests reuse `target/agent-tests`; leave `CARGO_TARGET_DIR` unset unless explicitly needed. Subagents run focused tests; the coordinating agent runs consolidated checks.
- Broader tests: `make test` excludes shell/MCP; `make test-full` includes all packages. Run `make test-mcp` only for changes affecting MCP. Formatting/Clippy do not replace behavioral tests.

## Safe MCP

- Test with **castle-agent-test** / `.agent-data`; reads/writes need no approval. Access saved development/production data only when requested; do not copy it into tests by default.
- Use temporary config fixtures; do not modify global client configuration during tests. JSON-RPC goes to stdout, diagnostics to stderr.

## Optional references

Consult only for unresolved task-specific questions; read relevant sections:

- `guides/development.md`: MCP setup, builds, and troubleshooting.
- `crates/test_support/search-testing.md`: search regression contracts and performance probes. Unrelated editor/UI changes do not require it.
