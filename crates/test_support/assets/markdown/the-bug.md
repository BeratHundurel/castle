# The Bug That Looked Like SQLite

Castle had a bug that was unusually good at pointing us in the wrong direction.

It first appeared in the Trash workflow. A note could be moved to Trash and restored a few times, and then the application would slowly stop behaving like itself. Restoring might stop working. A note would remain on “Loading note…” forever. A board would open without its lists. Creating a project would succeed, but the sidebar would not update.

Restarting Castle fixed everything.

That last detail made the database look guilty. The data was still present after a restart, so it was natural to suspect a stuck SQLite connection, an unfinished transaction, or a connection leak. The symptoms were also easiest to reproduce through Trash and Restore, which had recently added several asynchronous database operations.

The database was involved, but it was not the real problem.

## The first theory: restore was losing data

The earliest reports looked like ordinary restore bugs:

- A restored note could not be opened.
- Another note restored successfully but stayed on its loading screen.
- A restored board appeared empty.
- The application sometimes needed an additional restart before the restored data became visible.

We started where the evidence pointed. Restore queries were checked, parent-child behavior was corrected, board lists and entries were preserved, and tests were added for restoring nested data. These changes were useful because there were real correctness gaps in the new Trash implementation.

They did not fix the application-wide freeze.

That distinction was easy to miss. The restore code became more correct, so some test cases improved and the problem became less frequent. But the underlying failure could still be triggered after several repetitions.

## The fixes that looked reasonable but were incomplete

Several approaches made sense locally but did not explain the whole application becoming stale.

### Reloading more views

One response was to refresh the sidebar, Home, Trash, and open boards after a restore. This helped when a view simply held an old snapshot. It could not help when the foreground executor was no longer getting enough time to apply the result of the refresh.

In that state, asking for another reload only added more work to the same blocked path.

### Treating empty data as a restore failure

An empty board looked as if its lists had been deleted. In reality, the board view often rendered its initial empty state before its asynchronous load could finish. The data was still in SQLite and reappeared after restarting the application.

The empty screen was a consequence, not the cause.

### Increasing the connection pool

Allowing more SQLite connections reduced contention and made the failure take longer to reproduce. It was a useful performance improvement because Castle loads several independent workspace snapshots during startup.

It was not a complete fix. A larger pool only postpones starvation when work is running on the wrong executor.

### Adding more task ownership and cancellation

Another reasonable idea was to retain load tasks and cancel old ones when tabs closed or new refreshes started. Cancellation is normally the right GPUI pattern for work that no longer matters.

Here it added lifecycle complexity without addressing the central issue. Rapidly creating and destroying Markdown editor entities also meant rapidly creating and cancelling their timers, subscriptions, inputs, and load tasks. The application could still reach the same bad state through tab churn without touching Trash at all.

That finding was important: Trash was only the easiest trigger.

## The clue that changed the investigation

Further testing showed that the same failure could happen by quickly opening and closing tabs. Once it happened, unrelated operations failed together:

- Notes stayed on their loading state.
- Boards displayed their empty state.
- Trash showed skeleton rows indefinitely.
- Home did not finish refreshing.
- New projects were written but did not appear in the sidebar.

This was too broad to be a broken restore query. It looked more like the part of the application responsible for applying asynchronous results had stopped making progress.

We reproduced the issue against an isolated copy of the database and sampled the busy UI thread. The hot path included SQLx waiting in `acquire_permit`, reached from an `AppShell` refresh task running on GPUI’s foreground executor.

That was the first root cause.

## What was actually happening

Castle uses two asynchronous worlds:

- GPUI’s foreground executor, where entity state and UI updates happen.
- Tokio, which SeaORM and SQLx expect for database work.

Some Castle tasks were created with `cx.spawn` and then awaited SeaORM queries directly inside those tasks. The code looked natural:

```rust
cx.spawn(async move |this, cx| {
    let rows = load_workspace_rows(&db).await?;
    this.update(cx, |this, cx| {
        this.apply(rows);
        cx.notify();
    })?;
    Ok(())
});
```

The problem is that `cx.spawn` creates foreground work. If the SQLx future is waiting for a pool permit and repeatedly wakes itself, GPUI keeps polling that database future on the same executor needed to apply completed UI results.

The application was not deadlocked in the traditional sense. It was busy. One foreground task could consume almost an entire CPU core while the work that would make the interface useful waited behind it.

This explains why every screen appeared broken at once and why a restart fixed it immediately.

It also explains why database-only tests initially passed. We ran twenty Trash and Restore cycles against a pool limited to two connections, and they completed quickly. Transactions were being committed and connections were being returned. The leak was not in the restore transaction.

