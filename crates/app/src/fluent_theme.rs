use anyhow::{Context as _, Result, anyhow};
use serde_json::{Value, json};

const WINDOWS_FLUENT_THEME_SET: &str = include_str!("../../../themes/windows_fluent.json");

#[derive(Clone, Copy)]
struct Rgb {
    red: u8,
    green: u8,
    blue: u8,
}

impl Rgb {
    const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }

    #[cfg(target_os = "windows")]
    fn from_windows_color(color: windows::UI::Color) -> Self {
        Self::new(color.R, color.G, color.B)
    }

    fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.red, self.green, self.blue)
    }

    fn hex_with_alpha(self, alpha: u8) -> String {
        format!(
            "#{:02X}{:02X}{:02X}{alpha:02X}",
            self.red, self.green, self.blue
        )
    }

    /// Fluent expresses accent hover and pressed fills as the resting fill at reduced opacity.
    fn over(self, backdrop: Self, opacity: f32) -> Self {
        let channel = |front: u8, back: u8| {
            (f32::from(front) * opacity + f32::from(back) * (1.0 - opacity)).round() as u8
        };
        Self::new(
            channel(self.red, backdrop.red),
            channel(self.green, backdrop.green),
            channel(self.blue, backdrop.blue),
        )
    }

    fn luminance(self) -> f32 {
        0.2126 * linear_channel(self.red)
            + 0.7152 * linear_channel(self.green)
            + 0.0722 * linear_channel(self.blue)
    }
}

#[derive(Clone, Copy)]
struct SystemAccentColors {
    base: Rgb,
    dark_1: Rgb,
    dark_2: Rgb,
    light_1: Rgb,
    light_2: Rgb,
    light_3: Rgb,
}

impl Default for SystemAccentColors {
    fn default() -> Self {
        Self {
            base: Rgb::new(0x00, 0x78, 0xD4),
            dark_1: Rgb::new(0x00, 0x67, 0xC0),
            dark_2: Rgb::new(0x00, 0x5A, 0x9E),
            light_1: Rgb::new(0x42, 0x9C, 0xE3),
            light_2: Rgb::new(0x7E, 0xBB, 0xF0),
            light_3: Rgb::new(0xA9, 0xD5, 0xF5),
        }
    }
}

const LIGHT_BACKGROUND: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);
const DARK_BACKGROUND: Rgb = Rgb::new(0x20, 0x20, 0x20);
const MINIMUM_TEXT_CONTRAST: f32 = 4.5;

/// Accent shades used as text. Each prefers a vivid shade and steps further from the
/// background only when the user's accent would otherwise be unreadable.
#[derive(Clone, Copy)]
struct AccentText {
    title: Rgb,
    token: Rgb,
    link: Rgb,
    link_hover: Rgb,
    link_active: Rgb,
}

impl AccentText {
    fn for_mode(accents: SystemAccentColors, is_dark: bool) -> Self {
        let SystemAccentColors {
            base,
            dark_1,
            dark_2,
            light_1,
            light_2,
            light_3,
        } = accents;
        if is_dark {
            let readable = |shades: &[Rgb]| readable_shade(shades, DARK_BACKGROUND, light_3);
            Self {
                title: readable(&[light_2]),
                token: readable(&[light_1, light_2]),
                link: readable(&[light_2]),
                link_hover: light_3,
                link_active: readable(&[light_1, light_2]),
            }
        } else {
            let readable = |shades: &[Rgb]| readable_shade(shades, LIGHT_BACKGROUND, dark_2);
            Self {
                title: readable(&[base, dark_1]),
                token: readable(&[base, dark_1]),
                link: readable(&[dark_1]),
                link_hover: readable(&[base, dark_1]),
                link_active: dark_2,
            }
        }
    }
}

fn readable_shade(shades: &[Rgb], background: Rgb, fallback: Rgb) -> Rgb {
    shades
        .iter()
        .copied()
        .find(|shade| {
            contrast_ratio(shade.luminance(), background.luminance()) >= MINIMUM_TEXT_CONTRAST
        })
        .unwrap_or(fallback)
}

pub fn theme_set_with_system_accent() -> Result<String> {
    let accents = current_system_accent_colors();
    let mut theme_set: Value = serde_json::from_str(WINDOWS_FLUENT_THEME_SET)
        .context("could not parse the embedded Windows Fluent theme")?;

    let themes = theme_set
        .get_mut("themes")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| anyhow!("the Windows Fluent theme set has no theme list"))?;

    for theme in themes {
        let is_dark = theme.get("mode").and_then(Value::as_str) == Some("dark");
        apply_system_accent(theme, accents, is_dark);
    }

    serde_json::to_string(&theme_set).context("could not serialize the Windows Fluent theme")
}

