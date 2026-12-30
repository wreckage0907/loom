//! The values that DESIGN.md allows, and how each is written in CSS.
//!
//! Every value goes through [`css_value`] in both directions. Its result can
//! stand in a declaration as it is: it never holds a `;`, a brace, a comment
//! or an open quote, whatever the file says.

use serde_yaml_ng::Value;

use crate::core::normalize::parse_color_string;
use crate::core::styleguide::palette::{is_css_color, single_call};
use crate::core::token_index::one_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum Wants {
    Color,
    Length,
    Spacing,
    Family,
    Weight,
    LineHeight,
    FontSettings,
    Duration,
    Easing,
}

impl Wants {
    /// What the value should have been, to follow "expected".
    pub fn expected(self) -> &'static str {
        match self {
            Self::Color => "a CSS color",
            Self::Length => "a px, rem or em length",
            Self::Spacing => "a px, rem or em length, or a number",
            Self::Family => "a font family",
            Self::Weight => "a font weight from 1 to 1000",
            Self::LineHeight => "a number, or a px, rem or em length",
            Self::FontSettings => "font settings such as `tnum`",
            Self::Duration => "a duration in ms",
            Self::Easing => "an easing such as `ease-out` or `cubic-bezier(0.2, 0, 0, 1)`",
        }
    }
}

/// `text` as CSS, or `None` when it is not such a value. The result is
/// normalized, and giving it back returns it unchanged.
pub(super) fn css_value(wants: Wants, text: &str) -> Option<String> {
    let text = one_line(text);
    match wants {
        Wants::Color => is_color(&text).then_some(text),
        Wants::Length => length(&text),
        Wants::Spacing => {
            let parts: Option<Vec<String>> = text.split(' ').map(space).collect();
            parts.map(|parts| parts.join(" "))
        }
        Wants::Family => {
            let families: Option<Vec<String>> = split_list(&text).map(family).collect();
            families.map(|families| families.join(", "))
        }
        Wants::Weight => match text.as_str() {
            "normal" => Some("400".to_owned()),
            "bold" => Some("700".to_owned()),
            _ => number(&text)
                .filter(|weight| (1.0..=1000.0).contains(weight))
                .map(show),
        },
        Wants::LineHeight => number(&text).map(show).or_else(|| length(&text)),
        Wants::FontSettings => {
            let settings: Option<Vec<String>> = split_list(&text).map(font_setting).collect();
            settings.map(|settings| settings.join(", "))
        }
        Wants::Duration => duration(&text),
        Wants::Easing => static_regex!(
            r"^(?:linear|ease|ease-in|ease-out|ease-in-out|(?:steps|cubic-bezier)\([a-z0-9 .,+-]+\))$"
        )
        .is_match(&text)
        .then_some(text),
    }
}

/// A CSS value as a DESIGN.md shows it: numbers as numbers, and font names
/// without the quotes that only CSS needs.
pub(super) fn yaml_value(wants: Wants, css: &str) -> Value {
    let text = match wants {
        Wants::Weight | Wants::LineHeight | Wants::Spacing => {
            return number(css).map_or_else(|| Value::from(css), yaml_number);
        }
        Wants::Family | Wants::FontSettings => split_list(css)
            .map(|item| {
                let bare = unquoted(item).unwrap_or(item);
                let same = css_value(wants, bare).is_some_and(|css| css == item);
                if same { bare } else { item }.to_owned()
            })
            .collect::<Vec<String>>()
            .join(", "),
        _ => css.to_owned(),
    };
    Value::from(text)
}

fn yaml_number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        Value::from(number as i64)
    } else {
        Value::from(number)
    }
}

/// The color syntax that the spec lists. The functions at the end are the ones
/// that Loom cannot work out, so only their characters are checked.
fn is_color(text: &str) -> bool {
    if parse_color_string(text).is_some() {
        return is_css_color(text);
    }
    single_call(text).is_some_and(|(function, args)| {
        ["hwb", "lch", "lab", "color-mix"].contains(&function.to_ascii_lowercase().as_str())
            && static_regex!(r"^[A-Za-z0-9 .,%()#/+-]*[A-Za-z0-9%)]$").is_match(args)
            && !args.contains("var(")
            && !args.contains("/*")
    })
}

fn number(text: &str) -> Option<f64> {
    static_regex!(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)$")
        .is_match(text)
        .then(|| text.parse().ok())?
        .filter(|number: &f64| number.is_finite())
}

/// The shortest way to write a number, so that `1.50` and `1.5` are one value.
fn show(number: f64) -> String {
    let number = if number == 0.0 { 0.0 } else { number };
    format!("{number}")
}

fn length(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let unit = ["px", "rem", "em"]
        .into_iter()
        .find(|unit| lower.ends_with(unit));
    let amount = number(&lower[..lower.len() - unit.map_or(0, str::len)])?;
    match unit {
        Some(unit) => Some(format!("{}{unit}", show(amount))),
        None => (amount == 0.0).then(|| "0px".to_owned()),
    }
}

fn space(text: &str) -> Option<String> {
    length(text).or_else(|| number(text).map(show))
}

fn duration(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let ms = if let Some(ms) = lower.strip_suffix("ms") {
        number(ms)?
    } else if let Some(seconds) = lower.strip_suffix('s') {
        (number(seconds)? * 1e6).round() / 1e3
    } else {
        number(&lower).filter(|zero| *zero == 0.0)?
    };
    (ms.is_finite() && ms >= 0.0).then(|| format!("{}ms", show(ms)))
}

/// Split on the commas outside quotes.
fn split_list(text: &str) -> impl Iterator<Item = &str> {
    let mut quote = None;
    text.split(move |c: char| {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
        quote.is_none() && c == ','
    })
    .map(str::trim)
}

