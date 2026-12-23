# Castle

**A local workspace for notes, ideas, and the work they become.**

Write a brief, turn a sentence into a task, organize it on a board, and bring the
board back into your notes. Castle keeps your writing and planning connected in
one desktop app, with your workspace stored on your computer.

![A project board in Castle, with lists, cards, and saved views](images/board.jpg)

## Write and connect ideas

- **Markdown notes** with tables, code highlighting, images, and Mermaid diagrams.
- **Write, Read, and Side by side** views, with an outline for jumping between sections.
- **Links and backlinks** between notes, boards, lists, and cards. Readable links
  remember previous names when you rename an item.
- **Live board views inside notes** for project dashboards and planning documents.
- **Smart editing** for lists, checkboxes, paired characters, link pasting, and
  moving lines, plus optional Vim mode.
- **Files in their own format:** open Markdown, JSON, and plain text files, or
  import a folder into your workspace.

![A Markdown note in Castle with tables, links, and a navigable outline](images/note.jpg)

## Plan work your way

- **Kanban boards** with draggable cards and lists.
- **Rich cards** with descriptions, labels, checklists, attachments, related notes,
  due dates, and optional reminders.
- **Custom fields** for text, numbers, dates, checkboxes, choices, and URLs.
- **Filters, sorting, and saved views** to keep the same board useful for different purposes.
- **Reusable board templates** for a workflow you want to start again.
- **A calendar and Home overview** for upcoming work, overdue cards, and recent items.

Select text in a note to create a connected card, or create a linked note from a
card when it needs more room.

## Capture quickly, find it later

Use **Quick Capture** to save a note or task without interrupting what you are
doing. Search across notes and board content, including card descriptions, with
a preview before opening the matching item.

![Workspace search in Castle, with results and a highlighted note preview](images/search.jpg)

The command palette puts creation, navigation, themes, and settings within reach
of the keyboard. Pin important items, keep several tabs open, and choose the
theme, typography, and editor layout that suit you.

## Keep your work close

- Your workspace lives locally; an account is not required.
- Autosave and automatic local backups help protect ongoing work.
- Deleted items go to **Trash**, where you can restore them.
- Export and import a complete workspace archive to move or restore your work.
- Export individual notes and boards when you want to share them.

## Work with an agent, if you want

Castle can connect to trusted local agents through optional **MCP access**.
Ask an agent to find a note, turn a plan into a board, update a checklist, or
move completed work to Done.

Agent access is off by default. Enable it in **Settings → Agent Access** when
you are ready. See the [agent setup guide](guides/agent-access.md) for installation
details and example requests.

## Download

Get the Windows app from the [Releases page](https://github.com/BeratHundurel/castle/releases/latest).

- **Intel or AMD PC:** choose `x64`; **Windows on ARM:** choose `arm64`.
- **Install:** download `castle-setup-x64.msi` (or `castle-setup-arm64.msi`).
- **Portable:** extract `castle-windows-x64.zip` (or `castle-windows-arm64.zip`)
  and run `castle.exe`. The matching `castle-mcp.exe` helper is included.
- **MCP helper only:** use `castle-mcp-windows-x64.zip` or
  `castle-mcp-windows-arm64.zip`.

The release tag identifies the version. Executable names stay the same across
updates, so shortcuts and MCP configuration keep their paths. Checksums are in
`sha256sums.txt`.

Windows may show a SmartScreen warning because the release files are not yet
code-signed.

**Linux support is in progress.** A Linux release is being prepared, but desktop
testing is still underway. It is not ready to recommend as a tested release yet.
The screenshots above show the Windows app.

On first launch, Castle includes a welcome note and a starter board to explore.

## License

[Apache-2.0](LICENSE)

Built with Rust and [GPUI Kit](https://github.com/longbridge/gpui-kit).
