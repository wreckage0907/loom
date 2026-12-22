//! Side-by-side color tables for the offline style guide.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::esc;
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

type Tokens<'a> = BTreeMap<&'a str, &'a CssToken>;

enum Paint<'a> {
    Literal(&'a str, Rgba),
    Unresolved,
    Unsupported,
    NonColor,
}

// Resolve simple aliases against the effective theme, including when the
// alias itself is inherited but its target is overridden. Never put a live
// var() or an arbitrary declaration into the viewer's inline styles.
fn paint<'a>(token: &'a CssToken, theme: &Tokens<'a>) -> Paint<'a> {
    let mut value = token.value.as_str();
    let mut seen = BTreeSet::new();
    while static_regex!(r"(?i)^var\(").is_match(value) {
        let Some(name) = value[4..].strip_suffix(')').map(str::trim) else {
            return Paint::Unresolved;
        };
        let Some(target) = theme.get(name) else {
            return Paint::Unresolved;
        };
        if !seen.insert(name) {
            return Paint::Unresolved;
        }
        value = &target.value;
    }
    if let Some(color) = parse_color_string(value) {
        // The normalizer also accepts bare hex and some partial functions.
        // Only embed self-contained CSS literals in a background declaration.
        if safe_literal(value) {
            return Paint::Literal(value, color);
        }
        return Paint::Unsupported;
    }
    let color_syntax = static_regex!(
        r"(?i)^(#|currentcolor$|(?:rgba?|hsla?|hwb|(?:ok)?l(?:ab|ch)|color(?:-mix)?|light-dark|device-cmyk|contrast-color)\()"
    );
    let color_name = static_regex!(
        r"(?i)(^|[-_])(?:colou?rs?|surface|ink|bg|fg|background|foreground|accent|brand|palette)(?:[-_]|$)"
    );
    if color_syntax.is_match(value) || color_name.is_match(&token.name) {
        Paint::Unsupported
    } else {
        Paint::NonColor
    }
}

fn safe_literal(value: &str) -> bool {
    if let Some(hex) = value.strip_prefix('#') {
        return hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if !value.contains('(') {
        return value.bytes().all(|b| b.is_ascii_alphabetic())
            && !value.bytes().all(|b| b.is_ascii_hexdigit());
    }
    // Keep the original channels (including OKLCH and fractional alpha).
    // Only accept three channels and an optional alpha, with no nested CSS.
    static_regex!(r"(?i)^[a-z]+\( *[a-z0-9.+%-]+(?:(?: *, *| +)[a-z0-9.+%-]+){2}(?: *[,/] *[a-z0-9.+%-]+)? *\)$")
        .is_match(value)
}

// Prefer the source family (e.g. --acme-color-ocean-100 or --ocean-100).
// Standalone roles without a scale get a small set of predictable groups.
fn family(name: &str) -> String {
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

pub(super) fn render_palette_section(doc: &TokenDocument) -> String {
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
        let dark_cell = if !doc.has_dark() {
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
        return r#"<p class="sg-empty">No color tokens in this system.</p>"#.to_owned();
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
        assert!(html.contains("8 color tokens"));
        assert!(!html.contains("--space"));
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
        for name in ["--odd", "--color-cycle"] {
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
}
