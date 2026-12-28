pub use mermaid_renderer::{Diagram, MermaidTheme, PreparedMermaidRenderer, is_supported_diagram};

/// Mermaid's theme puts dark labels on these strong colors, and draws the hollow arrows of
/// class diagrams with rules that only browsers understand.
const PRINT_STYLE: &str = "<style>\
    text.journey-section, text.task, .branchLabel text,\
    .taskText.doneText0, .taskText.doneText1, .taskText.doneText2, .taskText.doneText3,\
    .taskText.critText0, .taskText.critText1, .taskText.critText2, .taskText.critText3,\
    .taskText.doneCritText0, .taskText.doneCritText1, .taskText.doneCritText2,\
    .taskText.doneCritText3 { fill: #ffffff !important; }\
    .marker.extension, .marker.aggregation { fill: #ffffff !important; stroke: #667085 !important; }\
    </style>";

/// Draws diagrams for white paper, whichever theme the app uses.
pub struct PrintDiagrams(PreparedMermaidRenderer);

impl PrintDiagrams {
    pub fn svg(&self, source: &str) -> anyhow::Result<String> {
        let mut svg = self.0.render_to_svg(source)?;
        if let Some(end) = svg.rfind("</svg>") {
            svg.insert_str(end, PRINT_STYLE);
        }
        Ok(svg)
    }
}

impl Default for PrintDiagrams {
    fn default() -> Self {
        Self(print_theme().prepare())
    }
}

fn print_theme() -> MermaidTheme {
    let colors = |values: [&str; 5]| values.map(String::from).to_vec();
    MermaidTheme {
        font_family: "IBM Plex Sans, Segoe UI, sans-serif".into(),
        background: "#ffffff".into(),
        surface: "#eef3fd".into(),
        surface_alt: "#f6f7f9".into(),
        foreground: "#1b1f27".into(),
        muted_foreground: "#667085".into(),
        border: "#c5ccd8".into(),
        primary: "#2f5fd0".into(),
        warning: "#a86400".into(),
        danger: "#c2362e".into(),
        success: "#1a7f4b".into(),
        chart_palette: colors(["#2f5fd0", "#7a4fd0", "#0e7c86", "#a86400", "#1a7f4b"]),
        accent_surfaces: colors(["#e9effb", "#f1ecfb", "#e6f3f4", "#f8f0e4", "#e8f4ed"]),
    }
}

#[cfg(test)]
mod tests {
    use super::PrintDiagrams;

    #[test]
    fn printed_diagrams_keep_labels_readable_on_strong_colors() -> anyhow::Result<()> {
        let svg = PrintDiagrams::default().svg("journey\n section Work\n  Write: 5: Me")?;
        assert!(svg.contains("class=\"journey-section section-type-0\""));
        let style = svg.rfind("text.journey-section").zip(svg.rfind("</svg>"));
        assert!(style.is_some_and(|(style, end)| style < end));
        Ok(())
    }
}
