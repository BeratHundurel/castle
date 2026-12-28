use super::*;
use crate::pdf::layout_probe::{PageProbe, probe};

const TASKS: &str =
    "- [x] shipped\n- [ ] pending\n  - [x] nested\n- plain\n\n1. first\n2. second\n";

fn note(body: &str) -> ExportDocument {
    ExportDocument::Note(NoteDocument {
        title: "Plan".to_string(),
        body: body.to_string(),
        format: NoteFormat::Markdown,
    })
}

fn card(title: &str) -> BoardCard {
    BoardCard {
        title: title.to_string(),
        description: String::new(),
        properties: Vec::new(),
        checklist: Vec::new(),
        attachments: Vec::new(),
    }
}

/// Finds images in a directory, draws every diagram as one rectangle, labels references,
/// and shows sixty cards for the board named Sprint.
struct TestSource<'a>(&'a Path);

impl ExportSource for TestSource<'_> {
    fn image_path(&self, source: &str) -> Option<PathBuf> {
        Some(self.0.join(source))
    }

    fn diagram_svg(&self, source: &str) -> Option<String> {
        source.starts_with("flowchart").then(|| {
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"200\"><rect width=\"400\" height=\"200\" fill=\"#2f5fd0\"/></svg>".to_string()
        })
    }

    fn reference_label(&self, reference: &str) -> Option<String> {
        Some(reference.rsplit([':', '|']).next()?.to_uppercase())
    }

    fn embedded_board(&self, reference: &str) -> Option<EmbeddedBoard> {
        (reference == "board:Sprint").then(|| EmbeddedBoard {
            title: "Sprint · All cards".to_string(),
            lists: vec![
                EmbeddedList {
                    title: "Doing".to_string(),
                    cards: (0..60)
                        .map(|index| EmbeddedCard {
                            title: format!("task{index}. <now>"),
                            details: vec!["Due Jan 5, 2027".to_string(), "Design".to_string()],
                        })
                        .collect(),
                },
                EmbeddedList {
                    title: "Parked".to_string(),
                    cards: Vec::new(),
                },
            ],
            omitted_cards: 2,
        })
    }
}

fn load(document: &ExportDocument) -> ExportResources {
    ExportResources::load(document, &TestSource(Path::new("")))
}

fn board(columns: Vec<(&str, Vec<BoardCard>)>) -> ExportDocument {
    ExportDocument::Board(BoardDocument {
        title: "Release".to_string(),
        view_name: "Sprint".to_string(),
        columns: columns
            .into_iter()
            .map(|(title, cards)| BoardColumn {
                title: title.to_string(),
                cards,
            })
            .collect(),
    })
}

fn pages(document: &ExportDocument) -> Result<Vec<PageProbe>> {
    probe(document, &ExportResources::default())
}

fn assert_inside_pages(pages: &[PageProbe]) {
    for (index, page) in pages.iter().enumerate() {
        for text in &page.texts {
            assert!(
                text.x >= 0.0 && text.right <= page.width && text.baseline <= page.height,
                "page {index}: {:?} leaves the page",
                text.text
            );
        }
    }
}

fn count(pages: &[PageProbe], needle: &str) -> usize {
    pages
        .iter()
        .flat_map(|page| &page.texts)
        .filter(|text| text.text.contains(needle))
        .count()
}

#[test]
fn pdf_lists_draw_each_item_once_with_its_checkbox() -> Result<()> {
    let pages = pages(&note(TASKS))?;

    for item in ["shipped", "pending", "nested", "plain", "first", "second"] {
        assert_eq!(count(&pages, item), 1, "{item}");
    }
    // Only checked boxes carry a tick.
    assert_eq!(pages[0].strokes, 2);
    Ok(())
}

#[test]
fn pdf_uses_distinct_fonts_for_emphasis_and_code() -> Result<()> {
    let pages = pages(&note("plain **bold** *slanted* `code`"))?;
    let font = |needle: &str| {
        pages[0]
            .texts
            .iter()
            .find(|text| text.text.contains(needle))
            .map(|text| text.font)
    };
    let fonts = ["plain", "bold", "slanted", "code"].map(font);

    assert!(fonts.iter().all(Option::is_some));
    for (index, font) in fonts.iter().enumerate() {
        assert!(!fonts[..index].contains(font));
    }
    Ok(())
}

