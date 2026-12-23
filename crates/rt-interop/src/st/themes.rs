// SPDX-License-Identifier: AGPL-3.0-or-later

//! SillyTavern UI themes (UI-04). A theme file is one flat JSON object of
//! colors and layout switches. The colors that mean the same thing here
//! become theme colors; everything else is listed as ignored and kept in
//! the stored theme as it was written.
//!
//! SillyTavern colors are often see-through, over a wallpaper. Here they
//! are laid over the closest built-in theme, so each stored color is solid.

use serde_json::Value;
use std::collections::BTreeMap;

type Rgb = [u8; 3];

/// The built-in values an import starts from. A test compares them with
/// `web/src/app.css`, where they are defined.
struct Base {
    name: &'static str,
    bg: Rgb,
    /// Colors SillyTavern has no field for, moved toward the text color
    /// when the imported background would make them hard to read.
    text_like: [(&'static str, Rgb); 4],
    text: Rgb,
}

const DARK: Base = Base {
    name: "dark",
    bg: [0x15, 0x17, 0x1d],
    text_like: [
        ("muted", [0x8a, 0x8f, 0x9c]),
        ("accent", [0x7a, 0xa2, 0xf7]),
        ("danger", [0xf7, 0x76, 0x8e]),
        ("ok", [0x9e, 0xce, 0x6a]),
    ],
    text: [0xd8, 0xda, 0xe0],
};

const LIGHT: Base = Base {
    name: "light",
    bg: [0xf7, 0xf8, 0xfa],
    text_like: [
        ("muted", [0x56, 0x5c, 0x6b]),
        ("accent", [0x28, 0x57, 0xb8]),
        ("danger", [0xb0, 0x21, 0x3c]),
        ("ok", [0x2b, 0x65, 0x1a]),
    ],
    text: [0x1f, 0x24, 0x30],
};

/// SillyTavern field to theme color. Surfaces come first in stacking
/// order: the chat is the page, blur tint is the panels on top of it.
const CHAT: &str = "chat_tint_color";
const PANEL: &str = "blur_tint_color";
const USER: &str = "user_mes_blur_tint_color";
const BORDER: &str = "border_color";
const TEXT: &str = "main_text_color";
const ITALICS: &str = "italics_text_color";
const QUOTE: &str = "quote_text_color";
const MAPPED: [&str; 7] = [CHAT, PANEL, USER, BORDER, TEXT, ITALICS, QUOTE];

/// WCAG AA for body text.
const READABLE: f64 = 4.5;

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedTheme {
    pub name: Option<String>,
    /// The built-in theme that fills in what the file does not set.
    pub base: &'static str,
    /// Theme color name to `#rrggbb`.
    pub colors: BTreeMap<String, String>,
    /// Fields whose color was used, as the file names them.
    pub used: Vec<String>,
    /// Fields that were not used, as the file names them.
    pub ignored: Vec<String>,
}

/// `rgb()`, `rgba()`, `#rgb`, `#rrggbb` or `#rrggbbaa`, with its opacity.
fn color(s: &str) -> Option<(Rgb, f64)> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let wide: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.to_string(),
            _ => return None,
        };
        let at = |i: usize| u8::from_str_radix(wide.get(i..i + 2)?, 16).ok();
        let alpha = if wide.len() == 8 { at(6)? } else { 255 };
        return Some(([at(0)?, at(2)?, at(4)?], f64::from(alpha) / 255.0));
    }
    let lower = s.to_ascii_lowercase();
    let inner = lower
        .strip_prefix("rgba(")
        .or_else(|| lower.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts = inner
        .split([',', '/', ' '])
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let channel = |p: &str| {
        let v = p.parse::<f64>().ok().filter(|v| v.is_finite())?;
        Some(v.clamp(0.0, 255.0).round() as u8)
    };
    let alpha = match parts.get(3) {
        None => 1.0,
        Some(p) => match p.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok()? / 100.0,
            None => p.parse::<f64>().ok()?,
        },
    };
    if !alpha.is_finite() {
        return None;
    }
    Some((
        [channel(parts[0])?, channel(parts[1])?, channel(parts[2])?],
        alpha.clamp(0.0, 1.0),
    ))
}

