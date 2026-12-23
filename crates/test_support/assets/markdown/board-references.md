# Readable Board References

This note is a quick tour of Castle's new human-readable workspace references.

## Link syntax

- Board: [[board:Castle Board]]
- List: [[list:Castle Board / TODO]]
- Card: [[card:Castle Board / DONE / Add MCP Server|Open Add MCP Server]]
- Notes can use the same completion flow with [[note:Features]].

What a great start to be here

References use the shortest unique breadcrumb, while project and hierarchy context appears only when it is needed.

## Live board projections

![[board:Castle Board]]

A board transclusion must occupy its own Markdown line. It shows All cards by default. To target a saved view, add a fragment such as ![[board:Castle Board#View Name]].

## Fast writing

- Type [[ to browse notes, boards, lists, and cards.
- Type ![[ to browse boards and saved views.
- Use /board, /list, /card, or /board-view at the start of a line or after whitespace.
- Continue after / to refine hierarchy, or after # to refine saved views.
- Arrows navigate; Enter or Tab accepts; Escape dismisses.

## Rename-safe and ambiguity-safe

Castle resolves readable links through a shared workspace catalog. Historical aliases keep a link stable after renaming a project, board, list, card, or saved view. If two active targets match, Castle leaves the reference unresolved and offers the picker instead of silently choosing.

## Derived indexing

The note stores readable text. Castle's derived workspace_link index retains the resolved internal target IDs for reliable navigation and refresh, without exposing those IDs in the document.

## Try it

1. Edit the card link and type [[card:Castle Board / .
2. Type /board-view on a fresh line and choose a board.
3. Rename a board item, then revisit this note to see the alias binding preserved.