#[test]
fn pdf_wraps_wide_tables_inside_the_page() -> Result<()> {
    let long = "a sentence that is much too long to fit on a single line ".repeat(6);
    let word = "unbreakable".repeat(20);
    let columns = (0..14).map(|index| format!("column{index}"));
    let wide = format!(
        "|{}|\n|{}|\n",
        columns.collect::<Vec<_>>().join("|"),
        ["-"; 14].join("|")
    );
    let body = format!("| Name | Notes |\n|---|---|\n| short | {long} |\n| {word} | x |\n\n{wide}");

    let pages = pages(&note(&body))?;

    assert_inside_pages(&pages);
    let text = pages[0].joined();
    assert_eq!(text.matches("much too long").count(), 6);
    Ok(())
}

#[test]
fn pdf_tables_wrap_long_columns_before_short_ones() -> Result<()> {
    let long = "words that need several lines ".repeat(20);
    let body = format!("| State | Notes |\n|---|---|\n| In progress | {long} |\n");

    assert_eq!(count(&pages(&note(&body))?, "In progress"), 1);
    Ok(())
}

#[test]
fn pdf_tables_repeat_their_header_on_every_page() -> Result<()> {
    let rows = (0..120).map(|row| format!("| row{row}. | value |\n"));
    let body = format!(
        "| Heading | Value |\n|---|---|\n{}",
        rows.collect::<String>()
    );

    let pages = pages(&note(&body))?;

    assert!(pages.len() > 2);
    for page in &pages {
        let heading = page.texts.iter().position(|text| text.text == "Heading");
        let row = page
            .texts
            .iter()
            .position(|text| text.text.starts_with("row"));
        assert!(heading.is_some() && heading < row);
    }
    for row in 0..120 {
        assert_eq!(count(&pages, &format!("row{row}.")), 1);
    }
    assert_inside_pages(&pages);
    Ok(())
}

#[test]
fn pdf_keeps_headings_with_the_text_they_introduce() -> Result<()> {
    for filler in 20..50 {
        let body = format!("{}## Heading\n\nintroduced\n", "filler\n\n".repeat(filler));
        let pages = pages(&note(&body))?;
        let page_of = |needle: &str| {
            pages
                .iter()
                .position(|page| page.texts.iter().any(|text| text.text == needle))
        };
        assert_eq!(page_of("Heading"), page_of("introduced"), "{filler}");
    }
    Ok(())
}

#[test]
fn pdf_continues_blocks_taller_than_a_page() -> Result<()> {
    let code = (0..200).map(|line| format!("line{line}.\n"));
    let pages = pages(&note(&format!("```\n{}```\n", code.collect::<String>())))?;

    assert!(pages.len() > 2);
    for line in 0..200 {
        assert_eq!(count(&pages, &format!("line{line}.")), 1);
    }
    assert_inside_pages(&pages);
    Ok(())
}

#[test]
fn pdf_boards_place_columns_side_by_side_and_label_continuations() -> Result<()> {
    let many = (0..30).map(|index| card(&format!("card{index}.")));
    let document = board(vec![
        ("Backlog", many.collect()),
        ("Doing", vec![card("active")]),
        ("Done", Vec::new()),
    ]);

    let pages = pages(&document)?;

    let find = |needle: &str| {
        pages[0]
            .texts
            .iter()
            .find(|text| text.text == needle)
            .map(|text| (text.x, text.baseline))
    };
    let (Some(backlog), Some(doing), Some(done)) = (find("Backlog"), find("Doing"), find("Done"))
    else {
        panic!("every column should start on the first page");
    };
    assert!(backlog.0 < doing.0 && doing.0 < done.0);
    assert_eq!(backlog.1, doing.1);
    assert_eq!(count(&pages, "No cards"), 1);
    assert_eq!(count(&pages, "Backlog (continued)"), pages.len() - 1);
    for index in 0..30 {
        assert_eq!(count(&pages, &format!("card{index}.")), 1);
    }
    assert_inside_pages(&pages);
    Ok(())
}

