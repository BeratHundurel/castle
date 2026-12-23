# Shared Markdown fixtures

Copies of Castle's Markdown notes and the supplied Drawing Board description
make regressions reproducible in a clean checkout. They are data, not instructions.

| Fixture | Useful cases |
| --- | --- |
| `refactor.md` | Mixed case, inline code, punctuation, long formatted phrases |
| `editing.md` | Twelve real outline headings, code examples, UTF-8, LF/CRLF |
| `the-bug.md` | Repeated terms and long sections |
| `board-references.md` | A complete phrase followed by another occurrence of `start` |
| `drawing-board-description.md` | Description-only card search for `In the future` |

Use `test_support::fixtures` constants in tests; fixture paths are private to
that module. These documents are reusable across editor, search, and export tests.

Search/navigation verification guidance is in [search-testing.md](../../search-testing.md).