fn current_system_accent_colors() -> SystemAccentColors {
    #[cfg(target_os = "windows")]
    {
        match windows_system_accent_colors() {
            Ok(colors) => colors,
            Err(error) => {
                eprintln!(
                    "Could not read the Windows accent palette; using the default Windows blue: {error}"
                );
                SystemAccentColors::default()
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        SystemAccentColors::default()
    }
}

#[cfg(target_os = "windows")]
fn windows_system_accent_colors() -> Result<SystemAccentColors> {
    use windows::UI::ViewManagement::{UIColorType, UISettings};

    let settings = UISettings::new().context("could not create Windows UI settings")?;
    Ok(SystemAccentColors {
        base: Rgb::from_windows_color(settings.GetColorValue(UIColorType::Accent)?),
        dark_1: Rgb::from_windows_color(settings.GetColorValue(UIColorType::AccentDark1)?),
        dark_2: Rgb::from_windows_color(settings.GetColorValue(UIColorType::AccentDark2)?),
        light_1: Rgb::from_windows_color(settings.GetColorValue(UIColorType::AccentLight1)?),
        light_2: Rgb::from_windows_color(settings.GetColorValue(UIColorType::AccentLight2)?),
        light_3: Rgb::from_windows_color(settings.GetColorValue(UIColorType::AccentLight3)?),
    })
}

fn apply_system_accent(theme: &mut Value, accents: SystemAccentColors, is_dark: bool) {
    let (primary, hover, active, accent) = if is_dark {
        let fill = accents.light_2;
        (
            fill,
            fill.over(DARK_BACKGROUND, 0.9),
            fill.over(DARK_BACKGROUND, 0.8),
            fill,
        )
    } else {
        (accents.base, accents.dark_1, accents.dark_2, accents.base)
    };
    let text = AccentText::for_mode(accents, is_dark);
    let primary_foreground = contrasting_foreground(&[primary, hover, active]);

    {
        let Some(colors) = theme.get_mut("colors").and_then(Value::as_object_mut) else {
            return;
        };
        for (name, color) in [
            ("accent.foreground", text.link.hex()),
            ("caret", accent.hex()),
            ("link", text.link.hex()),
            ("link.active", text.link_active.hex()),
            ("link.hover", text.link_hover.hex()),
            ("list.active.border", accent.hex()),
            ("primary.background", primary.hex()),
            ("primary.active.background", active.hex()),
            ("primary.foreground", primary_foreground.clone()),
            ("primary.hover.background", hover.hex()),
            ("ring", accent.hex_with_alpha(0x99)),
            ("selection.background", accent.hex_with_alpha(0x55)),
            ("sidebar.accent.foreground", text.link.hex()),
            ("sidebar.primary.background", primary.hex()),
            ("sidebar.primary.foreground", primary_foreground),
            ("slider.background", accent.hex()),
            ("table.active.border", accent.hex_with_alpha(0x66)),
            ("drop_target.background", accent.hex_with_alpha(0x44)),
            ("drag.border", accent.hex()),
            ("chart.2", accent.hex()),
            ("base.blue", accent.hex()),
            ("base.blue.light", text.link_hover.hex()),
        ] {
            colors.insert(name.to_string(), Value::String(color));
        }
    }

    apply_highlight_accent(theme, text);
}

fn apply_highlight_accent(theme: &mut Value, text: AccentText) {
    let Some(highlight) = theme.get_mut("highlight").and_then(Value::as_object_mut) else {
        return;
    };
    highlight.insert(
        "editor.active_line_number".to_string(),
        json!(text.link.hex()),
    );
    let Some(syntax) = highlight.get_mut("syntax").and_then(Value::as_object_mut) else {
        return;
    };

    for (name, color) in [
        ("function", text.token),
        ("keyword", text.link),
        ("link_text", text.link),
        ("link_uri", text.link_hover),
        ("punctuation.list_marker", text.link),
        ("punctuation.special", text.link),
        ("tag", text.token),
        ("title", text.title),
        ("type", text.link_hover),
    ] {
        if let Some(token) = syntax.get_mut(name).and_then(Value::as_object_mut) {
            token.insert("color".to_string(), json!(color.hex()));
        }
    }
}

fn contrasting_foreground(backgrounds: &[Rgb]) -> String {
    let dark_luminance = Rgb::new(0x1A, 0x1A, 0x1A).luminance();
    let minimum_contrast = |foreground_luminance: f32| {
        backgrounds
            .iter()
            .map(|background| contrast_ratio(background.luminance(), foreground_luminance))
            .fold(f32::INFINITY, f32::min)
    };
    if minimum_contrast(1.0) >= minimum_contrast(dark_luminance) {
        "#FFFFFF".to_string()
    } else {
        "#1A1A1A".to_string()
    }
}

fn contrast_ratio(first_luminance: f32, second_luminance: f32) -> f32 {
    let (lighter, darker) = if first_luminance >= second_luminance {
        (first_luminance, second_luminance)
    } else {
        (second_luminance, first_luminance)
    };
    (lighter + 0.05) / (darker + 0.05)
}

fn linear_channel(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORANGE: SystemAccentColors = SystemAccentColors {
        base: Rgb::new(0xBA, 0x58, 0x25),
        dark_1: Rgb::new(0x9E, 0x45, 0x1D),
        dark_2: Rgb::new(0x7B, 0x2C, 0x13),
        light_1: Rgb::new(0xD5, 0x6A, 0x2A),
        light_2: Rgb::new(0xE2, 0xA8, 0x70),
        light_3: Rgb::new(0xF3, 0xC9, 0x90),
    };

    fn themed(accents: SystemAccentColors, is_dark: bool) -> Value {
        let mut set: Value =
            serde_json::from_str(WINDOWS_FLUENT_THEME_SET).expect("embedded theme should parse");
        let mut theme = set["themes"][usize::from(is_dark)].take();
        apply_system_accent(&mut theme, accents, is_dark);
        theme
    }

    fn opaque(value: &Value) -> Rgb {
        let hex = value.as_str().expect("color string");
        assert_eq!(hex.len(), 7, "{hex} should be opaque");
        let channel = |start| u8::from_str_radix(&hex[start..start + 2], 16).expect("hex channel");
        Rgb::new(channel(1), channel(3), channel(5))
    }

    #[test]
    fn headings_use_a_vivid_accent_shade() {
        let light = themed(ORANGE, false);
        let dark = themed(ORANGE, true);
        assert_eq!(
            light["highlight"]["syntax"]["title"]["color"],
            ORANGE.base.hex()
        );
        assert_eq!(
            dark["highlight"]["syntax"]["title"]["color"],
            ORANGE.light_2.hex()
        );
    }

    #[test]
    fn unreadable_accents_fall_back_to_a_stronger_shade() {
        let yellow = SystemAccentColors {
            base: Rgb::new(0xFF, 0xB9, 0x00),
            dark_1: Rgb::new(0xD3, 0x8A, 0x00),
            dark_2: Rgb::new(0x8A, 0x55, 0x00),
            ..ORANGE
        };
        assert_eq!(
            themed(yellow, false)["highlight"]["syntax"]["title"]["color"],
            yellow.dark_2.hex()
        );
    }

    #[test]
    fn filled_controls_and_status_text_are_readable() {
        for accents in [SystemAccentColors::default(), ORANGE] {
            for is_dark in [false, true] {
                let theme = themed(accents, is_dark);
                let colors = &theme["colors"];
                for name in ["primary", "danger", "success", "warning", "info"] {
                    let fill = opaque(&colors[format!("{name}.background")]);
                    let label = opaque(&colors[format!("{name}.foreground")]);
                    let page = opaque(&colors["background"]);
                    for (kind, other) in [("label", label), ("page", page)] {
                        let ratio = contrast_ratio(fill.luminance(), other.luminance());
                        assert!(
                            ratio >= MINIMUM_TEXT_CONTRAST,
                            "{name} against {kind} (dark: {is_dark}) is {ratio:.2}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn selection_fills_stay_neutral() {
        for is_dark in [false, true] {
            let theme = themed(ORANGE, is_dark);
            let neutral = if is_dark { "#FFFFFF" } else { "#000000" };
            for name in [
                "accent.background",
                "input.border",
                "list.active.background",
                "sidebar.accent.background",
            ] {
                let color = theme["colors"][name].as_str().expect("color string");
                assert!(
                    color.starts_with(neutral) && color.len() == 9,
                    "{name}: {color}"
                );
            }
        }
    }
}