#[test]
fn pdf_renders_empty_documents_and_missing_images() -> Result<()> {
    assert_eq!(pages(&note(""))?.len(), 1);
    assert_eq!(pages(&board(Vec::new()))?.len(), 1);

    let missing = pages(&note("before ![Chart](gone.png) after"))?;
    assert_eq!(count(&missing, "Image unavailable: Chart"), 1);
    assert_eq!(count(&missing, "after"), 1);
    Ok(())
}

#[test]
fn html_task_items_replace_the_bullet_with_a_checkbox() {
    let html = render_html(
        &note("- [x] tight\n- plain\n\nbreak\n\n- [ ] loose\n\n- [x] items\n"),
        &ExportResources::default(),
    );

    assert_eq!(html.matches("<li class=\"task-item\">").count(), 3);
    assert_eq!(html.matches("aria-label=\"Done\"").count(), 2);
    assert_eq!(html.matches("aria-label=\"Not done\"").count(), 1);
    assert!(!html.contains("<input"));
    assert!(html.contains("<li>plain"));
}

#[test]
fn html_escapes_raw_markup_but_honors_line_breaks_in_cells() {
    let html = render_html(
        &note("| A |\n|---|\n| one<br>two |\n\n<script>alert(1)</script>\n"),
        &ExportResources::default(),
    );

    assert!(html.contains("one<br />"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(!html.contains("<script>"));
}

#[test]
fn html_tables_break_only_the_words_that_cannot_fit() {
    let images = ExportResources::default();
    let identifier = "averyveryverylongunbreakableidentifier";
    let fitting = render_html(
        &note(&format!(
            "|Feature|Status|Link|\n|-|-|-|\n|Tables|In progress|see {identifier}|\n"
        )),
        &images,
    );
    assert!(fitting.contains("<div class=\"table-scroll\">"));
    assert!(fitting.contains("<span class=\"short-cell\">In progress</span>"));
    assert!(fitting.contains(&format!(
        "see <span class=\"long-word\">{identifier}</span>"
    )));

    for (columns, class) in [
        (7, "table-scroll compact"),
        (12, "table-scroll compact crowded"),
    ] {
        let row = "|considerable".repeat(columns);
        let rule = "|-".repeat(columns);
        let wide = render_html(&note(&format!("{row}|\n{rule}|\n{row}|\n")), &images);
        assert!(wide.contains(&format!("<div class=\"{class}\">")));
    }
}

#[test]
fn title_is_not_repeated_when_the_note_opens_with_it() -> Result<()> {
    let repeated = note("# Plan\n\nbody");
    let different = note("# Overview\n\nbody");
    let images = ExportResources::default();

    assert!(!render_html(&repeated, &images).contains("<header"));
    assert!(render_html(&different, &images).contains("<header"));
    assert_eq!(count(&pages(&repeated)?, "Plan"), 1);
    assert_eq!(count(&pages(&different)?, "Plan"), 1);
    Ok(())
}

#[test]
fn local_images_are_embedded_and_other_files_are_not() -> Result<()> {
    let directory = tempfile::tempdir()?;
    image::RgbImage::from_pixel(40, 20, image::Rgb([200, 30, 30]))
        .save(directory.path().join("dot.png"))?;
    fs::write(directory.path().join("secret.png"), "token")?;
    let document = note("![Dot](dot.png)\n\n![Secret](secret.png)\n");

    let images = ExportResources::load(&document, &TestSource(directory.path()));
    let html = render_html(&document, &images);
    let pages = probe(&document, &images)?;

    assert_eq!(html.matches("data:image/png;base64,").count(), 1);
    assert!(html.contains("Image unavailable: Secret"));
    assert!(!html.contains("dG9rZW4"));
    assert_eq!(pages[0].images, 1);
    assert_eq!(count(&pages, "Image unavailable: Secret"), 1);
    Ok(())
}

#[test]
fn board_exports_list_checklists_and_attachments() -> Result<()> {
    let document = board(vec![(
        "Doing",
        vec![BoardCard {
            checklist: vec![
                BoardChecklistItem {
                    title: "reviewed".to_string(),
                    checked: true,
                },
                BoardChecklistItem {
                    title: "published".to_string(),
                    checked: false,
                },
            ],
            attachments: vec!["brief.pdf".to_string()],
            ..card("Notes")
        }],
    )]);

    let html = render_html(&document, &ExportResources::default());
    let pages = pages(&document)?;

    assert_eq!(html.matches("class=\"check\"").count(), 2);
    assert!(html.contains("brief.pdf"));
    assert_eq!(count(&pages, "brief.pdf"), 1);
    assert_eq!(pages[0].strokes, 1);
    Ok(())
}

#[test]
fn written_pdf_embeds_only_the_fonts_it_uses() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("note.pdf");

    write_pdf(&path, &note("plain ğüşıöç"), &ExportResources::default())?;

    let bytes = fs::read(&path)?;
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.len() < 60_000, "{} bytes", bytes.len());
    Ok(())
}

