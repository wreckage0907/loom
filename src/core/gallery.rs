//! Pure HTML generator for `loom gallery` — one self-contained page that puts
//! candidate design systems side by side.
//!
//! Each candidate's custom properties are scoped under
//! `[data-candidate="<slug>"]`, so several systems can coexist without CSS
//! variables bleeding into one another. The scaffold's own literal chrome is
//! gap-declared and echoed in a visible legend; candidate token values carry
//! attached gap comments so the page also survives a strict `loom check`.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::core::normalize::{extract_colors, extract_lengths, parse_color_string, PX_PER_EM};
use crate::core::styleguide::{
    collect_chrome, esc, is_safe_var_name, legend_values_html, manifest_comment,
    sanitize_style_payload,
};
use crate::core::tokens::{CssToken, TokenDocument};

/// One candidate column.
pub struct GalleryCandidate<'a> {
    pub slug: &'a str,
    pub name: &'a str,
    pub provenance: &'a str,
    pub token_doc: &'a TokenDocument,
    pub token_count: usize,
    pub is_bound: bool,
}

fn unique_light(doc: &TokenDocument) -> Vec<&CssToken> {
    let mut seen = BTreeSet::new();
    let mut out: Vec<&CssToken> = Vec::new();
    for token in doc.light.iter().rev() {
        if seen.insert(token.name.as_str()) {
            out.push(token);
        }
    }
    out.reverse();
    out
}

fn is_state_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "success",
        "positive",
        "danger",
        "negative",
        "error",
        "warning",
        "essential",
        "want",
        "correct",
        "wrong",
        "info",
        "status",
        "alert",
        "primary",
        "accent",
        "brand",
        "link",
    ]
    .iter()
    .any(|needle| n.contains(needle))
}

fn palette_tokens(doc: &TokenDocument, limit: usize) -> Vec<&CssToken> {
    let mut scored: Vec<(u8, usize, &CssToken)> = Vec::new();
    let mut seen_values: BTreeSet<String> = BTreeSet::new();

    for (index, token) in unique_light(doc).into_iter().enumerate() {
        if !is_safe_var_name(&token.name) {
            continue;
        }
        let Some(color) = parse_color_string(&token.value) else {
            continue;
        };
        if !seen_values.insert(color.rgba_key()) {
            continue;
        }
        let priority = if color.a < 0.999 {
            3
        } else if is_state_name(&token.name) {
            0
        } else if color.chroma() >= 10.0 {
            1
        } else {
            2
        };
        scored.push((priority, index, token));
    }

    scored.sort_by_key(|(priority, index, _)| (*priority, *index));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, token)| token)
        .collect()
}

fn first_safe<F>(doc: &TokenDocument, predicate: F) -> Option<&CssToken>
where
    F: Fn(&CssToken) -> bool,
{
    unique_light(doc)
        .into_iter()
        .find(|token| is_safe_var_name(&token.name) && predicate(token))
}

fn is_size_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    if name.contains("weight")
        || name.contains("family")
        || name.contains("line-height")
        || name.contains("tracking")
        || name.contains("letter")
    {
        return false;
    }
    let scaleish = name.starts_with("--type")
        || name.starts_with("--font-size")
        || name.starts_with("--text-size")
        || name.starts_with("--size-text");
    scaleish && !extract_lengths(&token.value, PX_PER_EM).is_empty()
}

fn is_spacing_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    (name.starts_with("--space")
        || name.starts_with("--spacing")
        || name.starts_with("--gap")
        || name.starts_with("--inset"))
        && !extract_lengths(&token.value, PX_PER_EM).is_empty()
}

fn is_radius_token(token: &CssToken) -> bool {
    token.name.to_ascii_lowercase().contains("radius") && !token.value.trim().is_empty()
}

fn find_mono_size(doc: &TokenDocument) -> Option<&CssToken> {
    first_safe(doc, |token| {
        let name = token.name.to_ascii_lowercase();
        (name.contains("mono") || name.contains("code")) && is_size_token(token)
    })
}

fn size_value(token: &CssToken) -> f64 {
    extract_lengths(&token.value, PX_PER_EM)
        .into_iter()
        .next()
        .map(|(_, px)| px)
        .unwrap_or(16.0)
}

fn candidate_declaration(token: &CssToken) -> String {
    if !is_safe_var_name(&token.name) {
        return String::new();
    }
    let mut value = String::with_capacity(token.value.len());
    let chars: Vec<char> = token.value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            value.push_str("/ *");
            i += 2;
        } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            value.push_str("* /");
            i += 2;
        } else {
            match chars[i] {
                '{' => value.push_str("\\{"),
                '}' => value.push_str("\\}"),
                ';' => value.push(' '),
                ch => value.push(ch),
            }
            i += 1;
        }
    }
    format!("  {}: {} /* gap: candidate token */;\n", token.name, value)
}

/// A CSS/HTML-safe candidate key. Real slugs are already restricted to
/// `[a-z0-9-]`; this keeps even hostile inputs from injecting markup into the
/// scoped selectors.
fn scope_key(slug: &str) -> String {
    let mut out = String::with_capacity(slug.len());
    let mut pending_dash = false;
    for ch in slug.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if out.len() > 80 {
        out.truncate(80);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "candidate".to_string()
    } else {
        out
    }
}

fn is_family_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    let familyish = name.starts_with("--font")
        || name.starts_with("--family")
        || name.starts_with("--type-family");
    if !familyish || name.contains("weight") || name.contains("size") {
        return false;
    }
    let value = token.value.trim();
    !value.is_empty()
        && value.parse::<f64>().is_err()
        && extract_lengths(value, PX_PER_EM).is_empty()
}

