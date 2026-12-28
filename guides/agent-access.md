# Agent access

Castle can let trusted local agents work with your workspace through an optional
[Model Context Protocol](https://modelcontextprotocol.io/) (MCP) server. Agents
can search, create, and update notes and cards, organize projects and boards, and
manage labels, checklists, due dates, and reminders.

Open boards and saved notes refresh when an agent changes them, and your unsaved
edits stay protected. Agents can remove board workflows and recurring task
series, but have no tool for deleting projects, boards, lists, cards, or notes.

## Set up on Windows

1. Make sure `castle-mcp.exe` is beside `castle.exe`:
   - **Installer:** include the optional **Castle MCP helper**.
   - **Portable ZIP:** it is already included; keep both files together.
   - **Existing installation:** extract the matching **castle-mcp-windows** ZIP
     from the [Releases page](https://github.com/BeratHundurel/castle/releases/latest)
     beside `castle.exe` (`x64` for Intel/AMD, `arm64` for Windows on ARM).
2. Register it with your agent:
   - **Codex:** open **Settings → Agent Access** and choose **Enable MCP**.
   - **Codex and OpenCode:** run **Setup Castle MCP** from the command palette.
     It configures each client it finds and reports the result.
3. Restart any agent clients that were already open.

Setup keeps your other servers, comments, and any existing Castle entry.

### Manual setup

Any MCP client can launch `castle-mcp.exe` directly. For Codex, use your own path:

```powershell
codex mcp add castle -- "C:\path\to\castle-mcp.exe"
```

OpenCode also needs manual setup if you use inline configuration or
`OPENCODE_CONFIG_DIR`. If Castle does not appear in one project, check whether
that project's own configuration overrides the global one.

Linux instructions will follow when that release is ready.

## Things to try

- “Create a Launch project with a Roadmap board and Todo, Doing, and Done lists.”
- “Find the release brief and add a section for open questions.”
- “Add a QA checklist and a reminder to the release card.”
- “Find cards mentioning authentication.”
- “Move the finished release checklist card to Done.”

## Your data

Agent access is off by default. The helper runs locally and can reach your whole
workspace, so enable it only for clients you trust, and never expose it over a
network.

To connect an agent to a debug build, see [Development](development.md#agents-and-mcp).