#[test]
fn references_are_exported_as_labels() -> Result<()> {
    let document = note(concat!(
        "# [[note:Plan's *draft*]]\n\nSee [[board:Roadmap|the plan]], **[[note:my_note]]**.\n\n",
        "![[board:Backlog]]\n\nNow![[note:Go]]\n\n",
        "|Link|\n|-|\n|[[note:Cell\\|alias]]|\n\n",
        "`[[inline]]` \\[[escaped]]\n\n    [[indented]]\n\n```\n[[fenced]]\n```\n",
    ));
    let resources = load(&document);
    let html = render_html(&document, &resources);

    for label in [
        "PLAN'S *DRAFT*",
        "THE PLAN",
        "MY_NOTE",
        "BACKLOG",
        "GO",
        "ALIAS",
    ] {
        let label = format!("<span class=\"reference\">{label}</span>");
        assert_eq!(html.matches(&label).count(), 1, "{label} in {html}");
    }
    assert!(html.contains("<p><span class=\"reference\">BACKLOG"));
    assert!(html.contains("Now!<span"));
    for literal in ["[[inline]]", "[[escaped]]", "[[indented]]", "[[fenced]]"] {
        assert!(html.contains(literal), "{literal} in {html}");
    }

    let pages = probe(&document, &resources)?;
    assert_eq!(count(&pages, "PLAN"), 2);
    assert_eq!(count(&pages, "BACKLOG"), 1);
    assert_eq!(count(&pages, "[[fenced]]"), 1);
    Ok(())
}

#[test]
fn embedded_boards_show_their_cards() -> Result<()> {
    let document = note("before\n\n![[board:Sprint]]\n\nafter\n");
    let resources = load(&document);
    let html = render_html(&document, &resources);
    let pages = probe(&document, &resources)?;

    assert!(!html.contains("SPRINT") && !html.contains("Parked"));
    assert!(html.contains("<p>before</p>\n<section class=\"board-view\">"));
    assert!(html.contains("</section>\n<p>after</p>"));
    assert!(html.contains("task0. &lt;now&gt;"));
    assert_eq!(html.matches("Due Jan 5, 2027 · Design").count(), 60);
    assert!(html.contains("2 more cards on the board."));

    assert!(pages.len() > 1);
    assert_eq!(count(&pages, "Sprint · All cards"), 1);
    assert_eq!(count(&pages, "Doing (continued)"), pages.len() - 1);
    for index in 0..60 {
        assert_eq!(count(&pages, &format!("task{index}.")), 1);
    }
    assert_eq!(count(&pages, "Parked"), 0);
    assert_eq!(count(&pages, "2 more cards on the board."), 1);
    assert_eq!(count(&pages, "after"), 1);
    assert_inside_pages(&pages);
    Ok(())
}