fn has_light_token(doc: &TokenDocument, name: &str) -> bool {
    doc.light
        .iter()
        .any(|token| token.name == name && is_safe_var_name(&token.name))
}

fn pick_var(doc: &TokenDocument, candidates: &[&str], fallback: &str) -> String {
    for name in candidates {
        if has_light_token(doc, name) {
            return format!("var({name})");
        }
    }
    format!("var({fallback})")
}

fn sorted_size_tokens(doc: &TokenDocument) -> Vec<&CssToken> {
    let mut sizes: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_size_token(token) && is_safe_var_name(&token.name))
        .collect();
    sizes.sort_by(|a, b| {
        size_value(a)
            .partial_cmp(&size_value(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    sizes
}

fn size_name(
    doc: &TokenDocument,
    named: &[&str],
    prefer_largest: bool,
    exclude: &[String],
) -> Option<String> {
    for name in named {
        if has_light_token(doc, name) && !exclude.iter().any(|used| used == name) {
            return Some((*name).to_string());
        }
    }
    let mut sizes = sorted_size_tokens(doc);
    if prefer_largest {
        sizes.reverse();
    }
    sizes
        .into_iter()
        .find(|token| !exclude.contains(&token.name))
        .map(|token| token.name.clone())
}

fn pick_family(doc: &TokenDocument) -> String {
    let families: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_family_token(token) && is_safe_var_name(&token.name))
        .collect();
    for needle in ["sans", "body", "primary", "1"] {
        if let Some(token) = families
            .iter()
            .find(|token| token.name.to_ascii_lowercase().contains(needle))
        {
            return format!("var({})", token.name);
        }
    }
    if let Some(token) = families.first() {
        return format!("var({})", token.name);
    }
    "var(--gl-font-body)".to_string()
}

fn pick_mono_family(doc: &TokenDocument) -> String {
    let families: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_family_token(token) && is_safe_var_name(&token.name))
        .collect();
    if let Some(token) = families.iter().find(|token| {
        let name = token.name.to_ascii_lowercase();
        name.contains("mono")
            || name.contains("code")
            || token.value.to_ascii_lowercase().contains("mono")
    }) {
        return format!("var({})", token.name);
    }
    "var(--gl-font-mono)".to_string()
}

fn render_gv_vars(doc: &TokenDocument) -> String {
    let mut css = String::new();
    let _ = writeln!(
        css,
        "  --gv-primary: {};",
        pick_var(
            doc,
            &[
                "--color-primary",
                "--color-accent-1",
                "--color-accent",
                "--color-brand",
                "--color-link"
            ],
            "--gl-accent"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-primary-ink: {};",
        pick_var(
            doc,
            &[
                "--color-on-primary",
                "--color-bg",
                "--color-white",
                "--color-surface"
            ],
            "--gl-surface"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-surface: {};",
        pick_var(
            doc,
            &[
                "--color-bg",
                "--color-surface",
                "--surface-subtle",
                "--surface-base"
            ],
            "--gl-surface"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-card: {};",
        pick_var(
            doc,
            &[
                "--color-card",
                "--color-surface",
                "--surface-subtle",
                "--surface-card"
            ],
            "--gl-surface-alt"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-ink: {};",
        pick_var(
            doc,
            &[
                "--color-text",
                "--ink-primary",
                "--color-black",
                "--color-foreground"
            ],
            "--gl-ink"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-muted: {};",
        pick_var(
            doc,
            &[
                "--color-muted-text",
                "--color-neutral-icon",
                "--color-text-secondary",
                "--ink-secondary"
            ],
            "--gl-ink-3"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-border: {};",
        pick_var(
            doc,
            &[
                "--color-neutral-border",
                "--color-divider",
                "--color-border",
                "--border-default"
            ],
            "--gl-border"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-success: {};",
        pick_var(
            doc,
            &["--color-positive", "--color-success", "--color-correct-bg"],
            "--gl-positive"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-danger: {};",
        pick_var(
            doc,
            &[
                "--color-want",
                "--color-negative",
                "--color-error",
                "--color-wrong-bg"
            ],
            "--gl-negative"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-warning: {};",
        pick_var(
            doc,
            &["--color-warning", "--color-caution"],
            "--gl-accent-hover"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-radius: {};",
        pick_var(
            doc,
            &["--radius-control", "--radius-card", "--radius-bar"],
            "--gl-radius"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-radius-pill: {};",
        pick_var(
            doc,
            &["--radius-pill", "--radius-pill-lg", "--radius-full"],
            "--gl-radius-pill"
        )
    );
    let _ = writeln!(
        css,
        "  --gv-gap: {};",
        pick_var(doc, &["--space-5", "--space-4", "--space-2"], "--gl-gap")
    );
    let _ = writeln!(
        css,
        "  --gv-pad: {};",
        pick_var(doc, &["--space-7", "--space-6", "--space-5"], "--gl-pad")
    );
    let _ = writeln!(
        css,
        "  --gv-pad-lg: {};",
        pick_var(
            doc,
            &["--space-10", "--space-9", "--space-8"],
            "--gl-pad-lg"
        )
    );
    let _ = writeln!(css, "  --gv-font: {};", pick_family(doc));
    let _ = writeln!(css, "  --gv-mono: {};", pick_mono_family(doc));

    let mut used: Vec<String> = Vec::new();
    let headline = size_name(
        doc,
        &[
            "--type-title",
            "--type-display",
            "--type-h1",
            "--font-size-xl",
        ],
        true,
        &used,
    );
    if let Some(name) = &headline {
        used.push(name.clone());
        let _ = writeln!(css, "  --gv-size-headline: var({name});");
    } else {
        let _ = writeln!(css, "  --gv-size-headline: var(--gl-size-headline);");
    }

    let body = size_name(
        doc,
        &[
            "--type-body",
            "--type-secondary",
            "--text-body",
            "--font-size-md",
        ],
        false,
        &used,
    );
    if let Some(name) = &body {
        used.push(name.clone());
        let _ = writeln!(css, "  --gv-size-body: var({name});");
    } else {
        let _ = writeln!(css, "  --gv-size-body: var(--gl-size-body);");
    }

    let small = size_name(
        doc,
        &[
            "--type-caption",
            "--type-small",
            "--text-caption",
            "--font-size-sm",
        ],
        false,
        &used,
    );
    if let Some(name) = &small {
        let _ = writeln!(css, "  --gv-size-small: var({name});");
    } else {
        let _ = writeln!(css, "  --gv-size-small: var(--gl-size-small);");
    }

    css
}

fn render_scope_css(candidate: &GalleryCandidate<'_>) -> String {
    let slug = scope_key(candidate.slug);

    let mut css = String::new();
    let _ = writeln!(css, "[data-candidate=\"{slug}\"] {{");
    let mut seen = BTreeSet::new();
    let mut light_tokens: Vec<&CssToken> = Vec::new();
    for token in candidate.token_doc.light.iter().rev() {
        if seen.insert(token.name.as_str()) {
            light_tokens.push(token);
        }
    }
    light_tokens.reverse();
    for token in light_tokens {
        css.push_str(&candidate_declaration(token));
    }
    css.push_str(&render_gv_vars(candidate.token_doc));
    css.push_str("}\n");

    if candidate.token_doc.has_dark() {
        let _ = writeln!(css, "[data-theme=\"dark\"] [data-candidate=\"{slug}\"] {{");
        let mut dark_seen = BTreeSet::new();
        let mut dark_tokens: Vec<&CssToken> = Vec::new();
        for token in candidate.token_doc.dark.iter().rev() {
            if dark_seen.insert(token.name.as_str()) {
                dark_tokens.push(token);
            }
        }
        dark_tokens.reverse();
        for token in dark_tokens {
            css.push_str(&candidate_declaration(token));
        }
        css.push_str("}\n");
    } else {
        // Light-only candidate: keep the dark preview legible with loom chrome.
        let _ = writeln!(css, "[data-theme=\"dark\"] [data-candidate=\"{slug}\"] {{");
        css.push_str(
            "  --gv-primary: var(--gl-accent);\n\
  --gv-primary-ink: var(--gl-canvas);\n\
  --gv-surface: var(--gl-surface);\n\
  --gv-card: var(--gl-surface-alt);\n\
  --gv-ink: var(--gl-ink);\n\
  --gv-muted: var(--gl-ink-3);\n\
  --gv-border: var(--gl-border);\n\
  --gv-success: var(--gl-positive);\n\
  --gv-danger: var(--gl-negative);\n\
  --gv-warning: var(--gl-accent-hover);\n",
        );
        css.push_str("}\n");
    }

    css
}

fn render_palette_strip(doc: &TokenDocument) -> String {
    let tokens = palette_tokens(doc, 8);
    if tokens.is_empty() {
        return "<p class=\"gl-empty\">No color tokens.</p>".to_string();
    }
    let mut html = String::from("<div class=\"gl-strip\">");
    for token in tokens {
        let name = esc(&token.name);
        let value = esc(&token.value);
        let _ = write!(
            html,
            "<span class=\"gl-strip-swatch\" title=\"{} · {}\"><span class=\"gl-strip-fill\" style=\"background: var({})\"></span></span>",
            name, value, name
        );
    }
    html.push_str("</div>");
    html
}

fn render_type_specimen(doc: &TokenDocument) -> String {
    let sizes: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_safe_var_name(&token.name) && is_size_token(token))
        .collect();
    let headline = sizes.iter().copied().max_by(|a, b| {
        size_value(a)
            .partial_cmp(&size_value(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let body = sizes
        .iter()
        .copied()
        .filter(|token| {
            headline.is_none_or(|headline| (size_value(token) - size_value(headline)).abs() > 0.01)
        })
        .min_by(|a, b| {
            size_value(a)
                .partial_cmp(&size_value(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    let mono = find_mono_size(doc);

    let mut html = String::from("<div class=\"gl-type\">");
    let headline_size = headline
        .map(|token| format!(" style=\"font-size: var({})\"", esc(&token.name)))
        .unwrap_or_default();
    let _ = write!(html, "<div class=\"gl-headline\"{headline_size}>Aa</div>");

    let body_size = body
        .map(|token| format!(" style=\"font-size: var({})\"", esc(&token.name)))
        .unwrap_or_default();
    let _ = write!(
        html,
        "<p class=\"gl-body\"{body_size}>The quick brown fox jumps over the lazy dog.</p>"
    );

    let mono_size = mono
        .map(|token| format!(" style=\"font-size: var({})\"", esc(&token.name)))
        .unwrap_or_default();
    let _ = write!(
        html,
        "<div class=\"gl-mono\"{mono_size}>--token: 12,480.55</div>"
    );
    html.push_str("</div>");
    html
}

fn render_radii_spacing(doc: &TokenDocument) -> String {
    let radii: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_safe_var_name(&token.name) && is_radius_token(token))
        .take(3)
        .collect();
    let spacing: Vec<&CssToken> = unique_light(doc)
        .into_iter()
        .filter(|token| is_safe_var_name(&token.name) && is_spacing_token(token))
        .take(4)
        .collect();

    let mut html = String::from("<div class=\"gl-mini\">");
    html.push_str("<div class=\"gl-mini-block\"><span class=\"gl-mini-title\">Radii</span><div class=\"gl-radii\">");
    if radii.is_empty() {
        html.push_str("<span class=\"gl-empty\">none</span>");
    } else {
        for token in radii {
            let _ = write!(
                html,
                "<span class=\"gl-radius\" style=\"border-radius: var({})\" title=\"{} · {}\"></span>",
                esc(&token.name),
                esc(&token.name),
                esc(&token.value)
            );
        }
    }
    html.push_str("</div></div>");

    html.push_str("<div class=\"gl-mini-block\"><span class=\"gl-mini-title\">Spacing</span><div class=\"gl-spacing\">");
    if spacing.is_empty() {
        html.push_str("<span class=\"gl-empty\">none</span>");
    } else {
        for token in spacing {
            let _ = write!(
                html,
                "<span class=\"gl-space\" style=\"width: var({})\" title=\"{} · {}\"></span>",
                esc(&token.name),
                esc(&token.name),
                esc(&token.value)
            );
        }
    }
    html.push_str("</div></div></div>");
    html
}

fn render_mini_components() -> String {
    r#"<div class="gl-preview">
  <div class="gl-row">
    <button class="gl-btn gl-btn-primary" type="button">Primary</button>
    <button class="gl-btn gl-btn-secondary" type="button">Secondary</button>
    <span class="gl-badge">+ 2.4%</span>
  </div>
  <input class="gl-input" type="email" placeholder="you@example.com" value="">
  <div class="gl-metric">
    <span class="gl-metric-label">Balance</span>
    <strong class="gl-metric-value">$12,480.55</strong>
  </div>
</div>"#
        .to_string()
}

fn candidate_value_key(token: &CssToken) -> bool {
    !extract_colors(&token.value, true).is_empty()
        || !extract_lengths(&token.value, PX_PER_EM).is_empty()
}

fn collect_candidate_values(candidates: &[GalleryCandidate<'_>]) -> Vec<String> {
    let mut values: BTreeSet<String> = BTreeSet::new();
    for candidate in candidates {
        for token in candidate.token_doc.all_tokens() {
            if candidate_value_key(token) {
                values.insert(token.value.clone());
            }
        }
    }
    values.into_iter().collect()
}

const GALLERY_CHROME_CSS: &str = r##"
/* ---- loom gallery chrome (review surface, not any candidate's system) ---- */
:root {
  --gl-canvas: #faf7f2;
  --gl-surface: #ffffff;
  --gl-surface-alt: #f3efe8;
  --gl-border: #e6dfd3;
  --gl-ink: #2c2a26;
  --gl-ink-2: #57534c;
  --gl-ink-3: #8a857c;
  --gl-accent: #d97706;
  --gl-accent-hover: #b45309;
  --gl-accent-soft: #fef3c7;
  --gl-accent-ink: #92400e;
  --gl-positive: #15803d;
  --gl-positive-soft: #dcfce7;
  --gl-negative: #b91c1c;
  --gl-negative-soft: #fee2e2;
  --gl-checker-a: #e9e4da;
  --gl-checker-b: #ffffff;
  --gl-font-body: system-ui, sans-serif;
  --gl-font-mono: ui-monospace, "SF Mono", SFMono-Regular, Menlo, monospace;
  --gl-radius: 12px;
  --gl-radius-pill: 999px;
  --gl-gap: 8px;
  --gl-pad: 12px;
  --gl-pad-lg: 16px;
  --gl-size-headline: 32px;
  --gl-size-body: 16px;
  --gl-size-small: 13px;
}
[data-theme="dark"] {
  --gl-canvas: #16130e;
  --gl-surface: #201c15;
  --gl-surface-alt: #2a241b;
  --gl-border: #352e23;
  --gl-ink: #f5efe6;
  --gl-ink-2: #c8bfb0;
  --gl-ink-3: #938a7b;
  --gl-accent: #f59e0b;
  --gl-accent-hover: #fbbf24;
  --gl-accent-soft: #3a2c17;
  --gl-accent-ink: #fcd34d;
  --gl-positive: #4ade80;
  --gl-positive-soft: #1c3326;
  --gl-negative: #f87171;
  --gl-negative-soft: #3a1d1d;
  --gl-checker-a: #2a241b;
  --gl-checker-b: #201c15;
}
* { box-sizing: border-box; }
html { -webkit-text-size-adjust: 100%; }
body { margin: 0; background: var(--gl-canvas); color: var(--gl-ink);
  font-family: var(--gl-font-body); font-size: 15px; line-height: 1.55;
  transition: background 160ms ease, color 160ms ease; }
button { font: inherit; }
.gl-shell { max-width: 1400px; margin: 0 auto; padding: 32px 28px 48px; }
.gl-header { display: flex; flex-wrap: wrap; align-items: flex-start;
  justify-content: space-between; gap: 20px; padding-bottom: 20px;
  border-bottom: 1px solid var(--gl-border); }
.gl-title { margin: 0; font-size: 28px; line-height: 1.15;
  letter-spacing: -0.02em; font-weight: 700; }
.gl-sub { margin: 6px 0 0; color: var(--gl-ink-3); font-size: 13px; }
.gl-controls { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
.gl-pill { display: inline-flex; align-items: center; gap: 6px;
  font-family: var(--gl-font-mono); font-size: 12px; padding: 4px 10px;
  border-radius: 999px; border: 1px solid var(--gl-border);
  background: var(--gl-surface); color: var(--gl-ink-2); }
.gl-toggle { display: inline-flex; align-items: center; gap: 6px;
  font-size: 13px; padding: 6px 14px; border-radius: 999px;
  border: 1px solid var(--gl-border); background: var(--gl-surface);
  color: var(--gl-ink); cursor: pointer; }
.gl-toggle:hover { border-color: var(--gl-accent); color: var(--gl-accent-ink); }
.gl-main { padding-top: 28px; }
.gl-grid { display: grid; gap: 16px; align-items: start; }
.gl-grid-1 { grid-template-columns: minmax(0, 1fr); }
.gl-grid-2 { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.gl-grid-3 { grid-template-columns: repeat(3, minmax(0, 1fr)); }
.gl-grid-many { grid-template-columns: none; grid-auto-flow: column;
  grid-auto-columns: minmax(300px, 1fr); overflow-x: auto;
  padding-bottom: 8px; }
.gl-card { background: var(--gl-surface); border: 1px solid var(--gl-border);
  border-radius: 16px; padding: 18px; display: flex; flex-direction: column;
  gap: 16px; min-width: 0; }
.gl-card-head { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
.gl-card-title { display: flex; flex-wrap: wrap; align-items: center;
  gap: 8px; }
.gl-card-name { margin: 0; font-size: 20px; line-height: 1.2;
  letter-spacing: -0.01em; overflow-wrap: anywhere; }
.gl-slug { font-family: var(--gl-font-mono); font-size: 11px;
  background: var(--gl-surface-alt); border: 1px solid var(--gl-border);
  border-radius: 999px; padding: 2px 8px; color: var(--gl-ink-2); }
.gl-bound { font-family: var(--gl-font-mono); font-size: 10px;
  font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase;
  background: var(--gl-positive-soft); color: var(--gl-positive);
  border-radius: 999px; padding: 2px 8px; }
.gl-prov { margin: 0; font-size: 12px; color: var(--gl-ink-3);
  overflow-wrap: anywhere; }
.gl-meta { display: flex; flex-wrap: wrap; gap: 8px; font-family: var(--gl-font-mono);
  font-size: 10px; color: var(--gl-ink-3); }
.gl-strip { display: flex; border: 1px solid var(--gl-border);
  border-radius: 8px; overflow: hidden; }
.gl-strip-swatch { flex: 1 1 0; height: 32px; min-width: 0;
  background-color: var(--gl-checker-b);
  background-image: repeating-conic-gradient(var(--gl-checker-a) 0% 25%, var(--gl-checker-b) 0% 50%);
  background-size: 12px 12px; }
.gl-strip-fill { display: block; width: 100%; height: 100%; }
.gl-type { display: flex; flex-direction: column; gap: 4px; }
.gl-headline { font-family: var(--gv-font); font-weight: 700;
  line-height: 1; letter-spacing: -0.02em; color: var(--gv-ink); }
.gl-body { margin: 0; font-family: var(--gv-font); color: var(--gv-ink);
  line-height: 1.4; }
.gl-mono { font-family: var(--gv-mono); color: var(--gv-muted);
  font-variant-numeric: tabular-nums; }
.gl-mini { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px; }
.gl-mini-block { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
.gl-mini-title { font-family: var(--gl-font-mono); font-size: 10px;
  font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase;
  color: var(--gl-ink-3); }
.gl-radii { display: flex; align-items: center; gap: 8px; }
.gl-radius { width: 34px; height: 34px; background: var(--gl-accent-soft);
  border: 1px solid var(--gl-border); }
.gl-spacing { display: flex; flex-direction: column; gap: 4px; }
.gl-space { display: block; height: 6px; max-width: 100%;
  background: var(--gv-primary); border-radius: 4px; min-width: 2px; }
.gl-preview { background: var(--gv-surface); border: 1px solid var(--gv-border);
  border-radius: var(--gv-radius); padding: var(--gv-pad);
  display: flex; flex-direction: column; gap: var(--gv-gap); }
.gl-row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--gv-gap); }
.gl-btn { font-family: var(--gv-font); font-size: 12px; font-weight: 600;
  line-height: 1; border-radius: var(--gv-radius); padding: 8px 12px;
  border: 1px solid currentColor; cursor: pointer; }
.gl-btn-primary { background: var(--gv-primary); color: var(--gv-primary-ink);
  border-color: var(--gv-primary); }
.gl-btn-secondary { background: var(--gv-card); color: var(--gv-ink);
  border-color: var(--gv-border); }
.gl-badge { display: inline-flex; align-items: center; gap: 4px;
  font-family: var(--gv-mono); font-size: 11px; font-weight: 600;
  padding: 3px 8px; border-radius: 999px; background: var(--gv-surface);
  color: var(--gv-success); border: 1px solid var(--gv-border); }
.gl-input { font: inherit; font-size: 12px; padding: 8px 10px;
  border-radius: var(--gv-radius); border: 1px solid var(--gv-border);
  background: var(--gv-surface); color: var(--gv-ink); }
.gl-metric { background: var(--gv-card); border: 1px solid var(--gv-border);
  border-radius: var(--gv-radius); padding: var(--gv-pad);
  display: flex; flex-direction: column; gap: 2px; }
.gl-metric-label { font-size: 10px; letter-spacing: 0.06em;
  text-transform: uppercase; color: var(--gv-muted); }
.gl-metric-value { font-family: var(--gv-font); font-size: 22px;
  font-weight: 700; color: var(--gv-ink); font-variant-numeric: tabular-nums; }
.gl-cmd { display: flex; flex-wrap: wrap; align-items: center;
  justify-content: space-between; gap: 8px; padding: 10px 12px;
  border: 1px dashed var(--gl-border); border-radius: 10px;
  background: var(--gl-surface-alt); }
.gl-cmd code { font-family: var(--gl-font-mono); font-size: 12px;
  color: var(--gl-ink); overflow-wrap: anywhere; }
.gl-copy { border: 1px solid var(--gl-border); background: var(--gl-surface);
  color: var(--gl-ink-2); font-family: var(--gl-font-mono); font-size: 11px;
  border-radius: 999px; padding: 3px 10px; cursor: copy; }
.gl-copy:hover { border-color: var(--gl-accent); color: var(--gl-accent-ink); }
.gl-empty { margin: 0; font-size: 11px; color: var(--gl-ink-3); }
.gl-footer { margin-top: 28px; display: flex; flex-wrap: wrap;
  justify-content: space-between; gap: 12px; font-family: var(--gl-font-mono);
  font-size: 11px; color: var(--gl-ink-3); }
.gl-chrome-legend { margin-top: 40px; padding-top: 20px;
  border-top: 1px solid var(--gl-border); font-size: 12px;
  color: var(--gl-ink-3); }
.gl-chrome-legend h2 { font-size: 12px; font-weight: 700;
  letter-spacing: 0.09em; text-transform: uppercase; margin: 0 0 6px;
  color: var(--gl-ink-3); }
.gl-chrome-legend p { margin: 0 0 10px; max-width: 900px; }
.gl-legend-values { display: flex; flex-wrap: wrap; align-items: center;
  gap: 6px; }
.gl-legend-label { font-family: var(--gl-font-mono); font-size: 10px;
  font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase;
  color: var(--gl-accent-ink); }
.gl-legend-values code { font-family: var(--gl-font-mono); font-size: 10px;
  background: var(--gl-surface-alt); border: 1px solid var(--gl-border);
  padding: 1px 6px; border-radius: 4px; color: var(--gl-ink-2);
  overflow-wrap: anywhere; }
.gl-toast { position: fixed; right: 24px; bottom: 24px; background: var(--gl-ink);
  color: var(--gl-canvas); font-family: var(--gl-font-mono); font-size: 12px;
  padding: 8px 14px; border-radius: 999px; opacity: 0;
  pointer-events: none; transform: translateY(6px);
  transition: opacity 160ms ease, transform 160ms ease; z-index: 20;
  max-width: 420px; overflow-wrap: anywhere; }
.gl-toast.is-on { opacity: 1; transform: translateY(0); }
@media (max-width: 980px) {
  .gl-shell { padding: 20px 16px 32px; }
  .gl-grid-2, .gl-grid-3, .gl-grid-many { grid-template-columns: minmax(0, 1fr);
    grid-auto-flow: row; grid-auto-columns: auto; overflow-x: visible; }
}
"##;

const GALLERY_SCRIPT: &str = r#"
(function () {
  var root = document.documentElement;
  var button = document.getElementById('gl-theme-toggle');
  var toast = document.getElementById('gl-toast');
  var timer = null;
  button.addEventListener('click', function () {
    var next = root.getAttribute('data-theme') === 'dark' ? 'light' : 'dark';
    root.setAttribute('data-theme', next);
    root.classList.toggle('dark', next === 'dark');
    button.setAttribute('aria-pressed', next === 'dark' ? 'true' : 'false');
    button.textContent = next === 'dark' ? '☀ Light' : '☾ Dark';
  });
  function showToast(text) {
    toast.textContent = text;
    toast.classList.add('is-on');
    if (timer) { clearTimeout(timer); }
    timer = setTimeout(function () { toast.classList.remove('is-on'); }, 1400);
  }
  function fallbackCopy(text) {
    var area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    document.body.appendChild(area);
    area.select();
    var ok = false;
    try { ok = document.execCommand('copy'); } catch (error) { ok = false; }
    document.body.removeChild(area);
    showToast(ok ? 'copied ' + text : 'copy failed');
  }
  function copy(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(
        function () { showToast('copied ' + text); },
        function () { fallbackCopy(text); }
      );
    } else {
      fallbackCopy(text);
    }
  }
  document.addEventListener('click', function (event) {
    var target = event.target;
    if (!target || !target.closest) { return; }
    var el = target.closest('[data-copy]');
    if (!el) { return; }
    event.preventDefault();
    copy(el.getAttribute('data-copy'));
  });
})();
"#;

fn render_candidate(candidate: &GalleryCandidate<'_>) -> String {
    let slug = esc(candidate.slug);
    let key = scope_key(candidate.slug);
    let name = esc(candidate.name);
    let provenance = esc(candidate.provenance);
    let bound = if candidate.is_bound {
        "<span class=\"gl-bound\">bound</span>"
    } else {
        ""
    };
    let command = format!("loom use {}", candidate.slug);
    let command_attr = esc(&command);

    let dark_note = if candidate.token_doc.has_dark() {
        "<span>dark tokens</span>"
    } else {
        "<span>light-only</span>"
    };

    let mut html = String::new();
    let _ = write!(
        html,
        "<article class=\"gl-card\" data-candidate=\"{key}\"><div class=\"gl-card-head\"><div class=\"gl-card-title\"><h2 class=\"gl-card-name\">{name}</h2><code class=\"gl-slug\">{slug}</code>{bound}</div><p class=\"gl-prov\">{provenance}</p><div class=\"gl-meta\"><span>{} tokens</span>{dark_note}</div></div>",
        candidate.token_count
    );
    html.push_str(&render_palette_strip(candidate.token_doc));
    html.push_str(&render_type_specimen(candidate.token_doc));
    html.push_str(&render_radii_spacing(candidate.token_doc));
    html.push_str(&render_mini_components());
    let _ = write!(
        html,
        "<div class=\"gl-cmd\"><code>{}</code><button class=\"gl-copy\" type=\"button\" data-copy=\"{command_attr}\" title=\"Copy command\">copy</button></div></article>",
        esc(&command)
    );
    html
}

/// Render the side-by-side gallery page.
pub fn render_gallery(candidates: &[GalleryCandidate<'_>]) -> String {
    let (chrome_colors, chrome_lengths) = collect_chrome(&[GALLERY_CHROME_CSS]);
    let mut manifest = manifest_comment(&chrome_colors, &chrome_lengths, "gallery chrome");
    manifest.push_str(
        "/* candidate token declarations carry attached `gap: candidate token`\n   comments; their raw values are echoed in the visible gallery legend. */\n",
    );
    let mut legend = legend_values_html(&chrome_colors, &chrome_lengths, "gl-legend");
    let candidate_values = collect_candidate_values(candidates);
    if !candidate_values.is_empty() {
        legend.push_str("<span class=\"gl-legend-label\">candidate values</span>");
        for value in &candidate_values {
            let _ = write!(legend, "<code>{}</code>", esc(value));
        }
    }

    let mut scoped_css = String::new();
    for candidate in candidates {
        scoped_css.push_str(&render_scope_css(candidate));
    }
    let sanitized_scoped = sanitize_style_payload(&scoped_css);

    let grid_class = match candidates.len() {
        0 | 1 => "gl-grid-1",
        2 => "gl-grid-2",
        3 => "gl-grid-3",
        _ => "gl-grid-many",
    };

    let mut cards = String::new();
    for candidate in candidates {
        cards.push_str(&render_candidate(candidate));
    }

    let count = candidates.len();
    let mut html = String::with_capacity(24_000 + sanitized_scoped.len());
    html.push_str("<!doctype html>\n<html lang=\"en\" data-theme=\"light\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>loom gallery — candidate design systems</title>\n<style>\n");
    html.push_str(&manifest);
    html.push_str(GALLERY_CHROME_CSS);
    html.push('\n');
    html.push_str(&sanitized_scoped);
    html.push_str("</style>\n</head>\n<body>\n<div class=\"gl-shell\">\n<header class=\"gl-header\">\n<div><h1 class=\"gl-title\">loom gallery</h1>");
    let _ = write!(
        html,
        "<p class=\"gl-sub\">{} candidate{} side by side · pick with your eyes, then run <code>loom use &lt;slug&gt;</code>.</p></div>\n<div class=\"gl-controls\"><span class=\"gl-pill\">compare</span><button class=\"gl-toggle\" id=\"gl-theme-toggle\" type=\"button\" aria-pressed=\"false\">☾ Dark</button></div>\n</header>\n<main class=\"gl-main\"><div class=\"gl-grid {grid_class}\">",
        count,
        if count == 1 { "" } else { "s" }
    );
    if cards.is_empty() {
        html.push_str("<p class=\"gl-empty\">No candidates supplied.</p>");
    } else {
        html.push_str(&cards);
    }
    html.push_str("</div></main>\n<footer class=\"gl-footer\"><span>loom · gallery · scoped, side-by-side review</span><span>each column owns its own CSS variables</span></footer>\n");
    html.push_str("<footer class=\"gl-chrome-legend\"><h2>Gallery chrome legend</h2><p>Loom's own scaffold values are declared in the top-level <code>gap-manifest</code> and echoed here. Candidate token values are gap-declared on their own declarations and listed below, so the page stays checkable against any one candidate's tokens.</p><div class=\"gl-legend-values\">");
    html.push_str(&legend);
    html.push_str("</div></footer>\n</div>\n<div class=\"gl-toast\" id=\"gl-toast\" role=\"status\" aria-live=\"polite\"></div>\n");
    let _ = write!(
        html,
        "<script>{GALLERY_SCRIPT}</script>\n</body>\n</html>\n"
    );
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tokens::parse_tokens_css;

    const A_CSS: &str = ":root {\n  --color-primary: #a35555;\n  --color-bg: #f9f5f2;\n  --type-title: 32px;\n  --space-5: 8px;\n  --radius-card: 16px;\n}\n";
    const B_CSS: &str = ":root {\n  --color-primary: #635bff;\n  --color-bg: #ffffff;\n  --type-title: 36px;\n  --space-5: 10px;\n  --radius-card: 12px;\n}\n[data-theme=\"dark\"] {\n  --color-primary: #8b85ff;\n  --color-bg: #111119;\n}\n";
    const C_CSS: &str = ":root {\n  --color-accent-1: #16a34a;\n  --color-text: #1f2937;\n  --type-h1: 28px;\n  --space-4: 6px;\n  --radius-control: 8px;\n}\n";

    fn manifest(html: &str) -> (BTreeSet<String>, Vec<String>) {
        let start = html.find("gap-manifest:").expect("manifest");
        let end = html[start..].find("*/").expect("close") + start;
        let comment = &html[start..end];
        let colors: BTreeSet<String> = extract_colors(comment, false)
            .into_iter()
            .map(|(_, c)| c.hex_of())
            .collect();
        let mut lengths: Vec<f64> = extract_lengths(comment, PX_PER_EM)
            .into_iter()
            .map(|(_, px)| px)
            .collect();
        lengths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        (
            colors,
            lengths
                .into_iter()
                .map(crate::core::normalize::format_px)
                .collect(),
        )
    }

    fn legend(html: &str) -> (BTreeSet<String>, Vec<String>, &str) {
        let section = &html[html
            .find("<div class=\"gl-legend-values\">")
            .expect("legend")..];
        let colors: BTreeSet<String> = extract_colors(section, false)
            .into_iter()
            .map(|(_, c)| c.hex_of())
            .collect();
        let mut lengths: Vec<f64> = extract_lengths(section, PX_PER_EM)
            .into_iter()
            .map(|(_, px)| px)
            .collect();
        lengths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let lengths = lengths
            .into_iter()
            .map(crate::core::normalize::format_px)
            .collect();
        (colors, lengths, section)
    }

    #[test]
    fn renders_three_candidates_side_by_side_with_isolated_scopes() {
        let doc_a = parse_tokens_css(A_CSS);
        let doc_b = parse_tokens_css(B_CSS);
        let doc_c = parse_tokens_css(C_CSS);
        let a = GalleryCandidate {
            slug: "cand-a",
            name: "Candidate A",
            provenance: "extracted 2d ago · https://a.example",
            token_doc: &doc_a,
            token_count: 5,
            is_bound: false,
        };
        let b = GalleryCandidate {
            slug: "cand-b",
            name: "Candidate B",
            provenance: "extracted 5d ago · https://b.example",
            token_doc: &doc_b,
            token_count: 5,
            is_bound: true,
        };
        let c = GalleryCandidate {
            slug: "cand-c",
            name: "Candidate C",
            provenance: "imported from ~/.design-studio/c",
            token_doc: &doc_c,
            token_count: 5,
            is_bound: false,
        };
        let html = render_gallery(&[a, b, c]);

        assert!(html
            .contains("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"));
        assert!(html.contains("gl-grid-3"));
        assert!(html.contains("data-candidate=\"cand-a\""));
        assert!(html.contains("data-candidate=\"cand-b\""));
        assert!(html.contains("data-candidate=\"cand-c\""));

        assert!(html.contains("[data-candidate=\"cand-a\"] {"));
        assert!(html.contains("[data-candidate=\"cand-b\"] {"));
        assert!(html.contains("[data-candidate=\"cand-c\"] {"));
        assert!(html.contains("[data-theme=\"dark\"] [data-candidate=\"cand-b\"] {"));

        // Each scope carries its own token values.
        assert!(html.contains("--color-primary: #a35555"));
        assert!(html.contains("--color-primary: #635bff"));
        assert!(html.contains("--color-accent-1: #16a34a"));

        assert!(html.contains("loom use cand-a"));
        assert!(html.contains("loom use cand-b"));
        assert!(html.contains("loom use cand-c"));
        assert!(html.contains("data-copy=\"loom use cand-b\""));
        assert!(html.contains(">bound</span>"));

        // Self-contained.
        assert!(!html.contains("<link "));
        assert!(!html.contains(" src="));
        assert_eq!(html.matches("<script>").count(), 1);
    }

    #[test]
    fn gallery_isolates_each_candidate_under_its_own_selector() {
        let doc_a = parse_tokens_css(A_CSS);
        let doc_b = parse_tokens_css(B_CSS);
        let a = GalleryCandidate {
            slug: "a",
            name: "A",
            provenance: "",
            token_doc: &doc_a,
            token_count: 5,
            is_bound: false,
        };
        let b = GalleryCandidate {
            slug: "b",
            name: "B",
            provenance: "",
            token_doc: &doc_b,
            token_count: 5,
            is_bound: false,
        };
        let html = render_gallery(&[a, b]);

        let a_start = html.find("[data-candidate=\"a\"] {").unwrap();
        let b_start = html.find("[data-candidate=\"b\"] {").unwrap();
        let a_block = &html[a_start..b_start];
        assert!(a_block.contains("--color-primary: #a35555"));
        assert!(!a_block.contains("--color-primary: #635bff"));
        let b_block = &html[b_start..];
        assert!(b_block.contains("--color-primary: #635bff"));
        assert!(!b_block.contains("--color-primary: #a35555"));
    }

    #[test]
    fn gallery_escapes_hostile_candidate_text() {
        let doc = parse_tokens_css(A_CSS);
        let hostile = GalleryCandidate {
            slug: "\"><script>alert('slug')</script>",
            name: "<script>alert('name')</script>",
            provenance: "<img src=x onerror=alert(1)>",
            token_doc: &doc,
            token_count: 5,
            is_bound: false,
        };
        let html = render_gallery(&[hostile]);
        assert!(html.contains("&lt;script&gt;alert(&#39;name&#39;)&lt;/script&gt;"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(!html.contains("<script>alert('name')</script>"));
        assert!(!html.contains("<img src=x onerror=alert(1)>"));
        assert_eq!(html.matches("<script>").count(), 1);
    }

    #[test]
    fn gallery_manifest_values_are_in_visible_legend() {
        let doc = parse_tokens_css(A_CSS);
        let a = GalleryCandidate {
            slug: "a",
            name: "A",
            provenance: "",
            token_doc: &doc,
            token_count: 5,
            is_bound: false,
        };
        let html = render_gallery(&[a]);
        let (colors, lengths) = manifest(&html);
        let (legend_colors, legend_lengths, section) = legend(&html);

        for color in &colors {
            assert!(
                legend_colors.contains(color),
                "missing gallery color {color}"
            );
        }
        for length in &lengths {
            assert!(
                legend_lengths.contains(length),
                "missing gallery length {length}"
            );
        }
        // Candidate values are attached-gap declared and echoed too.
        assert!(section.contains("#a35555"));
        assert!(section.contains("32px"));
    }

    #[test]
    fn gallery_handles_many_candidates_with_horizontal_scroll() {
        let doc_a = parse_tokens_css(A_CSS);
        let doc_b = parse_tokens_css(B_CSS);
        let doc_c = parse_tokens_css(C_CSS);
        let a = GalleryCandidate {
            slug: "a",
            name: "A",
            provenance: "",
            token_doc: &doc_a,
            token_count: 5,
            is_bound: false,
        };
        let b = GalleryCandidate {
            slug: "b",
            name: "B",
            provenance: "",
            token_doc: &doc_b,
            token_count: 5,
            is_bound: false,
        };
        let c = GalleryCandidate {
            slug: "c",
            name: "C",
            provenance: "",
            token_doc: &doc_c,
            token_count: 5,
            is_bound: false,
        };
        let d = GalleryCandidate {
            slug: "d",
            name: "D",
            provenance: "",
            token_doc: &doc_a,
            token_count: 5,
            is_bound: false,
        };
        let html = render_gallery(&[a, b, c, d]);
        assert!(html.contains("gl-grid-many"));
        assert!(html.contains("grid-auto-columns: minmax(300px, 1fr)"));
        assert!(html.contains("overflow-x: auto"));
    }
}
