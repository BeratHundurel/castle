# Agent access

Castle's optional [Model Context Protocol](https://modelcontextprotocol.io/)
server lets trusted local agents work with your workspace. They can search,
create, and update notes and board cards; organize projects, boards, and lists;
and manage labels, checklists, due dates, and reminders.

Open boards and saved notes refresh after an agent changes them. Unsaved editor
changes remain protected. Agent access is off by default, and the server has no
delete tools.

## Windows setup

1. In the MSI installer, include the optional **Castle MCP helper**. For a
   portable installation, extract the entire **castle-windows** ZIP from the
   [Releases page](https://github.com/BeratHundurel/castle/releases/latest).
   It includes `castle.exe` and `castle-mcp.exe`; keep them together. To add just
   the helper to an existing installation, extract the matching
   **castle-mcp-windows** ZIP beside `castle.exe`. Choose `x64` for Intel/AMD PCs
   or `arm64` for Windows on ARM. Older versioned executable downloads remain
   supported.
2. Open **Settings → Agent Access** and choose **Enable MCP**.
3. Restart any Codex clients that were already open so they reload the configuration.

Settings registers the server in the user's Codex MCP configuration. To set up
both supported clients, open the command palette and select **Setup Castle MCP**.
Castle detects Codex and OpenCode through their existing configuration or CLI
on PATH, then adds the installed helper to each detected client's configuration.
Restart those clients to load the changes.

Setup preserves existing Castle registrations, other servers, and configuration
comments. Its notification reports each client's result if only part of setup
succeeds. OpenCode's `OPENCODE_CONFIG` and `XDG_CONFIG_HOME` are respected; inline
configuration and `OPENCODE_CONFIG_DIR` require manual configuration. A project's
configuration can override this global setup. Other MCP-compatible clients can
be configured to launch the helper directly.

For manual Codex registration, replace the example path with your helper's path:

```powershell
codex mcp add castle -- "C:\path\to\castle-mcp.exe"
```

## Local development

Run `make mcp-development-build` once, then start the debug app with `make start`
or `cargo run`. In its command palette, choose **Setup Castle MCP**, then restart
your agent clients. The command builds only `castle-mcp` beside the debug app;
it does not register a server, open a database, or build the desktop app.
Run it again when MCP or its shared dependencies change.

Debug setup registers **`castle-development`** in Codex and OpenCode. It passes
an absolute `--database` path using the same `AppPaths` discovery as the debug
app, including its `.env` / `DATABASE_URL` override. With this repository's
`DATABASE_URL="sqlite:castle.db"`, that means the repository's `castle.db`.
The client launch directory and inherited database environment do not change
which database is opened. Ask your agent to use `castle-development` when you
want it to work with notes and boards saved in your debug app.

The isolated project **`castle-agent-test`** server and the MCP test
launcher use their own database. Release builds still register **`castle`** for the
installed app. Settings → Agent Access in a debug app controls the development
Codex registration. Setup preserves any existing registration under the same
name; it never silently switches an existing development registration to a
different checkout or database. To move it, disable and enable MCP in the
debug app for Codex, and remove the old `castle-development` entry from OpenCode
before running setup again.

The developer and agent helpers share Cargo's configured build cache. The build
command also stages a copy for the agent launcher under `.agent-data`.
See [development workflows](development.md) for isolated testing and focused
verification.

## Reading notes efficiently

- `list_notes` and `search_notes` return `data: { items, next_after_id }`,
  not a bare array. The default page size is **20**, with an explicit range of
  **1–50**; invalid limits are rejected rather than silently clamped.
- Results use ascending note ID order, not pin or modification order. Pass
  `next_after_id` back as `after_id` with the same project filter (and search
  query) until it is `null`. This keyset pagination does not use offsets or
  count the whole vault, and listing selects only summary fields—not content.
  Pages are live reads, not a frozen snapshot: new higher-ID notes can appear,
  and deleted or newly inactive notes disappear.
- `get_notes` reads **1–5 distinct note IDs** in request order with compact
  content-only results. It fetches the requested rows in one database query;
  each result has `note_id`, `data`, and `error`, so one unavailable note does
  not hide the others. It returns up to **2000 Unicode characters per note**
  by default, configurable through `max_chars` within **1–4000**.
- Continue a long note with `get_note_content`, using that note's `next_offset`
  as `offset` until it is `null`. Offsets count Unicode characters, not bytes.
  This tool defaults to **4000 characters**, with `max_chars` within **1–8000**.
  Empty content and an offset exactly at the end return an empty final chunk;
  an offset past the end is an error. If a note changes during reading, restart
  from offset zero. Neither pagination nor content chunks promise a snapshot.
- Compact reads omit paths, project metadata, and relationships, but retain
  identity, title, `updated_at`, and `file_missing`. File-backed notes read the
  current file, falling back to cached content when unavailable. These tools
  bound response size, not the size of the source file read into memory.
- `get_note` remains available, unchanged, when full content and metadata are
  required. Prefer compact reads when summarizing several notes.

**Client migration:** code that consumed the old `list_notes` or `search_notes`
array must now read `data.items` and follow `data.next_after_id`. Rebuild the MCP
helper and restart connected clients to refresh their tool schemas.

For example, list the first page with:

```json
{ "limit": 20 }
```

If it returns `next_after_id: 42`, request the next page with:

```json
{ "limit": 20, "after_id": 42 }
```

Then read selected notes with `get_notes`:

```json
{ "note_ids": [12, 19, 42], "max_chars": 2000 }
```

If note 19 returns `next_offset: 2000`, continue it with `get_note_content`:

```json
{ "note_id": 19, "offset": 2000, "max_chars": 4000 }
```

## Things to try
 
- “Create a Launch project with a Roadmap board and Todo, Doing, and Done lists.”
- “Find the release brief and add a section for open questions.”
- “Add a QA checklist and a reminder to the release card.”
- “Find cards mentioning authentication.”
- “Move the finished release checklist card to Done.”

## Access to your data

The helper runs locally and has direct access to the configured Castle workspace.
Enable it only for clients you trust; keep it off when you do not need agent
access. Do not expose the server over a network.

Linux release testing is still in progress. Platform-specific setup instructions
will follow when that release is ready.
