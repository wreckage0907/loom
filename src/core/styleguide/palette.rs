//! Side-by-side color tables for the offline style guide.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::scales::classify;
use super::{esc, Themes};
use crate::core::normalize::{parse_color_string, Rgba};
use crate::core::tokens::{CssToken, TokenDocument, TokenTheme};

fn parse_usage(comment: Option<&str>) -> Option<usize> {
    let text = comment?;
    let lower = text.to_ascii_lowercase();
    let pos = lower.find(" uses").or_else(|| lower.find(" use"))?;
    let before = &text[..pos];
    let token = before.split_whitespace().last()?;
    let digits: String = token.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

fn comment_is_only_usage(text: &str, usage: Option<usize>) -> bool {
    match usage {
        Some(n) => {
            let trimmed = text.trim().trim_end_matches(['.', ';']).trim();
            trimmed == format!("{n} uses")
                || trimmed == format!("{n} use")
                || trimmed == format!("{n} Uses")
        }
        None => false,
    }
}

pub(super) type Tokens<'a> = BTreeMap<&'a str, &'a CssToken>;

enum Paint<'a> {
    Literal(&'a str, Rgba),
    Unresolved,
    Unsupported,
    NonColor,
}

/// The name and arguments of a value that is exactly one function call.
/// Lists such as `rgba(…) 0 1px 2px` or `var(--a) var(--b)` are not.
pub(in crate::core) fn single_call(value: &str) -> Option<(&str, &str)> {
    let (name, rest) = value.split_once('(')?;
    let args = rest.strip_suffix(')')?;
    let mut depth = 0usize;
    for byte in args.bytes() {
        match byte {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    (depth == 0).then_some((name, args))
}

// Resolve aliases against the effective theme, including when the alias itself
// is inherited but its target is overridden. A fallback applies only when its
// target is undefined: a target that is itself broken stays flagged, although a
// browser would fall back. Never put a live var() or an arbitrary declaration
// into the viewer's inline styles.
fn paint<'a>(token: &'a CssToken, theme: &Tokens<'a>) -> Paint<'a> {
    let mut value = token.value.as_str();
    let mut seen = BTreeSet::new();
    while let Some((_, args)) =
        single_call(value).filter(|(name, _)| name.eq_ignore_ascii_case("var"))
    {
        let (target, fallback) = args
            .split_once(',')
            .map_or((args, None), |(target, rest)| (target, Some(rest)));
        let target = target.trim_ascii();
        match (theme.get(target), fallback) {
            (Some(next), _) if seen.insert(target) => value = &next.value,
            (None, Some(fallback)) => value = fallback.trim_ascii(),
            _ if names_another_kind(&token.name) => return Paint::NonColor,
            _ => return Paint::Unresolved,
        }
    }
    match parse_color_string(value) {
        // The normalizer is more lenient than a browser, which would drop the
        // declaration and leave an empty chip that looks transparent.
        Some(color) if is_css_color(value) => Paint::Literal(value, color),
        Some(_) => Paint::Unsupported,
        None if looks_like_color(&token.name, value) => Paint::Unsupported,
        None => Paint::NonColor,
    }
}

/// Whether the Colors section shows this token. A broken alias has no value.
pub(in crate::core) fn is_color(name: &str, value: Option<&str>) -> bool {
    value.map_or_else(
        || names_color(name),
        |value| parse_color_string(value).is_some() || looks_like_color(name, value),
    )
}

fn names_color(name: &str) -> bool {
    static_regex!(r"(?i)(?:^|[-_])colou?rs?(?:[-_]|$)").is_match(name)
}

/// A broken alias has no value to judge, so its name decides whether it
/// belongs to a scale that is shown elsewhere.
fn names_another_kind(name: &str) -> bool {
    let measure = static_regex!(
        r"(?i)(?:^|[-_])(?:size|width|height|font|weight|tracking|blur|opacity)(?:[-_]|$)"
    );
    !names_color(name) && (measure.is_match(name) || classify(name, None).is_some())
}

/// Color syntax that has no parsed value: a function or keyword that only a
/// browser can evaluate, or a color role holding something unreadable.
fn looks_like_color(name: &str, value: &str) -> bool {
    let function = single_call(value).is_some_and(|(function, _)| {
        static_regex!(
            r"(?i)^(?:rgba?|hsla?|hwb|(?:ok)?l(?:ab|ch)|color(?:-mix)?|light-dark|device-cmyk|contrast-color)$"
        )
        .is_match(function)
    });
    let keyword = static_regex!(
        r"(?i)^(?:#[0-9a-z]*|currentcolor|accentcolor(?:text)?|activetext|button(?:border|face|text)|canvas(?:text)?|(?:field|highlight|mark|selecteditem)(?:text)?|graytext|linktext|visitedtext)$"
    );
    let measure = static_regex!(r"(?i)^[+-]?[0-9.]+(?:%|[a-z]+)?$");
    let role = static_regex!(
        r"(?i)(?:^|[-_])(?:surface|ink|bg|fg|background|foreground|accent|brand|palette)(?:[-_]|$)"
    );
    // Bare channels, as in `--background: 0 0% 100%`, are wrapped by the app.
    let channels = static_regex!(r"^[0-9.]+(?:deg)?(?:[ ,]+[0-9.]+%?){2}(?: */ *[0-9.]+%?)?$");
    function
        || keyword.is_match(value)
        || (names_color(name) && !measure.is_match(value))
        || (role.is_match(name) && channels.is_match(value))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Number,
    Percent,
    Degrees,
    Missing,
}

fn unit(channel: &str) -> Option<Unit> {
    if channel.eq_ignore_ascii_case("none") {
        return Some(Unit::Missing);
    }
    let captures = static_regex!(r"(?i)^[+-]?(?:[0-9]*\.[0-9]+|[0-9]+)(?:e[+-]?[0-9]+)?(%|deg)?$")
        .captures(channel)?;
    Some(match captures.get(1).map(|suffix| suffix.as_str()) {
        None => Unit::Number,
        Some("%") => Unit::Percent,
        Some(_) => Unit::Degrees,
    })
}

/// Whether a color the normalizer parsed is also valid CSS that can stand
/// alone in a declaration. The original channels are kept, so check them.
pub(in crate::core) fn is_css_color(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if let Some((function, args)) = single_call(value) {
        return is_css_color_call(&function.to_ascii_lowercase(), args);
    }
    value.bytes().all(|b| b.is_ascii_alphabetic()) && !value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// CSS Color 4: commas are the legacy syntax, which only `rgb()` and `hsl()`
/// have, and which allows neither `none` nor mixed units.
fn is_css_color_call(function: &str, args: &str) -> bool {
    use Unit::{Degrees, Missing, Number, Percent};
    let legacy = args.contains(',');
    let (channels, alpha): (Vec<&str>, _) = if legacy {
        let mut parts: Vec<&str> = args.split(',').map(str::trim_ascii).collect();
        let alpha = if parts.len() == 4 { parts.pop() } else { None };
        (parts, alpha)
    } else {
        let (channels, alpha) = args
            .split_once('/')
            .map_or((args, None), |(channels, alpha)| (channels, Some(alpha)));
        (
            channels.split_ascii_whitespace().collect(),
            alpha.map(str::trim_ascii),
        )
    };
    let units: Option<Vec<Unit>> = channels.into_iter().map(unit).collect();
    let Some(&[a, b, c]) = units.as_deref() else {
        return false;
    };
    let channels_ok = match (function, legacy) {
        ("rgb" | "rgba", true) => a == b && b == c && matches!(a, Number | Percent),
        ("hsl" | "hsla", true) => matches!(a, Number | Degrees) && b == Percent && c == Percent,
        ("rgb" | "rgba" | "oklab", false) => ![a, b, c].contains(&Degrees),
        ("hsl" | "hsla", false) => a != Percent && ![b, c].contains(&Degrees),
        ("oklch", false) => ![a, b].contains(&Degrees) && c != Percent,
        _ => false,
    };
    let alpha_ok = alpha.is_none_or(|alpha| match unit(alpha) {
        Some(Number | Percent) => true,
        Some(Missing) => !legacy,
        Some(Degrees) | None => false,
    });
    channels_ok && alpha_ok
}

// Prefer the source family (e.g. --acme-color-ocean-100 or --ocean-100).
// Standalone roles without a scale get a small set of predictable groups.
pub(in crate::core) fn family(name: &str) -> String {
    let lower = name.trim_start_matches('-').to_ascii_lowercase();
    let suffix = static_regex!(r"(?:^|[-_])colou?rs?[-_]")
        .find(&lower)
        .map_or(lower.as_str(), |m| &lower[m.end()..]);
    let mut parts = suffix.split(['-', '_']).filter(|part| !part.is_empty());
    let base = parts.next().unwrap_or_default();
    match base {
        "surface" | "bg" | "background" | "card" => "Surface",
        "text" | "ink" | "fg" | "foreground" | "muted" => "Text",
        "border" | "divider" | "stroke" => "Border",
        "brand" | "primary" | "secondary" => "Brand",
        "accent" => "Accent",
        "neutral" => "Neutral",
        "success" | "error" | "warning" | "danger" | "info" | "status" => "Status",
        _ if parts.next().is_some() && base.bytes().all(|b| b.is_ascii_alphabetic()) => {
            let mut title = base.to_owned();
            title[..1].make_ascii_uppercase();
            return title;
        }
        _ => "Other",
    }
    .to_owned()
}

fn render_swatch(token: &CssToken, paint: Paint<'_>, status: &str) -> String {
    let raw = esc(&token.value);
    let mut meta = String::new();
    let chip = match paint {
        Paint::Literal(css, color) => {
            if color.a < 1.0 {
                let _ = write!(meta, "<span>alpha {:.0}%</span>", color.a * 100.0);
            }
            format!(
                r#"<span class="sg-chip" aria-hidden="true"><span class="sg-chip-fill" style="background-color: {css}"></span></span>"#
            )
        }
        Paint::Unresolved => {
            meta.push_str(r#"<span class="sg-warning">Unresolved alias</span>"#);
            String::new()
        }
        Paint::Unsupported | Paint::NonColor => {
            meta.push_str(r#"<span class="sg-warning">Unsupported color</span>"#);
            String::new()
        }
    };
    if !status.is_empty() {
        let _ = write!(meta, "<span>{status}</span>");
    }
    let usage = parse_usage(token.comment.as_deref());
    if let Some(n) = usage {
        let unit = if n == 1 { "use" } else { "uses" };
        let _ = write!(meta, r#"<span class="sg-usage">{n} {unit}</span>"#);
    }
    let comment = token
        .comment
        .as_deref()
        .filter(|text| !text.is_empty() && !comment_is_only_usage(text, usage))
        .map(|text| format!(r#"<p class="sg-comment">{}</p>"#, esc(text)))
        .unwrap_or_default();
    format!(
        r#"<div class="sg-swatch">{chip}<div class="sg-swatch-body">
<button class="sg-copy sg-copy-value" type="button" data-copy="{raw}" title="Copy raw value">{raw}</button>
<div class="sg-meta">{meta}</div>{comment}</div></div>"#
    )
}

/// Whether a theme brings colors of its own. `transparent` and `currentColor`
/// look the same in every theme, so they do not make one.
pub(super) fn has_colors(tokens: &[CssToken]) -> bool {
    let theme: Tokens = tokens.iter().map(|t| (t.name.as_str(), t)).collect();
    let is_color = |t: &&CssToken| match paint(t, &theme) {
        Paint::Literal(_, color) => !color.is_transparent(),
        Paint::Unsupported => !t.value.eq_ignore_ascii_case("currentcolor"),
        Paint::Unresolved | Paint::NonColor => false,
    };
    theme.values().any(is_color)
}

pub(super) fn render_palette_section(doc: &TokenDocument) -> String {
    let has_dark = Themes::of(doc).dark;
    // Last declaration wins within each theme. The effective dark map also
    // gives us the sorted union, including names only defined in dark mode.
    fn entry(t: &CssToken) -> (&str, &CssToken) {
        (&t.name, t)
    }
    let light: Tokens = doc.light.iter().map(entry).collect();
    let mut dark = light.clone();
    dark.extend(doc.dark.iter().map(entry));
    let mut groups: BTreeMap<_, Vec<String>> = BTreeMap::new();
    for (&name, &token) in &dark {
        let base = light.get(name).map(|&t| (t, paint(t, &light)));
        let dark_paint = paint(token, &dark);
        if matches!(base, None | Some((_, Paint::NonColor)))
            && matches!(dark_paint, Paint::NonColor)
        {
            continue;
        }
        let dark_cell = if !has_dark {
            r#"<span class="sg-empty">No dark theme</span>"#.to_owned()
        } else {
            let status = match base {
                None => "",
                Some(_) if token.theme == TokenTheme::Light => "Inherited",
                Some(_) => "Override",
            };
            render_swatch(token, dark_paint, status)
        };
        let light_cell = match base {
            Some((t, paint)) => render_swatch(t, paint, ""),
            None => r#"<span class="sg-empty">Dark only</span>"#.to_owned(),
        };
        let group = family(name);
        let name = esc(name);
        // List the fallback group after the named families.
        groups.entry((group == "Other", group)).or_default().push(format!(
            r#"<tr id="color{name}" tabindex="-1">
<th scope="row"><button class="sg-copy" type="button" data-copy="{name}" title="Copy token name"><code>{name}</code></button></th>
<td><span class="sg-theme-label" aria-hidden="true">Light</span>{light_cell}</td>
<td><span class="sg-theme-label" aria-hidden="true">Dark</span>{dark_cell}</td></tr>"#
        ));
    }

    let count: usize = groups.values().map(Vec::len).sum();
    if count == 0 {
        return String::new();
    }
    let mut html = format!(
        r#"<span class="sg-section-note">{count} color tokens · Select a name or value to copy it. Checkerboards show transparency.</span>"#
    );
    for ((_, group), rows) in groups {
        let _ = write!(
            html,
            r#"<table class="sg-colors"><caption>{}</caption>
<thead><tr><th scope="col">Name</th><th scope="col">Light</th><th scope="col">Dark</th></tr></thead><tbody>"#,
            esc(&group)
        );
        for row in rows {
            html.push_str(&row);
        }
        html.push_str("</tbody></table>");
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tokens::parse_tokens_css;

    fn row<'a>(html: &'a str, name: &str) -> &'a str {
        let (_, rest) = html.split_once(&format!(r#"id="color{name}""#)).unwrap();
        rest.split_once("</tr>").unwrap().0
    }

    #[test]
    fn compares_roles_not_values_and_resolves_inherited_aliases_per_theme() {
        let doc = parse_tokens_css(include_str!("../../../tests/fixtures/guide-colors.css"));
        let html = render_palette_section(&doc);
        assert!(html.contains("11 color tokens"));
        assert!(!html.contains("--space") && !html.contains("--surface-radius"));
        assert_eq!(html.matches("<caption>Surface</caption>").count(), 1);
        assert_eq!(
            html.matches(r#"<th scope="col">Dark</th>"#).count(),
            html.matches("<table").count()
        );
        let card = row(&html, "--color-surface-card");
        assert!(card.contains("23 uses") && card.contains("7 uses"));
        assert!(card.find("#fff").unwrap() < card.find("#000").unwrap());
        let base = row(&html, "--color-surface-base");
        assert!(base.contains("Canvas &amp; panels"));
        assert_eq!(base.matches(r##"data-copy="#fff""##).count(), 2);
        assert!(base.contains("Override"));
        let link = row(&html, "--text-link");
        assert!(link.contains("Inherited"));
        assert_eq!(link.matches(r#"data-copy="var(--ink)""#).count(), 2);
        assert!(
            link.find("background-color: #123").unwrap()
                < link.find("background-color: #abc").unwrap()
        );
        let night = row(&html, "--surface-night");
        assert!(night.contains("Dark only"));
        assert_eq!(night.matches("sg-chip-fill").count(), 1);
        assert!(row(&html, "--veil").contains("background-color: rgba(0, 0, 0, 0.12)"));
        for name in ["--odd", "--color-cycle", "--color-comma", "--border"] {
            assert!(!row(&html, name).contains("sg-chip-fill"));
        }
    }

    #[test]
    fn preserves_long_names_and_escapes_unknown_values_without_inventing_samples() {
        let long = format!("--acme-color-ocean-{}", "a".repeat(150));
        let doc = parse_tokens_css(&format!(
            r#":root {{
            {long}: #1234;
            --color-missing: var(--missing);
            --color-bad: "<script>&";
            --42: transparent;
            --ocean-100: red;
            --ocean-100: blue;
        }}"#
        ));
        let html = render_palette_section(&doc);
        assert_eq!(html.matches("<caption>Ocean</caption>").count(), 1);
        assert!(html.contains("<caption>Other</caption>"));
        assert!(html.contains(&format!(r#"data-copy="{long}""#)));
        assert_eq!(html.matches("No dark theme").count(), 5);
        assert_eq!(html.matches("sg-chip-fill").count(), 3);
        assert!(!html.contains("background-color: red"));
        assert!(row(&html, "--color-missing").contains("Unresolved alias"));
        let bad = row(&html, "--color-bad");
        assert!(bad.contains("Unsupported color"));
        assert!(bad.contains("&quot;&lt;script&gt;&amp;&quot;"));
        assert!(!bad.contains("<script>"));
    }

    /// The tokens that got a row, and the first color painted for each.
    fn painted(css: &str) -> BTreeMap<String, Option<String>> {
        let html = render_palette_section(&parse_tokens_css(css));
        let names = static_regex!(r#"<tr id="color([^"]+)""#).captures_iter(&html);
        names
            .map(|found| {
                let fill = row(&html, &found[1])
                    .split_once("background-color: ")
                    .map(|(_, rest)| rest.split('"').next().unwrap().to_owned());
                (found[1].to_owned(), fill)
            })
            .collect()
    }

    #[test]
    fn alias_fallbacks_follow_css_and_other_kinds_stay_out() {
        let rows = painted(
            ":root {
            --fine: red;
            --space-1: 8px;
            --space-2: var(--space-1, 4px);
            --space-3: var(--missing);
            --used: var(--fine, blue);
            --spare: var(--missing, rgb(1, 2, 3));
            --nested: var(--missing, var(--fine));
            --broken: var(--missing);
            --cycle: var(--cycle, red);
            --pair: var(--fine) var(--fine);
        }",
        );
        let fill = |name: &str| rows.get(name).map(Option::as_deref);
        assert_eq!(fill("--used"), Some(Some("red")));
        assert_eq!(fill("--spare"), Some(Some("rgb(1, 2, 3)")));
        assert_eq!(fill("--nested"), Some(Some("red")));
        assert_eq!(fill("--broken"), Some(None));
        assert_eq!(fill("--cycle"), Some(None));
        for name in ["--space-1", "--space-2", "--space-3", "--pair"] {
            assert_eq!(fill(name), None, "{name}");
        }
    }

    #[test]
    fn a_color_word_in_the_name_does_not_make_a_value_a_color() {
        let rows = painted(
            ":root {
            --surface-radius: 12px;
            --color-swatch-size: 40px;
            --brand-font: Inter, sans-serif;
            --shadow-accent: 0 1px 2px #369;
            --shadow-first: rgba(0, 0, 0, .1) 0 1px 2px;
            --bg-hero: linear-gradient(red, blue);
            --background: 0 0% 100%;
            --color-odd: nonsense;
        }",
        );
        let names: Vec<&str> = rows.keys().map(String::as_str).collect();
        assert_eq!(names, ["--background", "--color-odd"]);
        assert!(rows.values().all(Option::is_none));
    }

    #[test]
    fn system_colors_are_listed_but_never_painted() {
        let rows = painted(":root { --text: CanvasText; --border: buttonborder; --font: Inter; }");
        assert_eq!(rows.len(), 2);
        assert!(rows.values().all(Option::is_none));
    }

    // Expected values come from `CSS.supports("color", …)` in Chromium.
    #[test]
    fn only_syntax_a_browser_accepts_is_painted() {
        let valid = [
            "#123",
            "#1234",
            "rgb(1, 2, 3)",
            "rgb(1 2 3)",
            "rgb(10%, 20%, 30%)",
            "rgb(10% 20 30)",
            "rgb(1, 2, 3, .5)",
            "rgb(1 2 3 / 50%)",
            "rgba(1 2 3)",
            "rgb(1e1 2 3)",
            "rgb(+1 2 3)",
            "hsl(210, 50%, 40%)",
            "hsl(210 50 40)",
            "hsla(210 50% 40% / .5)",
            "oklch(60% 0.2 40)",
            "oklch(0.6 40% 40deg / 50%)",
            "oklch(none none none)",
            "oklab(60% 10% -0.1 / .5)",
        ];
        let invalid = [
            "#12",
            "#12345",
            "rgb(10%, 20, 30)",
            "rgb(1 2 3 .5)",
            "rgb(1, 2, 3 / .5)",
            "rgb(1., 2, 3)",
            "rgb(1, 2, 3, 4, 5)",
            "rgb(1 2)",
            "rgb(1,,2,3)",
            "rgb(1, 2, 3,)",
            "rgb(1 2 3 /)",
            "hsl(210, 50, 40)",
            "hsl(50%, 50%, 40%)",
            "hsl(210 50% 40% .5)",
            "oklch(60%, 0.2, 40)",
            "oklch(0.6 0.1 40%)",
            "oklab(0.6, 0.1, 0.1)",
            "oklab(0.6 0.1 40deg)",
        ];
        for value in valid {
            let rows = painted(&format!(":root {{ --x: {value}; }}"));
            assert_eq!(rows["--x"].as_deref(), Some(value));
        }
        for value in invalid {
            let rows = painted(&format!(":root {{ --x: {value}; }}"));
            assert_eq!(rows["--x"], None, "{value}");
        }
    }
}
