use anyhow::{Context as _, Result, anyhow};
use pulldown_cmark::{Event, Parser, Tag};
use serde::Serialize;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

mod content;
mod html;
mod pdf;
mod references;
#[cfg(test)]
mod render_tests;
mod resources;
mod svg;

pub use html::render_html;
pub use resources::{ExportResources, ExportSource};

static NEXT_PRINT_FILE: AtomicU64 = AtomicU64::new(0);
const PRINT_FILE_PREFIX: &str = "castle-print-";
const PRINT_FILE_RETENTION: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug)]
pub enum ExportDocument {
    Note(NoteDocument),
    Board(BoardDocument),
}

impl ExportDocument {
    pub fn title(&self) -> &str {
        match self {
            Self::Note(note) => &note.title,
            Self::Board(board) => &board.title,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NoteDocument {
    pub title: String,
    pub body: String,
    pub format: NoteFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteFormat {
    Markdown,
    PlainText,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardDocument {
    pub title: String,
    pub view_name: String,
    pub columns: Vec<BoardColumn>,
}

impl BoardDocument {
    /// Spreads the columns evenly over rows of up to four. At least one.
    pub(crate) fn columns_per_row(&self) -> usize {
        const MAX_COLUMNS_PER_ROW: usize = 4;
        let count = self.columns.len().max(1);
        count.div_ceil(count.div_ceil(MAX_COLUMNS_PER_ROW))
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardColumn {
    pub title: String,
    pub cards: Vec<BoardCard>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardCard {
    pub title: String,
    pub description: String,
    pub properties: Vec<BoardProperty>,
    pub checklist: Vec<BoardChecklistItem>,
    pub attachments: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardProperty {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct BoardChecklistItem {
    pub title: String,
    pub checked: bool,
}

/// A saved board view shown inside a note.
#[derive(Clone, Debug)]
pub struct EmbeddedBoard {
    pub title: String,
    pub lists: Vec<EmbeddedList>,
    /// Matching cards that `lists` leaves out.
    pub omitted_cards: usize,
}

#[derive(Clone, Debug)]
pub struct EmbeddedList {
    pub title: String,
    pub cards: Vec<EmbeddedCard>,
}

#[derive(Clone, Debug)]
pub struct EmbeddedCard {
    pub title: String,
    pub details: Vec<String>,
}

pub fn render_markdown(note: &NoteDocument) -> Result<&str> {
    if note.format != NoteFormat::Markdown {
        return Err(anyhow!("only Markdown notes can be exported as Markdown"));
    }
    Ok(&note.body)
}

pub fn write_markdown(path: &Path, note: &NoteDocument) -> Result<()> {
    let markdown = render_markdown(note)?;
    fs::write(path, markdown).with_context(|| format!("could not write {}", path.display()))
}

pub fn write_markdown_bundle(
    path: &Path,
    note: &NoteDocument,
    managed_attachment_dir: &Path,
) -> Result<()> {
    let markdown = render_markdown(note)?;
    let Some(managed_prefix) = managed_attachment_prefix(managed_attachment_dir) else {
        return write_markdown(path, note);
    };
    let files = managed_attachment_files(managed_attachment_dir)?;
    let Some(bundle_folder) = markdown_bundle_folder(path) else {
        return write_markdown(path, note);
    };
    let output_dir = path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(&bundle_folder);
    let mut attachment_links = Vec::new();
    for source in &files {
        let Some(file_name) = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            continue;
        };
        let relative_path = format!("{bundle_folder}/{file_name}");
        let absolute_path = source.to_string_lossy().replace('\\', "/");
        let relative_managed_path = format!("{managed_prefix}{file_name}");
        attachment_links.push((absolute_path, relative_path.clone()));
        attachment_links.push((relative_managed_path, relative_path));
    }
    let portable_markdown = rewrite_managed_attachment_links(markdown, &attachment_links);

    if !files.is_empty() {
        let output_parent = output_dir.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(output_parent)
            .with_context(|| format!("could not create {}", output_parent.display()))?;
        fs::create_dir(&output_dir).with_context(|| {
            format!(
                "could not create attachment bundle {}; choose another Markdown file name if the folder already exists",
                output_dir.display()
            )
        })?;
        for source in &files {
            let Some(file_name) = source.file_name() else {
                continue;
            };
            let destination = output_dir.join(file_name);
            fs::copy(source, &destination).with_context(|| {
                format!(
                    "could not bundle attachment {} to {}",
                    source.display(),
                    destination.display()
                )
            })?;
        }
    }

    fs::write(path, portable_markdown)
        .with_context(|| format!("could not write {}", path.display()))
}

fn rewrite_managed_attachment_links(
    markdown: &str,
    attachment_links: &[(String, String)],
) -> String {
    let mut replacements = Parser::new(markdown)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            let destination = match event {
                Event::Start(Tag::Link { dest_url, .. })
                | Event::Start(Tag::Image { dest_url, .. }) => dest_url,
                _ => return None,
            };
            let destination = destination.as_ref();
            let replacement = attachment_links
                .iter()
                .find_map(|(source, target)| (source == destination).then_some(target))?;
            let destination_range = angle_link_destination_range(markdown, range)?;
            Some((destination_range, replacement.clone()))
        })
        .collect::<Vec<_>>();
    replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));

    let mut rewritten = markdown.to_string();
    for (range, replacement) in replacements {
        rewritten.replace_range(range, &replacement);
    }
    rewritten
}

fn angle_link_destination_range(markdown: &str, link_range: Range<usize>) -> Option<Range<usize>> {
    let link_source = markdown.get(link_range.clone())?;
    let open_destination = link_source.rfind("](")? + 2;
    let destination = link_source.get(open_destination..)?.strip_prefix('<')?;
    let destination_end = destination.find('>')?;
    let start = link_range.start + open_destination + 1;
    Some(start..start + destination_end)
}

fn managed_attachment_prefix(attachment_dir: &Path) -> Option<String> {
    let note_id = attachment_dir.file_name()?.to_str()?;
    let parent_name = attachment_dir.parent()?.file_name()?.to_str()?;
    (parent_name == "attachments").then(|| format!("attachments/{note_id}/"))
}

fn managed_attachment_files(attachment_dir: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(attachment_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("could not read {}", attachment_dir.display()));
        }
    };

    let mut files = Vec::new();
    for entry in entries {
        let entry =
            entry.with_context(|| format!("could not read {}", attachment_dir.display()))?;
        if entry
            .file_type()
            .with_context(|| format!("could not inspect {}", entry.path().display()))?
            .is_file()
        {
            files.push(entry.path());
        }
    }
    files.sort();
    Ok(files)
}

fn markdown_bundle_folder(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_string_lossy();
    let mut safe_stem = String::with_capacity(stem.len());
    let mut previous_was_separator = false;
    for character in stem.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_' | '.') {
            safe_stem.push(character);
            previous_was_separator = false;
        } else if !previous_was_separator {
            safe_stem.push('-');
            previous_was_separator = true;
        }
    }
    let safe_stem = safe_stem.trim_matches(['-', '.']);
    let safe_stem = if safe_stem.is_empty() {
        "document"
    } else {
        safe_stem
    };
    Some(format!("{safe_stem}.attachments"))
}

pub fn render_board_json(board: &BoardDocument) -> Result<String> {
    Ok(serde_json::to_string_pretty(board)?)
}

pub fn write_board_json(path: &Path, board: &BoardDocument) -> Result<()> {
    let json = render_board_json(board)?;
    fs::write(path, json).with_context(|| format!("could not write {}", path.display()))
}

pub fn render_board_csv(board: &BoardDocument) -> Result<String> {
    let mut output = String::new();
    write_csv_record(
        &mut output,
        &[
            "Board",
            "View",
            "Column",
            "Card",
            "Description",
            "Properties (JSON)",
            "Checklist (JSON)",
            "Attachments (JSON)",
        ],
    );

    let mut has_rows = false;
    for column in &board.columns {
        if column.cards.is_empty() {
            write_csv_record(
                &mut output,
                &[
                    &board.title,
                    &board.view_name,
                    &column.title,
                    "",
                    "",
                    "[]",
                    "[]",
                    "[]",
                ],
            );
            has_rows = true;
            continue;
        }

        for card in &column.cards {
            let properties = serde_json::to_string(&card.properties)?;
            let checklist = serde_json::to_string(&card.checklist)?;
            let attachments = serde_json::to_string(&card.attachments)?;
            write_csv_record(
                &mut output,
                &[
                    &board.title,
                    &board.view_name,
                    &column.title,
                    &card.title,
                    &card.description,
                    &properties,
                    &checklist,
                    &attachments,
                ],
            );
            has_rows = true;
        }
    }

    if !has_rows {
        write_csv_record(
            &mut output,
            &[&board.title, &board.view_name, "", "", "", "[]", "[]", "[]"],
        );
    }

    Ok(output)
}

pub fn write_board_csv(path: &Path, board: &BoardDocument) -> Result<()> {
    let csv = render_board_csv(board)?;
    fs::write(path, csv).with_context(|| format!("could not write {}", path.display()))
}

fn write_csv_record(output: &mut String, fields: &[&str]) {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        output.push('"');
        if needs_spreadsheet_text_prefix(field) {
            output.push('\'');
        }
        for character in field.chars() {
            if character == '"' {
                output.push_str("\"\"");
            } else {
                output.push(character);
            }
        }
        output.push('"');
    }
    output.push_str("\r\n");
}