/// `top` at `alpha` over `under`.
fn over(top: Rgb, alpha: f64, under: Rgb) -> Rgb {
    std::array::from_fn(|i| {
        (f64::from(top[i]) * alpha + f64::from(under[i]) * (1.0 - alpha)).round() as u8
    })
}

/// WCAG relative luminance.
fn luminance(c: Rgb) -> f64 {
    let [r, g, b] = c.map(|v| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c`, moved toward the text color until it can be read on every surface.
fn readable(c: Rgb, text: Rgb, surfaces: &[Rgb]) -> Rgb {
    (0..=10)
        .map(|n| over(text, f64::from(n) / 10.0, c))
        .find(|c| surfaces.iter().all(|s| contrast(*c, *s) >= READABLE))
        .unwrap_or(text)
}

/// Reads a theme file. Errors are the end of a sentence for the user.
pub fn parse(v: &Value) -> Result<ParsedTheme, String> {
    let Some(fields) = v.as_object() else {
        return Err("it is not a theme object".into());
    };
    let mut found: BTreeMap<&str, (Rgb, f64)> = BTreeMap::new();
    let mut used = Vec::new();
    let mut ignored = Vec::new();
    for (key, value) in fields {
        if key == "name" {
            continue;
        }
        let known = MAPPED.iter().find(|m| *m == key);
        match known.zip(value.as_str().and_then(color)) {
            Some((k, c)) => {
                found.insert(k, c);
                used.push(key.clone());
            }
            None => ignored.push(key.clone()),
        }
    }
    used.sort();
    ignored.sort();
    if found.is_empty() {
        return Err("it has none of the colors a SillyTavern theme sets".into());
    }

    // Light text means a dark theme. Without a text color, the page decides.
    let dark = match (found.get(TEXT), found.get(CHAT).or(found.get(PANEL))) {
        (Some((c, _)), _) => luminance(*c) > 0.18,
        (None, Some((c, a))) => luminance(over(*c, *a, DARK.bg)) <= 0.18,
        (None, None) => true,
    };
    let base = if dark { &DARK } else { &LIGHT };
    let on = |key: &str, under: Rgb| found.get(key).map(|(c, a)| over(*c, *a, under));

    let mut colors: BTreeMap<&str, Rgb> = BTreeMap::new();
    let bg = on(CHAT, base.bg).or(on(PANEL, base.bg));
    let text = on(TEXT, bg.unwrap_or(base.bg));
    let ink = text.unwrap_or(base.text);
    if let Some(bg) = bg {
        let panel = on(PANEL, bg).unwrap_or_else(|| over(ink, 0.05, bg));
        let bg_2 = over([0; 3], if dark { 0.2 } else { 0.05 }, bg);
        let panel_2 = over(ink, 0.06, panel);
        colors.insert("bg", bg);
        colors.insert("panel", panel);
        colors.insert("bg-2", bg_2);
        colors.insert("panel-2", panel_2);
        colors.insert("border", over(ink, 0.15, panel));
        colors.insert("user-bg", over(ink, 0.05, bg));
        for (name, c) in base.text_like {
            colors.insert(name, readable(c, ink, &[bg, bg_2, panel, panel_2]));
        }
    }
    let under = bg.unwrap_or(base.bg);
    for (key, name) in [
        (USER, "user-bg"),
        (BORDER, "border"),
        (TEXT, "text"),
        (ITALICS, "em"),
        (QUOTE, "quote"),
    ] {
        if let Some(c) = on(key, under) {
            colors.insert(name, c);
        }
    }

    Ok(ParsedTheme {
        name: fields
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_string),
        base: base.name,
        colors: colors
            .into_iter()
            .map(|(k, [r, g, b])| (k.to_string(), format!("#{r:02x}{g:02x}{b:02x}")))
            .collect(),
        used,
        ignored,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn colors_parse_in_every_form_a_theme_uses() {
        assert_eq!(
            color("rgba(220, 220, 210, 1)"),
            Some(([220, 220, 210], 1.0))
        );
        assert_eq!(color("rgb(1,2,3)"), Some(([1, 2, 3], 1.0)));
        assert_eq!(color("RGBA(1 2 3 / 50%)"), Some(([1, 2, 3], 0.5)));
        assert_eq!(color("#fff"), Some(([255; 3], 1.0)));
        assert_eq!(color("#10203000"), Some(([16, 32, 48], 0.0)));
        for bad in [
            "",
            "red",
            "#12",
            "#ééé",
            "rgba(1,2)",
            "rgba(a,b,c,1)",
            "rgb(1,2,3,NaN)",
        ] {
            assert_eq!(color(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_dark_theme_maps_its_colors_and_lists_the_rest() {
        let t = parse(&json!({
            "name": " Harbor Night ",
            "main_text_color": "rgba(230, 230, 220, 1)",
            "italics_text_color": "rgba(150, 200, 210, 1)",
            "quote_text_color": "rgba(240, 180, 90, 1)",
            "chat_tint_color": "rgba(10, 20, 40, 1)",
            "blur_tint_color": "rgba(255, 255, 255, 0.1)",
            "border_color": "not a color",
            "underline_text_color": "rgba(1, 2, 3, 1)",
            "custom_css": "body { color: red }",
            "chat_width": 55,
        }))
        .unwrap();
        assert_eq!(t.name.as_deref(), Some("Harbor Night"));
        assert_eq!(t.base, "dark");
        assert_eq!(t.colors["text"], "#e6e6dc");
        assert_eq!(t.colors["em"], "#96c8d2");
        assert_eq!(t.colors["quote"], "#f0b45a");
        assert_eq!(t.colors["bg"], "#0a1428");
        // One tenth white over the chat color.
        assert_eq!(t.colors["panel"], "#232c3e");
        assert_eq!(t.used.len(), 5);
        assert_eq!(
            t.ignored,
            [
                "border_color",
                "chat_width",
                "custom_css",
                "underline_text_color"
            ]
        );
    }

    #[test]
    fn dark_text_picks_the_light_base_and_other_text_stays_readable() {
        let t = parse(&json!({
            "main_text_color": "#101010",
            "chat_tint_color": "rgba(200, 190, 170, 1)",
            "blur_tint_color": "rgba(210, 200, 180, 1)",
        }))
        .unwrap();
        assert_eq!(t.base, "light");
        let get = |k: &str| color(&t.colors[k]).unwrap().0;
        for ink in ["muted", "accent", "danger", "ok"] {
            for surface in ["bg", "bg-2", "panel", "panel-2"] {
                let c = contrast(get(ink), get(surface));
                assert!(c >= READABLE, "{ink} on {surface} is {c:.2}");
            }
        }
    }

    #[test]
    fn text_colors_alone_leave_the_surfaces_to_the_base() {
        let t = parse(&json!({"quote_text_color": "#ffcc00"})).unwrap();
        assert_eq!(t.base, "dark");
        assert_eq!(t.colors.keys().collect::<Vec<_>>(), ["quote"]);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(parse(&json!([1])).is_err());
        assert!(parse(&json!({"name": "x", "temp": 0.7})).is_err());
        assert!(parse(&json!({"main_text_color": "blue-ish"})).is_err());
    }

    #[test]
    fn the_base_colors_match_the_web_client() {
        let css = include_str!("../../../../web/src/app.css");
        let (dark, rest) = css.split_once("\n}\n").unwrap();
        let light = rest.split_once("\n}\n").unwrap().0;
        for (block, base) in [(dark, DARK), (light, LIGHT)] {
            for (name, [r, g, b]) in base
                .text_like
                .into_iter()
                .chain([("bg", base.bg), ("text", base.text)])
            {
                let line = format!("  --{name}: #{r:02x}{g:02x}{b:02x};");
                assert!(block.contains(&line), "{} theme: {line}", base.name);
            }
        }
    }
}