The failure was caused by where the future was being polled.

## Moving database work to the correct runtime

Database operations now run on Tokio. The GPUI foreground task waits only for Tokio’s join result and then applies the finished snapshot:

```rust
let runtime = tokio::runtime::Handle::current();

cx.spawn(async move |this, cx| {
    let result = runtime
        .spawn(async move { load_workspace_rows(&db).await })
        .await;

    this.update(cx, |this, cx| {
        this.apply_result(result);
        cx.notify();
    })
    .ok();
})
.detach();
```

The same separation is now used for the operations that were part of the failure path:

- Home and Trash loading
- Workspace and sidebar snapshots
- Note and board loading
- Trash moves and restores
- Permanent deletion and Empty Trash
- File-backed note cache updates

The rule is simple: Tokio performs database I/O; GPUI applies UI state.

## Why the first root fix was still not enough

After moving the database work, repeated Trash and Restore cycles became stable. A harsher test—closing and reopening the same note one hundred times—still revealed a second problem.

Each reopen created a new Markdown editor entity. Each editor owns several input states, subscriptions, cursor timers, outline state, and asynchronous loading work. Closing the tab dropped all of it. Repeating that lifecycle quickly produced heavy foreground timer activity and could again leave the application consuming a full core.

The correct answer was not another retry or another database connection. Castle should not rebuild the same expensive view every time a tab is temporarily closed.

## Reusing note and board views

`AppShell` now keeps one view entity for each opened note and board. Closing a tab removes the tab, but it does not immediately destroy the editor or board entity. Reopening the item reuses its existing view.

This has several benefits:

- Rapid tab churn no longer creates and destroys timer-heavy editor trees.
- A note that already loaded does not return to a loading screen unnecessarily.
- Board views can explicitly reload their data when reopened.
- Restore can reuse the view without losing the note’s editor state.

The cache is cleared when items are permanently removed, so it does not keep purged content alive indefinitely.

This was the second root fix.

## Making refreshes predictable

The investigation also showed that several independent events could request the same snapshot at almost the same time. A restore, for example, may affect Home, Trash, the sidebar, and workspace search data.

Those refreshes are now single-flight and coalesced. If a refresh is already running, Castle records that another refresh is needed instead of starting a duplicate immediately. When the current refresh finishes, it performs one more pass.

This is intentionally small state:

- `refreshing` says a request is in flight.
- `refresh_pending` says something changed while it was running.

Both flags are necessary. Removing the pending flag can lose the last update. Starting every refresh immediately recreates the original pile-up.

Board loads also use a generation number so an older result cannot overwrite a newer reload. Recent-item and tab-session debounces use the same idea to ignore stale timer completions.

## Updating the UI only after persistence succeeds

Some destructive actions originally removed an item from the sidebar before the database operation completed. Optimistic UI can feel fast, but it made this incident harder to reason about. A failed or delayed write could leave the interface claiming something different from SQLite.

For Trash operations, Castle now waits for successful persistence before removing the item and refreshing affected views. If the write fails, the current state remains visible and the error can be reported without reconstructing optimistic state.

This is slightly less clever and much easier to trust.

## The tests that guard the fix

The final regression coverage tests the failure as a system rather than checking only one SQL statement.

One test repeatedly moves and restores a note twenty times while using a constrained connection pool. It verifies that connections remain available and that note data survives each cycle.

Another GPUI test performs one hundred rapid tab churn cycles. Afterward it verifies all of the things that used to fail together:

- The note finishes loading with the expected content.
- The board reloads with its lists and entries.
- A new database write completes within a timeout.
- The sidebar can load a newly created project.
- Reopening the board shows data added after the churn.

There are also focused tests for restoring nested projects, boards, lists, entries, file-backed notes, and board views without restarting the application.

The important part is not the number one hundred. It is that the test performs useful work after the churn. A loop that only opens and closes tabs could pass while the application is already stuck.

## What we learned

The hardest bugs are often the ones whose symptoms are one layer away from their cause.

Trash and Restore exposed the problem because they caused several reads, writes, refreshes, and view lifecycles to happen close together. SQLite appeared responsible because every visible failure involved missing or stale data. But SQLite had committed the data correctly. GPUI simply could not apply the results reliably while database futures and timer-heavy view destruction were consuming its foreground executor.

The final solution came from separating the problem into three responsibilities:

1. Tokio owns database I/O.
2. GPUI owns entity and interface updates.
3. `AppShell` owns the lifetime and reuse of note and board views.

Once those boundaries became explicit, the extra retries and special-case refreshes stopped being attractive. The application did not need more attempts. It needed each kind of work to run in the right place, with a lifecycle that matched how people actually use tabs.