fn needs_spreadsheet_text_prefix(value: &str) -> bool {
    value
        .chars()
        .find(|character| !character.is_whitespace() && !character.is_control())
        .is_some_and(|character| matches!(character, '=' | '+' | '-' | '@'))
}

pub fn write_html(path: &Path, html: &str) -> Result<()> {
    fs::write(path, html).with_context(|| format!("could not write {}", path.display()))
}

pub fn write_pdf(
    path: &Path,
    document: &ExportDocument,
    resources: &ExportResources,
) -> Result<()> {
    let bytes = pdf::render_pdf(document, resources)?;
    fs::write(path, bytes).with_context(|| format!("could not write {}", path.display()))
}

pub fn with_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    path.set_extension(extension);
    path
}

pub fn suggested_filename(title: &str, extension: &str) -> String {
    let mut stem = String::with_capacity(title.len());
    let mut pending_separator = false;

    for character in title.chars() {
        if character.is_control()
            || matches!(
                character,
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
            )
        {
            pending_separator = !stem.is_empty();
            continue;
        }
        if character.is_whitespace() {
            pending_separator = !stem.is_empty();
            continue;
        }
        if pending_separator && !stem.ends_with('-') {
            stem.push('-');
        }
        pending_separator = false;
        stem.push(character);
    }

    let stem = stem.trim_matches(['-', '.', ' ']);
    if stem.is_empty() {
        format!("document.{extension}")
    } else {
        format!("{stem}.{extension}")
    }
}