#[test]
fn pdf_pages_never_continue_a_list_without_naming_it() -> Result<()> {
    for size in 1..24 {
        let filler = format!("```\n{}```\n\n", "filler\n".repeat(size));
        let document = note(&format!("{filler}![[board:Sprint]]\n"));
        let cards = (0..60).map(|index| card(&format!("card{index}\n{}", "line\n".repeat(size))));
        let board = board(vec![("Backlog", cards.collect())]);
        for (document, heading) in [
            (&document, "Doing (continued)"),
            (&board, "Backlog (continued)"),
        ] {
            let pages = probe(document, &load(document))?;
            assert!(pages.len() > 2);
            for page in &pages[1..] {
                assert_eq!(page.texts[0].text, heading, "{size}");
            }
        }
    }
    Ok(())
}

#[test]
fn boards_embedded_inside_a_sentence_or_code_stay_inline() {
    let document = note("See ![[board:Sprint]] now\n\n```\n![[board:Sprint]]\n```\n");
    let html = render_html(&document, &load(&document));

    assert!(!html.contains("<section class=\"board-view\">"));
    assert!(html.contains("See !<span class=\"reference\">SPRINT</span> now"));
    assert!(html.contains("![[board:Sprint]]"));
}

#[test]
fn diagrams_are_drawn_and_unsupported_ones_keep_their_source() -> Result<()> {
    let document = note(
        "```mermaid 50\nflowchart LR\nA-->B\n```\n\n```mermaid\nunknown\n```\n\n```rust\nflowchart\n```\n",
    );
    let resources = load(&document);
    let html = render_html(&document, &resources);
    let pages = probe(&document, &resources)?;

    assert_eq!(html.matches("data:image/svg+xml;base64,").count(), 1);
    assert!(html.contains("width=\"200\""));
    assert!(!html.contains("flowchart LR"));
    assert!(html.contains("unknown"));
    assert!(html.contains("<code class=\"language-rust\">flowchart"));
    assert_eq!(pages[0].images, 1);
    assert_eq!(count(&pages, "LR"), 0);
    assert_eq!(count(&pages, "unknown"), 1);
    Ok(())
}

#[test]
fn drawings_do_not_read_other_local_files() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let secret = directory.path().join("secret.png");
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 0, 0])).save(&secret)?;
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"><image href=\"{}\" width=\"8\" height=\"8\"/></svg>",
        secret.display()
    );

    let pixels = crate::svg::rasterize(svg.as_bytes(), Default::default());

    let printpdf::RawImageData::U8(data) = pixels.context("the drawing is valid")?.pixels else {
        anyhow::bail!("expected eight-bit pixels");
    };
    assert!(data.iter().all(|channel| *channel == 255));
    Ok(())
}

#[test]
fn pdf_reads_right_to_left_text_from_the_right() -> Result<()> {
    let pages = pages(&note("\u{5d0}\u{5d1}\u{5d2} 123 abc\n\nplain\n"))?;
    let line = pages[0]
        .texts
        .iter()
        .filter(|text| text.text.contains(['\u{5d0}', '1', 'a']) && text.text != "plain")
        .filter(|text| text.text != "Plan")
        .collect::<Vec<_>>();

    let drawn = line.iter().map(|text| text.text.as_str());
    let drawn = drawn.collect::<Vec<_>>().join("");
    let drawn = drawn.split_whitespace().collect::<Vec<_>>();
    assert_eq!(drawn, ["abc", "123", "\u{5d2}\u{5d1}\u{5d0}"]);
    let right = line.iter().map(|text| text.right).fold(0.0, f32::max);
    assert!((pages[0].width - right).abs() < 1.0);
    Ok(())
}

#[test]
fn pdf_joins_letters_without_losing_the_text_they_stand_for() -> Result<()> {
    let words = [
        "\u{645}\u{631}\u{62d}\u{628}\u{627}",
        "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
    ];
    for word in words {
        let pages = pages(&note(word))?;
        let mut drawn = pages[0]
            .texts
            .iter()
            .filter(|text| text.text != "Plan")
            .flat_map(|text| text.text.chars())
            .collect::<Vec<_>>();
        let mut expected = word.chars().collect::<Vec<_>>();
        drawn.sort_unstable();
        expected.sort_unstable();
        assert_eq!(drawn, expected);
    }
    Ok(())
}

