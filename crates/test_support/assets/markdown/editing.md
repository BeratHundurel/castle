# Smart Editing in Castle

Castle's Markdown editor is designed to keep ideas moving. The editor handles
the small structural edits for you, so you can stay focused on the essay,
article, or documentation you are writing.

## Start writing immediately

Type an opening delimiter and Castle adds its pair:

```markdown
(|)
```

This works with parentheses, brackets, braces, double quotes, single quotes,
and backticks. The cursor stays inside the pair, and typing a closing delimiter
that is already there moves past it instead of creating a duplicate.

Selecting text before typing a delimiter wraps the selection:

```markdown
Before: a useful phrase
After: (a useful phrase)
```

Smart pairing is active while the source editor is focused. It does not
interfere with Vim normal mode.

## Paste a link without leaving the keyboard

1. Select a short, single-line label.
2. Copy an `http://` or `https://` URL.
3. Paste in the Markdown source editor.

Castle turns the selection into a Markdown link and preserves surrounding
spaces:

```markdown
Read the [Castle guide](https://example.com/castle-guide) next.
```

Normal text paste still works as normal. Smart link paste is intended for a
URL pasted over selected label text.

## Indent and outdent blocks

Use `Tab` to indent the current line or selected lines. Use `Shift+Tab` to
outdent them. This is useful for nested lists, quoted explanations, and code
examples:

```markdown
- Research
  - Sources
  - Notes
```

Keep a block selected when changing several lines at once. The editor keeps
the selection together as the indentation changes.

## Move lines while drafting

Use `Alt+Up` and `Alt+Down` to move the current line, or a selected block of
lines. The text moves without being joined to its neighbor, and the cursor or
selection follows it.

```markdown
First point
Second point ← move this line up
Third point
```

After moving:

```markdown
Second point
First point
Third point
```

This also preserves Windows-style line endings in existing documents.

## Markdown structure shortcuts

Select text when you want to format existing content. With no selection,
Castle inserts a useful placeholder.

| Action | Windows/Linux | Result |
| - | - | - |
| Heading 1–6 | `Ctrl+Alt+1` … `Ctrl+Alt+6` | `#` through `######` |
| Task list | `Ctrl+Shift+9` | `- [ ] Task` |
| Strikethrough | `Ctrl+Shift+X` | `~~text~~` |
| Highlight | `Ctrl+Shift+H` | `<mark>text</mark>` |
| Footnote | `Ctrl+Alt+F` | Adds a reference and definition |
| Toggle task checkbox | `Ctrl+Shift+Space` | Switches `[ ]` and `[x]` |

On macOS, use `Cmd` in place of `Ctrl` for these shortcuts.

### Headings

Use the heading shortcuts to turn a draft title into the right level without
manually counting hash marks:

```markdown
## Main idea

#### Supporting detail

###### Smallest section
```

### Tasks

Select several lines and use the task-list shortcut to turn them into a
checklist. Existing task markers are preserved and blank lines stay blank:

```markdown
- [ ] Gather sources
- [x] Draft the introduction

- [ ] Choose a working title
```

Place the cursor on a task and use `Ctrl+Shift+Space` to check or uncheck it.
`Ctrl+Alt+Space` remains reserved for restoring Castle from the tray.
Plain lines can also be promoted into tasks:

```markdown
Draft conclusion → - [ ] Draft conclusion
```

### Footnotes

Place the cursor after a claim or select the text where the reference should
go, then use the footnote shortcut. Castle inserts the next available number
and appends a definition at the end of the document:

```markdown
Markdown keeps long-form notes readable.[^1]

[^1]: Add the source or explanation here.
```

Existing footnote numbers are detected so new references do not reuse them.
In Preview, references become superscript markers and definitions are grouped
under a Footnotes section; the Markdown source remains unchanged.

## Helpful Markdown continuation

Press Enter after a Markdown structure and Castle continues it on the next
line:

```markdown
- First item
- Second item

1. First step
2. Second step

> A useful quotation
> The next line stays quoted
```

Checked tasks continue as unchecked tasks, and pressing Enter again on an empty
list or quote exits that structure cleanly.

## A comfortable writing rhythm

For an essay or documentation page, a useful flow is:

1. Write rough paragraphs without stopping for formatting.
2. Use headings to give the draft a shape.
3. Turn follow-up ideas into tasks.
4. Paste research links over descriptive labels.
5. Add footnotes where a claim needs a source.
6. Move lines or blocks into a better order as the argument develops.
7. Use strikethrough for text you may want to revisit and highlight for ideas
   that need attention.

<mark>The goal is a writing surface that supports revision without making every small
edit feel like a separate operation.</mark>

Castle is designed to keep small editing actions out of the writer’s way.[^1]

[^1]: This includes automatic pairing, Markdown shortcuts, task toggling, and smart paste behavior.

## Quick reference

| Editing need         | Gesture or shortcut                      |
| -------------------- | ---------------------------------------- |
| Pair punctuation     | Type `(`, `[`, `{`, `"`, `'`, or `` ` `` |
| Indent               | `Tab`                                    |
| Outdent              | `Shift+Tab`                              |
| Move line/block up   | `Alt+Up`                                 |
| Move line/block down | `Alt+Down`                               |
| Heading 1–6          | `Ctrl+Alt+1` … `Ctrl+Alt+6`              |
| Task list            | `Ctrl+Shift+9`                           |
| Toggle task          | `Ctrl+Shift+Space`                       |
| Footnote             | `Ctrl+Alt+F`                             |
| Strikethrough        | `Ctrl+Shift+X`                           |
| Highlight            | `Ctrl+Shift+H`                           |