pub fn write_print_page(html: &str) -> Result<PathBuf> {
    let directory = std::env::temp_dir().join("castle").join("print");
    fs::create_dir_all(&directory)
        .with_context(|| format!("could not create {}", directory.display()))?;
    remove_expired_print_files(&directory);

    let print_html = inject_print_script(html);
    for _ in 0..16 {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(anyhow::Error::from)?
            .as_nanos();
        let sequence = NEXT_PRINT_FILE.fetch_add(1, Ordering::Relaxed);
        let path = directory.join(format!(
            "{PRINT_FILE_PREFIX}{}-{timestamp}-{sequence}.html",
            std::process::id()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(print_html.as_bytes())
                    .with_context(|| format!("could not write {}", path.display()))?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("could not create {}", path.display()));
            }
        }
    }
    Err(anyhow!("could not create a temporary print document"))
}

pub fn file_url(path: &Path) -> Result<String> {
    url::Url::from_file_path(path)
        .map(|url| url.to_string())
        .map_err(|_| anyhow!("could not convert the file path to a URL"))
}

fn remove_expired_print_files(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file()
            || !entry
                .file_name()
                .to_string_lossy()
                .starts_with(PRINT_FILE_PREFIX)
        {
            continue;
        }
        let Ok(modified) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        if now
            .duration_since(modified)
            .is_ok_and(|age| age >= PRINT_FILE_RETENTION)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn inject_print_script(html: &str) -> String {
    const PRINT_SCRIPT: &str =
        "<script>window.addEventListener('load', () => window.print(), { once: true });</script>";
    if let Some(body_end) = html.rfind("</body>") {
        let mut print_html = String::with_capacity(html.len() + PRINT_SCRIPT.len());
        print_html.push_str(&html[..body_end]);
        print_html.push_str(PRINT_SCRIPT);
        print_html.push_str(&html[body_end..]);
        print_html
    } else {
        format!("{html}{PRINT_SCRIPT}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_export_preserves_source_and_rejects_plain_text_notes() {
        let source = "# Heading\r\n\r\n- [x] task\n";
        let markdown_note = NoteDocument {
            title: "Note".to_string(),
            body: source.to_string(),
            format: NoteFormat::Markdown,
        };
        let plain_text_note = NoteDocument {
            format: NoteFormat::PlainText,
            ..markdown_note.clone()
        };

        assert_eq!(render_markdown(&markdown_note).ok(), Some(source));
        assert!(render_markdown(&plain_text_note).is_err());
    }

    #[test]
    fn markdown_bundle_copies_managed_files_and_rewrites_only_matching_paths() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let attachment_dir = temporary
            .path()
            .join("app-data")
            .join("attachments")
            .join("42");
        fs::create_dir_all(&attachment_dir)?;
        fs::write(attachment_dir.join("image.png"), b"image bytes")?;
        fs::write(attachment_dir.join("brief.pdf"), b"pdf bytes")?;

        let export_dir = temporary.path().join("export");
        fs::create_dir_all(&export_dir)?;
        let absolute_image_path = attachment_dir
            .join("image.png")
            .to_string_lossy()
            .replace('\\', "/");
        let note = NoteDocument {
            title: "Release plan".to_string(),
            body: format!(
                "![Image](<{absolute_image_path}>)\n\n[Brief](<attachments/42/brief.pdf>)\n\n[Other note](<attachments/43/other.png>)\n\n[External](https://example.com)\n\nCode: `![Copied](<{absolute_image_path}>)`\n\nMention: {absolute_image_path}"
            ),
            format: NoteFormat::Markdown,
        };
        let exported_note = export_dir.join("Release plan.md");

        write_markdown_bundle(&exported_note, &note, &attachment_dir)?;

        assert_eq!(
            fs::read_to_string(&exported_note)?,
            format!(
                "![Image](<Release-plan.attachments/image.png>)\n\n[Brief](<Release-plan.attachments/brief.pdf>)\n\n[Other note](<attachments/43/other.png>)\n\n[External](https://example.com)\n\nCode: `![Copied](<{absolute_image_path}>)`\n\nMention: {absolute_image_path}"
            )
        );
        assert_eq!(
            fs::read(export_dir.join("Release-plan.attachments/image.png"))?,
            b"image bytes"
        );
        assert_eq!(
            fs::read(export_dir.join("Release-plan.attachments/brief.pdf"))?,
            b"pdf bytes"
        );
        Ok(())
    }

    #[test]
    fn board_json_preserves_columns_cards_properties_and_checklist() {
        let board = BoardDocument {
            title: "Release plan".to_string(),
            view_name: "Current".to_string(),
            columns: vec![BoardColumn {
                title: "Doing".to_string(),
                cards: vec![BoardCard {
                    title: "Write release notes".to_string(),
                    description: "Summarize changes".to_string(),
                    properties: vec![BoardProperty {
                        name: "Owner".to_string(),
                        value: "Ada".to_string(),
                    }],
                    checklist: vec![BoardChecklistItem {
                        title: "Review".to_string(),
                        checked: true,
                    }],
                    attachments: vec!["brief.pdf".to_string()],
                }],
            }],
        };

        let value = render_board_json(&board)
            .ok()
            .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok());

        assert_eq!(
            value,
            Some(serde_json::json!({
                "title": "Release plan",
                "view_name": "Current",
                "columns": [{
                    "title": "Doing",
                    "cards": [{
                        "title": "Write release notes",
                        "description": "Summarize changes",
                        "properties": [{"name": "Owner", "value": "Ada"}],
                        "checklist": [{"title": "Review", "checked": true}],
                        "attachments": ["brief.pdf"]
                    }]
                }]
            }))
        );
    }

    #[test]
    fn board_csv_flattens_cards_and_encodes_nested_fields_as_json() {
        let board = BoardDocument {
            title: "Release plan".to_string(),
            view_name: "Current".to_string(),
            columns: vec![BoardColumn {
                title: "Doing".to_string(),
                cards: vec![BoardCard {
                    title: "Write release notes".to_string(),
                    description: "line one\nline two".to_string(),
                    properties: vec![BoardProperty {
                        name: "Owner".to_string(),
                        value: "Ada".to_string(),
                    }],
                    checklist: vec![BoardChecklistItem {
                        title: "Review".to_string(),
                        checked: true,
                    }],
                    attachments: vec!["brief.pdf".to_string()],
                }],
            }],
        };
        let expected = concat!(
            "\"Board\",\"View\",\"Column\",\"Card\",\"Description\",\"Properties (JSON)\",\"Checklist (JSON)\",\"Attachments (JSON)\"\r\n",
            "\"Release plan\",\"Current\",\"Doing\",\"Write release notes\",\"line one\nline two\",\"[{\"\"name\"\":\"\"Owner\"\",\"\"value\"\":\"\"Ada\"\"}]\",\"[{\"\"title\"\":\"\"Review\"\",\"\"checked\"\":true}]\",\"[\"\"brief.pdf\"\"]\"\r\n"
        );

        assert_eq!(render_board_csv(&board).ok().as_deref(), Some(expected));
    }

    #[test]
    fn csv_fields_escape_quotes_and_keep_commas_and_newlines_inside_cells() {
        let mut csv = String::new();
        write_csv_record(&mut csv, &["a,b", "say \"hello\"", "line one\nline two"]);

        assert_eq!(
            csv,
            "\"a,b\",\"say \"\"hello\"\"\",\"line one\nline two\"\r\n"
        );
    }

    #[test]
    fn csv_formula_prefixes_are_forced_to_text_after_leading_whitespace_or_controls() {
        let mut csv = String::new();
        write_csv_record(
            &mut csv,
            &[
                "=1+1",
                "+SUM(A1:A2)",
                "-2+3",
                "@SUM(A1)",
                " \t=2+2",
                "\n@SUM(A1)",
            ],
        );

        assert_eq!(
            csv,
            "\"'=1+1\",\"'+SUM(A1:A2)\",\"'-2+3\",\"'@SUM(A1)\",\"' \t=2+2\",\"'\n@SUM(A1)\"\r\n"
        );
    }

    #[test]
    fn board_csv_keeps_empty_columns_visible() {
        let board = BoardDocument {
            title: "Release plan".to_string(),
            view_name: "Current".to_string(),
            columns: vec![BoardColumn {
                title: "Backlog".to_string(),
                cards: Vec::new(),
            }],
        };

        let csv = match render_board_csv(&board) {
            Ok(csv) => csv,
            Err(error) => panic!("could not render board CSV: {error}"),
        };

        assert!(csv.ends_with(
            "\"Release plan\",\"Current\",\"Backlog\",\"\",\"\",\"[]\",\"[]\",\"[]\"\r\n"
        ));
    }

    #[test]
    fn markdown_bundle_does_not_overwrite_an_existing_attachment_folder() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let attachment_dir = temporary
            .path()
            .join("app-data")
            .join("attachments")
            .join("42");
        fs::create_dir_all(&attachment_dir)?;
        fs::write(attachment_dir.join("image.png"), b"image bytes")?;

        let export_dir = temporary.path().join("export");
        fs::create_dir_all(&export_dir)?;
        let bundle_dir = export_dir.join("Release-plan.attachments");
        fs::create_dir(&bundle_dir)?;
        fs::write(bundle_dir.join("keep.txt"), b"existing file")?;
        let note = NoteDocument {
            title: "Release plan".to_string(),
            body: "![Image](<attachments/42/image.png>)".to_string(),
            format: NoteFormat::Markdown,
        };
        let exported_note = export_dir.join("Release plan.md");

        assert!(write_markdown_bundle(&exported_note, &note, &attachment_dir).is_err());
        assert_eq!(fs::read(bundle_dir.join("keep.txt"))?, b"existing file");
        assert!(!exported_note.exists());
        Ok(())
    }
}