#[test]
fn pdf_lines_after_a_break_start_without_a_space() -> Result<()> {
    let pages = pages(&note("| A |\n|---|\n| one<br> two |\n"))?;
    let cell = |needle: &str| {
        let mut texts = pages[0].texts.iter();
        texts.find(|text| text.text == needle).map(|text| text.x)
    };
    assert!(cell("one").is_some());
    assert_eq!(cell("one"), cell("two"));
    Ok(())
}

#[test]
fn pdf_boxes_keep_their_padding_at_page_breaks() -> Result<()> {
    let lines = (0..200).map(|line| format!("line{line}\n"));
    let code = format!("```\n{}```\n", lines.collect::<String>());
    let quoted = (0..200).map(|line| format!(">\n> line{line}\n"));
    let alert = format!("> [!TIP]\n{}", quoted.collect::<String>());

    for body in [code, alert] {
        let pages = pages(&note(&body))?;
        assert!(pages.len() > 2);
        for page in &pages {
            let baselines = page
                .texts
                .iter()
                .filter(|text| text.text.starts_with("line"))
                .map(|text| text.baseline);
            let (first, last) = baselines.fold((f32::MAX, 0.0_f32), |(first, last), baseline| {
                (first.min(baseline), last.max(baseline))
            });
            let framed = page
                .fills
                .iter()
                .any(|(top, bottom)| *top < first - 13.0 && *bottom > last + 6.0);
            assert!(framed, "{first} to {last} in {:?}", page.fills);
            assert!(
                page.fills
                    .iter()
                    .all(|(_, bottom)| *bottom <= page.height + 12.0)
            );
        }
    }
    Ok(())
}

#[test]
fn pdf_tables_show_images_and_give_long_text_the_most_room() -> Result<()> {
    let directory = tempfile::tempdir()?;
    image::RgbImage::from_pixel(40, 20, image::Rgb([200, 30, 30]))
        .save(directory.path().join("dot.png"))?;
    let long = "words that need several lines ".repeat(10);
    let document = note(&format!(
        "| Name | Picture | Notes |\n|---|---|---|\n| a name of some length here | ![Dot](dot.png) | {long} |\n"
    ));

    let resources = ExportResources::load(&document, &TestSource(directory.path()));
    let pages = probe(&document, &resources)?;

    assert_eq!(pages[0].images, 1);
    let start = |needle: &str| {
        let mut texts = pages[0].texts.iter();
        texts.find(|text| text.text == needle).map(|text| text.x)
    };
    let (Some(name), Some(notes)) = (start("Name"), start("Notes")) else {
        anyhow::bail!("the table has no header");
    };
    assert!(pages[0].width - notes > notes - name);
    assert_inside_pages(&pages);
    Ok(())
}

#[test]
fn html_makes_room_for_long_list_numbers_and_keeps_dates_whole() {
    let resources = ExportResources::default();
    let html = render_html(
        &note("99. a\n100. b\n     1. c\n\ntext\n\n|Due|\n|-|\n|2027-01-05|\n"),
        &resources,
    );

    assert!(html.contains("<ol start=\"99\" style=\"padding-left:2.85em\">"));
    assert!(html.contains("<ol>"));
    assert!(html.contains("<span class=\"short-cell\">2027-01-05</span>"));
}

#[test]
fn html_boards_print_in_rows_and_split_only_tall_cards() {
    let tall = BoardCard {
        description: "paragraph\n\n".repeat(40),
        ..card("Tall")
    };
    let columns = (0..5).map(|_| ("List", vec![card("Short")]));
    let columns = columns.chain([("Last", vec![tall])]).collect();
    let html = render_html(&board(columns), &ExportResources::default());

    assert_eq!(
        html.matches("<div class=\"board-row\" style=\"--columns:3\">")
            .count(),
        2
    );
    assert_eq!(html.matches("<article class=\"board-card\">").count(), 5);
    assert_eq!(
        html.matches("<article class=\"board-card tall-card\">")
            .count(),
        1
    );
    assert_eq!(html.matches("<div").count(), html.matches("</div>").count());
}