/// The text inside a pair of quotes around the whole item.
fn unquoted(item: &str) -> Option<&str> {
    ['"', '\''].into_iter().find_map(|quote| {
        item.strip_prefix(quote)?
            .strip_suffix(quote)
            .filter(|inner| !inner.contains(quote))
    })
}

/// A family name on its own, quoted unless it is one CSS identifier. Keywords
/// such as `sans-serif` and `-apple-system` do not work inside quotes.
fn family(item: &str) -> Option<String> {
    let name = unquoted(item).unwrap_or(item).trim();
    if name.is_empty() || name.contains(['"', '\\', '<', '>', '{', '}', ';', '(', ')']) {
        return None;
    }
    if name.contains("/*") || name.contains("*/") || name.chars().any(char::is_control) {
        return None;
    }
    if static_regex!(r"^-?[A-Za-z_][A-Za-z0-9_-]*$").is_match(name) {
        return Some(name.to_owned());
    }
    Some(format!("\"{name}\""))
}

/// `ss01` or `"wght" 650` as CSS takes it, with the tag in quotes.
fn font_setting(item: &str) -> Option<String> {
    let found = static_regex!(
        r#"^(?:"([ -~&&[^"\\<>]]{4})"|'([ -~&&[^'"\\<>]]{4})'|([A-Za-z0-9]{4}))(?: (on|off|-?[0-9.]+))?$"#
    )
    .captures(item)?;
    let tag = found.get(1).or(found.get(2)).or(found.get(3))?.as_str();
    Some(match found.get(4).map(|value| value.as_str()) {
        None => format!("\"{tag}\""),
        Some(value @ ("on" | "off")) => format!("\"{tag}\" {value}"),
        Some(value) => format!("\"{tag}\" {}", show(number(value)?)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_become_css_or_nothing() {
        use Wants::*;
        for (wants, text, css) in [
            (Color, "#1A1C1E", Some("#1A1C1E")),
            (
                Color,
                "rgba(255, 255, 255, 0.1)",
                Some("rgba(255, 255, 255, 0.1)"),
            ),
            (Color, "cornflowerblue", Some("cornflowerblue")),
            (Color, "oklch(0.5 0.2 240)", Some("oklch(0.5 0.2 240)")),
            (Color, "hwb(194 0% 0%)", Some("hwb(194 0% 0%)")),
            (
                Color,
                "color-mix(in srgb, #fff 50%, red)",
                Some("color-mix(in srgb, #fff 50%, red)"),
            ),
            (Color, "#12345", None),
            (Color, "1a1c1e", None),
            (Color, "12px", None),
            (Color, "red; } body { color: red", None),
            (Color, "color-mix(in srgb, red; } body {)", None),
            (Color, "lab(1 /* 2 3)", None),
            (Length, "16px", Some("16px")),
            (Length, "-3.0px", Some("-3px")),
            (Length, "1.50REM", Some("1.5rem")),
            (Length, "0", Some("0px")),
            (Length, "-0px", Some("0px")),
            (Length, "16", None),
            (Length, "50%", None),
            (Length, "px", None),
            (Spacing, "8px 14px", Some("8px 14px")),
            (Spacing, "12", Some("12")),
            (Spacing, "auto", None),
            (Weight, "700", Some("700")),
            (Weight, "bold", Some("700")),
            (Weight, "0", None),
            (LineHeight, "1.10", Some("1.1")),
            (LineHeight, "24px", Some("24px")),
            (Family, "Public Sans", Some("\"Public Sans\"")),
            (
                Family,
                "'SF Pro', system-ui, -apple-system",
                Some("\"SF Pro\", system-ui, -apple-system"),
            ),
            (Family, "Source Sans 3", Some("\"Source Sans 3\"")),
            (Family, "Inter, , serif", None),
            (Family, "\"Inter", None),
            (Family, "Inter</style>", None),
            (Family, "var(--font)", None),
            (
                FontSettings,
                "ss01, 'tnum' on",
                Some("\"ss01\", \"tnum\" on"),
            ),
            (FontSettings, "\"wght\" 650", Some("\"wght\" 650")),
            (FontSettings, "toolong", None),
            (Duration, "100ms", Some("100ms")),
            (Duration, "0.07s", Some("70ms")),
            (Duration, "0", Some("0ms")),
            (Duration, "-5ms", None),
            (Easing, "ease-out", Some("ease-out")),
            (
                Easing,
                "cubic-bezier(0.2, 0, 0, 1)",
                Some("cubic-bezier(0.2, 0, 0, 1)"),
            ),
            (Easing, "spring", None),
        ] {
            let found = css_value(wants, text);
            assert_eq!(found.as_deref(), css, "{wants:?} {text}");
            if let Some(css) = css {
                assert_eq!(
                    css_value(wants, css).as_deref(),
                    Some(css),
                    "{css} is stable"
                );
            }
        }
    }

    #[test]
    fn yaml_values_read_as_people_write_them() {
        for (wants, css, yaml) in [
            (Wants::Family, "\"SF Pro\", system-ui", "SF Pro, system-ui"),
            (Wants::Family, "\"A, B\", serif", "'\"A, B\", serif'"),
            (
                Wants::FontSettings,
                "\"ss01\", \"tnum\" on",
                "ss01, \"tnum\" on",
            ),
            (Wants::LineHeight, "1.5", "1.5"),
            (Wants::Weight, "600", "600"),
            (Wants::Color, "#fff", "'#fff'"),
        ] {
            let value = yaml_value(wants, css);
            let text = serde_yaml_ng::to_string(&value).unwrap();
            assert_eq!(text.trim_end(), yaml, "{css}");
        }
    }
}
