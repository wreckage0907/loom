//! Pure HTML generators for loom's browser surfaces.
//!
//! * [`render_style_guide`] — the full "visual truth" page (palette,
//!   typography, spacing/radii, elevation/motion, live components, Do/Don't
//!   strip, light/dark toggle).
//! * [`render_artboard`] — the artboard scaffold rendered from
//!   [`ARTBOARD_TEMPLATE`].
//!
//! Nothing in this module touches the filesystem, the clock, or the network.
//! Every byte of user-provided text is HTML-escaped, and the scaffold's own
//! literal chrome colors/lengths are collected into a top-level
//! `/* gap-manifest: ... */` comment *and* echoed in a visible legend so
//! `loom check style-guide.html` stays passable for any design system.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::core::components::ComponentSet;
use crate::core::css_lexer::lex_css;
use crate::core::normalize::{
    extract_colors, extract_lengths, parse_color_string, Rgba, PX_PER_EM,
};
use crate::core::tokens::{CssToken, TokenDocument};

/// A Do/Don't rule as it should appear in the browser.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleDisplay {
    pub id: String,
    pub text: String,
    /// `true` for deterministic rules (`enforce:` present), `false` for guidance.
    pub enforced: bool,
}

/// Everything the style-guide page needs.
pub struct StyleGuideInput<'a> {
    pub slug: &'a str,
    pub name: &'a str,
    pub description: Option<&'a str>,
    /// e.g. `extracted 2d ago · https://stripe.com` or
    /// `imported from ~/.design-studio/penny`.
    pub provenance: &'a str,
    /// The system's canonical `tokens.css` (embedded verbatim in `<style>`).
    pub tokens_css: &'a str,
    pub token_doc: &'a TokenDocument,
    pub check_pass: Option<bool>,
    pub do_rules: &'a [RuleDisplay],
    pub dont_rules: &'a [RuleDisplay],
    /// Extracted font weights as `(label, numeric weight)`, if known.
    pub font_weights: &'a [(String, usize)],
    /// The system's component recipes. When present (and non-empty) they
    /// replace the generic token-derived preview.
    pub components: Option<&'a ComponentSet>,
}

/// Escape text for HTML text nodes *and* quoted attributes.
pub(crate) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Keep an embedded CSS payload from closing the surrounding `<style>` element.
pub(crate) fn sanitize_style_payload(css: &str) -> String {
    let bytes = css.as_bytes();
    let lower = css.to_ascii_lowercase();
    let low = lower.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    while i < bytes.len() {
        if low[i..].starts_with(b"</style") {
            out.push_str("<\\/style");
            i += b"</style".len();
        } else {
            let Some(ch) = css[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Custom-property names that are safe to interpolate into `var(...)`.
pub(crate) fn is_safe_var_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("--") else {
        return false;
    };
    !rest.is_empty()
        && rest.len() <= 120
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn css_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push(' '),
            _ => out.push(ch),
        }
    }
    out
}

/// Collect every literal chrome color/length in a set of CSS snippets.
pub(crate) fn collect_chrome(parts: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut colors: BTreeSet<String> = BTreeSet::new();
    let mut lengths: Vec<f64> = Vec::new();
    for part in parts {
        for (_, color) in extract_colors(part, false) {
            colors.insert(color.hex_of());
        }
        for (_, px) in extract_lengths(part, PX_PER_EM) {
            lengths.push(px);
        }
    }
    lengths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    lengths.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    (
        colors.into_iter().collect(),
        lengths
            .into_iter()
            .map(crate::core::normalize::format_px)
            .collect(),
    )
}

/// Px lengths inside `@media` / `@container` conditions of a CSS text.
///
/// Generated pages inline the system's `tokens.css` verbatim, and the gate
/// checks condition lengths even there, so a breakpoint only a token file
/// defines must be gap-declared in the manifest like chrome literals.
fn condition_length_literals(css: &str) -> Vec<String> {
    let mut literals = Vec::new();
    for condition in &lex_css(css).conditions {
        for (literal, _) in extract_lengths(&condition.condition, PX_PER_EM) {
            literals.push(literal);
        }
    }
    literals
}

/// Add a CSS text's condition lengths to formatted chrome lengths.
///
/// Lengths stay as written (`40em`, not converted to px): the gate reads the
/// manifest back with the system's own `root_em_px`, so conversion must not
/// happen here at the default size.
fn merge_condition_lengths(mut lengths: Vec<String>, css: &str) -> Vec<String> {
    for literal in condition_length_literals(css) {
        if !lengths.contains(&literal) {
            lengths.push(literal);
        }
    }
    lengths
}

pub(crate) fn manifest_comment(colors: &[String], lengths: &[String], label: &str) -> String {
    format!(
        "/* gap-manifest: {label} - review-surface chrome, declared literally so\n   every value here is gap-approved and echoed in the visible legend below.\n   colors {colors}\n   lengths {lengths} */\n",
        colors = if colors.is_empty() {
            "none".to_string()
        } else {
            colors.join(" ")
        },
        lengths = if lengths.is_empty() {
            "none".to_string()
        } else {
            lengths.join(" ")
        },
    )
}

pub(crate) fn legend_values_html(colors: &[String], lengths: &[String], class: &str) -> String {
    let mut html = String::new();
    html.push_str("<span class=\"");
    html.push_str(class);
    html.push_str("-label\">colors</span>");
    for color in colors {
        let _ = write!(html, "<code>{}</code> ", esc(color));
    }
    let _ = write!(html, "<span class=\"{class}-label\">lengths</span>");
    for length in lengths {
        let _ = write!(html, "<code>{}</code> ", esc(length));
    }
    html
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PaletteGroup {
    Brand,
    Semantic,
    Neutral,
    Alpha,
}

impl PaletteGroup {
    fn title(self) -> &'static str {
        match self {
            Self::Brand => "Brand & accent",
            Self::Semantic => "Semantic & status",
            Self::Neutral => "Neutrals",
            Self::Alpha => "Alpha & translucent",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Brand => "the colors that carry identity",
            Self::Semantic => "state, feedback, and status roles",
            Self::Neutral => "ink, surfaces, and quiet structure",
            Self::Alpha => "rendered over a checkerboard so alpha is visible",
        }
    }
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
        "notice",
    ]
    .iter()
    .any(|needle| n.contains(needle))
}

fn classify_color(name: &str, color: &Rgba) -> PaletteGroup {
    if color.a < 0.999 {
        PaletteGroup::Alpha
    } else if is_state_name(name) {
        PaletteGroup::Semantic
    } else if color.chroma() >= 10.0 {
        PaletteGroup::Brand
    } else {
        PaletteGroup::Neutral
    }
}

fn unique_light_tokens(doc: &TokenDocument) -> Vec<&CssToken> {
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

fn render_swatch(token: &CssToken, color: &Rgba) -> String {
    let name = esc(&token.name);
    let raw = esc(&token.value);
    let hex = color.hex_of();
    let luminance = color.luminance();
    let usage = parse_usage(token.comment.as_deref());

    let mut meta = String::new();
    if (color.a - 1.0).abs() > 1e-9 {
        let _ = write!(meta, "<span>alpha {:.0}%</span>", color.a * 100.0);
    }
    if !token.value.trim().eq_ignore_ascii_case(&hex) {
        let _ = write!(meta, "<span>hex {}</span>", esc(&hex));
    }
    if let Some(n) = usage {
        let _ = write!(meta, "<span class=\"sg-usage\">{} uses</span>", n);
    }

    let comment = token
        .comment
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty() && !comment_is_only_usage(text, usage))
        .map(|text| format!("<p class=\"sg-comment\">{}</p>", esc(text)))
        .unwrap_or_default();

    format!(
        "<article class=\"sg-swatch\">\
<div class=\"sg-chip\"><span class=\"sg-chip-fill\" style=\"background: var({name})\"></span></div>\
<div class=\"sg-swatch-body\">\
<button class=\"sg-copy\" type=\"button\" data-copy=\"{name}\" title=\"Copy token name\"><code>{name}</code></button>\
<div class=\"sg-value\"><button class=\"sg-copy sg-copy-value\" type=\"button\" data-copy=\"{raw}\" title=\"Copy raw value\">{raw}</button>{meta}</div>\
<div class=\"sg-lum\">L {luminance:.2}</div>\
{comment}\
</div></article>",
        luminance = luminance
    )
}

fn render_palette_section(doc: &TokenDocument) -> String {
    let mut groups: Vec<(PaletteGroup, Vec<(&CssToken, Rgba)>)> = vec![
        (PaletteGroup::Brand, Vec::new()),
        (PaletteGroup::Semantic, Vec::new()),
        (PaletteGroup::Neutral, Vec::new()),
        (PaletteGroup::Alpha, Vec::new()),
    ];

    for token in unique_light_tokens(doc) {
        if !is_safe_var_name(&token.name) {
            continue;
        }
        let Some(color) = parse_color_string(&token.value) else {
            continue;
        };
        let group = classify_color(&token.name, &color);
        if let Some(slot) = groups.iter_mut().find(|(kind, _)| *kind == group) {
            slot.1.push((token, color));
        }
    }

    let count: usize = groups.iter().map(|(_, entries)| entries.len()).sum();
    let mut html = String::new();
    let _ = write!(
        html,
        "<span class=\"sg-section-note\">{} color tokens · any prefix · alpha on a checkerboard</span>",
        count
    );

    if count == 0 {
        html.push_str("<p class=\"sg-empty\">No color tokens were parsed from this system.</p>");
        return html;
    }

    for (group, entries) in &groups {
        if entries.is_empty() {
            continue;
        }
        let _ = write!(
            html,
            "<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">{}</h3><span class=\"sg-group-note\">{}</span></div><div class=\"sg-grid\">",
            group.title(),
            group.note()
        );
        for (token, color) in entries {
            html.push_str(&render_swatch(token, color));
        }
        html.push_str("</div></div>");
    }

    html
}

fn is_weight_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    name.contains("weight")
        || (name.starts_with("--font") && token.value.trim().parse::<u16>().is_ok())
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

fn weight_label(weight: u16) -> &'static str {
    match weight {
        100 => "Thin",
        200 => "ExtraLight",
        300 => "Light",
        400 => "Regular",
        500 => "Medium",
        600 => "SemiBold",
        700 => "Bold",
        800 => "ExtraBold",
        900 => "Black",
        _ => "Weight",
    }
}

fn collected_weights(doc: &TokenDocument, extra: &[(String, usize)]) -> Vec<u16> {
    let mut weights: Vec<u16> = Vec::new();
    for (_, weight) in extra {
        if (100..=900).contains(weight) {
            weights.push(*weight as u16);
        }
    }
    for token in &doc.light {
        let name = token.name.to_ascii_lowercase();
        if is_weight_token(token) {
            if let Ok(value) = token.value.trim().parse::<u16>() {
                if (100..=900).contains(&value) && value % 100 == 0 {
                    weights.push(value);
                }
            }
        }
        if let Some(comment) = &token.comment {
            if name.starts_with("--type") || name.contains("type") {
                weights.extend(weight_mentions(comment));
            }
        }
    }
    weights.sort_unstable();
    weights.dedup();
    if weights.is_empty() {
        weights.extend([400, 700]);
    }
    weights
}

fn weight_mentions(comment: &str) -> Vec<u16> {
    let mut out = Vec::new();
    let bytes: Vec<char> = comment.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let start_ok = i == 0
                || !(bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == '.'
                    || bytes[i - 1] == '-');
            let end_ok = j >= bytes.len() || !(bytes[j].is_ascii_alphanumeric() || bytes[j] == '.');
            if start_ok && end_ok {
                let text: String = bytes[i..j].iter().collect();
                if let Ok(value) = text.parse::<u16>() {
                    if (100..=900).contains(&value) && value % 100 == 0 {
                        out.push(value);
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn scale_label(index: usize, total: usize) -> &'static str {
    if total == 1 {
        return "Body";
    }
    match index {
        0 => "Display",
        1 => "Heading",
        2 => "Subhead",
        3 => "Body",
        4 => "Small",
        5 => "Caption",
        _ => "Fine print",
    }
}

fn fallback_size_class(px: u32) -> &'static str {
    match px {
        40 => "sg-fs-40",
        32 => "sg-fs-32",
        24 => "sg-fs-24",
        20 => "sg-fs-20",
        16 => "sg-fs-16",
        14 => "sg-fs-14",
        13 => "sg-fs-13",
        12 => "sg-fs-12",
        _ => "sg-fs-16",
    }
}

struct ScaleRow {
    label: &'static str,
    name: Option<String>,
    value: String,
    px: f64,
}

fn type_scale(doc: &TokenDocument) -> Vec<ScaleRow> {
    let mut rows: Vec<ScaleRow> = Vec::new();
    let mut seen: BTreeSet<i64> = BTreeSet::new();
    for token in unique_light_tokens(doc) {
        if !is_size_token(token) || !is_safe_var_name(&token.name) {
            continue;
        }
        let Some((_, px)) = extract_lengths(&token.value, PX_PER_EM).into_iter().next() else {
            continue;
        };
        let key = (px * 100.0).round() as i64;
        if !seen.insert(key) {
            continue;
        }
        rows.push(ScaleRow {
            label: "Body",
            name: Some(token.name.clone()),
            value: token.value.clone(),
            px,
        });
    }

    rows.sort_by(|a, b| b.px.partial_cmp(&a.px).unwrap_or(std::cmp::Ordering::Equal));
    rows.truncate(12);

    if rows.is_empty() {
        for (label, px) in [
            ("Display", 40.0),
            ("Title", 32.0),
            ("Heading", 24.0),
            ("Subhead", 20.0),
            ("Body", 16.0),
            ("Small", 14.0),
            ("Caption", 12.0),
        ] {
            rows.push(ScaleRow {
                label,
                name: None,
                value: format!("{px:.0}px"),
                px,
            });
        }
    }

    let total = rows.len();
    for (index, row) in rows.iter_mut().enumerate() {
        row.label = scale_label(index, total);
    }
    rows
}

fn render_typography_section(input: &StyleGuideInput<'_>) -> String {
    let doc = input.token_doc;
    let families: Vec<&CssToken> = unique_light_tokens(doc)
        .into_iter()
        .filter(|token| is_family_token(token) && is_safe_var_name(&token.name))
        .collect();
    let weights = collected_weights(doc, input.font_weights);
    let scale = type_scale(doc);

    let mono_size = unique_light_tokens(doc)
        .into_iter()
        .find(|token| {
            let name = token.name.to_ascii_lowercase();
            (name.contains("mono") || name.contains("code"))
                && is_size_token(token)
                && is_safe_var_name(&token.name)
        })
        .cloned();

    let mut html = String::new();
    html.push_str("<span class=\"sg-section-note\">real sizes · extracted weights rendered</span>");

    if families.is_empty() {
        let _ = write!(
            html,
            "<div class=\"sg-family-list\"><div class=\"sg-family-row\"><div class=\"sg-type-meta\"><code>system default</code><span>no font-family token declared</span></div><div class=\"sg-family-sample\" style=\"font-family: var(--sg-font-body)\">The quick brown fox jumps over the lazy dog</div></div></div>"
        );
    } else {
        html.push_str("<div class=\"sg-family-list\">");
        for token in &families {
            let name = esc(&token.name);
            let _ = write!(
                html,
                "<div class=\"sg-family-row\"><div class=\"sg-type-meta\"><code>{name}</code><span>{}</span></div><div class=\"sg-family-sample\" style=\"font-family: var({name})\">The quick brown fox jumps over the lazy dog</div></div>",
                esc(&token.value)
            );
        }
        html.push_str("</div>");
    }

    html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Weights</h3><span class=\"sg-group-note\">rendered at 22px</span></div><div class=\"sg-weight-list\">");
    for weight in &weights {
        let _ = write!(
            html,
            "<div class=\"sg-weight-row\"><div class=\"sg-type-meta\"><code>{weight}</code><span>{}</span></div><div class=\"sg-weight-sample\" style=\"font-weight: {weight}\">The quick brown fox jumps over the lazy dog</div></div>",
            weight_label(*weight)
        );
    }
    html.push_str("</div></div>");

    html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Scale</h3><span class=\"sg-group-note\">each row is the system's own token size</span></div><div class=\"sg-type-list\">");
    for row in &scale {
        let meta = match &row.name {
            Some(name) => format!("<code>{}</code><span>{}</span>", esc(name), esc(&row.value)),
            None => format!("<span>{}</span><span>{}</span>", row.label, esc(&row.value)),
        };
        let style = match &row.name {
            Some(name) => format!(" style=\"font-size: var({})\"", css_attr(name)),
            None => String::new(),
        };
        let class = match &row.name {
            Some(_) => "sg-type-sample".to_string(),
            None => format!(
                "sg-type-sample {}",
                fallback_size_class(row.px.round() as u32)
            ),
        };
        let _ = write!(
            html,
            "<div class=\"sg-type-row\"><div class=\"sg-type-meta\"><span class=\"sg-role\">{}</span>{meta}</div><div class=\"{class}\"{style}>The quick brown fox jumps over the lazy dog</div></div>",
            row.label
        );
    }
    html.push_str("</div></div>");

    let mono_meta = match &mono_size {
        Some(token) => format!(
            "<code>{}</code><span>{}</span>",
            esc(&token.name),
            esc(&token.value)
        ),
        None => "<span>Mono</span><span>13px fallback</span>".to_string(),
    };
    let mono_style = match &mono_size {
        Some(token) => format!(" style=\"font-size: var({})\"", css_attr(&token.name)),
        None => String::new(),
    };
    let mono_class = match &mono_size {
        Some(_) => "sg-type-sample sg-mono",
        None => "sg-type-sample sg-mono sg-fs-13",
    };
    let _ = write!(
        html,
        "<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Mono</h3><span class=\"sg-group-note\">figures &amp; code</span></div><div class=\"sg-type-row\"><div class=\"sg-type-meta\"><span class=\"sg-role\">Mono</span>{mono_meta}</div><div class=\"{mono_class}\"{mono_style}>const total = 12480.55; // tabular</div></div></div>"
    );

    html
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

fn is_shadow_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    name.starts_with("--elevation") || name.starts_with("--shadow") || name.contains("shadow")
}

fn is_motion_token(token: &CssToken) -> bool {
    let name = token.name.to_ascii_lowercase();
    name.starts_with("--motion")
        || name.starts_with("--duration")
        || name.starts_with("--ease")
        || name.starts_with("--transition")
        || name.contains("duration")
        || name.contains("motion")
        || name.contains("ease")
}

fn render_spacing_radii_section(doc: &TokenDocument) -> String {
    let spacing: Vec<&CssToken> = unique_light_tokens(doc)
        .into_iter()
        .filter(|token| is_spacing_token(token) && is_safe_var_name(&token.name))
        .collect();
    let radii: Vec<&CssToken> = unique_light_tokens(doc)
        .into_iter()
        .filter(|token| is_radius_token(token) && is_safe_var_name(&token.name))
        .collect();

    let mut html = String::new();
    html.push_str("<span class=\"sg-section-note\">proportional bars · real corner shapes</span>");

    html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Spacing</h3><span class=\"sg-group-note\">one bar per token</span></div>");
    if spacing.is_empty() {
        html.push_str("<p class=\"sg-empty\">No spacing tokens declared.</p>");
    } else {
        html.push_str("<div class=\"sg-bars\">");
        for token in &spacing {
            let name = esc(&token.name);
            let _ = write!(
                html,
                "<div class=\"sg-bar-row\"><div class=\"sg-bar-label\">{name}</div><div class=\"sg-bar-track\"><div class=\"sg-bar-fill\" style=\"width: var({})\"></div></div><div class=\"sg-bar-value\">{}</div></div>",
                css_attr(&token.name),
                esc(&token.value)
            );
        }
        html.push_str("</div>");
    }
    html.push_str("</div>");

    html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Radii</h3><span class=\"sg-group-note\">the system's own corner tokens</span></div>");
    if radii.is_empty() {
        html.push_str("<p class=\"sg-empty\">No radius tokens declared.</p>");
    } else {
        html.push_str("<div class=\"sg-radii\">");
        for token in &radii {
            let _ = write!(
                html,
                "<div class=\"sg-radius-box\"><div class=\"sg-radius-shape\" style=\"border-radius: var({})\"></div><div class=\"sg-radius-meta\"><code>{}</code><span>{}</span></div></div>",
                css_attr(&token.name),
                esc(&token.name),
                esc(&token.value)
            );
        }
        html.push_str("</div>");
    }
    html.push_str("</div>");
    html
}

fn render_elevation_motion_section(doc: &TokenDocument) -> String {
    let shadows: Vec<&CssToken> = unique_light_tokens(doc)
        .into_iter()
        .filter(|token| is_shadow_token(token) && is_safe_var_name(&token.name))
        .collect();
    let motions: Vec<&CssToken> = unique_light_tokens(doc)
        .into_iter()
        .filter(|token| is_motion_token(token) && is_safe_var_name(&token.name))
        .collect();

    if shadows.is_empty() && motions.is_empty() {
        return String::new();
    }

    let mut html = String::new();
    html.push_str("<span class=\"sg-section-note\">shadows rendered · motion tokens listed</span>");

    if !shadows.is_empty() {
        html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Elevation</h3><span class=\"sg-group-note\">each box uses the token shadow</span></div><div class=\"sg-shadows\">");
        for token in &shadows {
            let _ = write!(
                html,
                "<div class=\"sg-shadow-box\"><div class=\"sg-shadow-demo\" style=\"box-shadow: var({})\"></div><div class=\"sg-shadow-meta\"><code>{}</code><br>{}</div></div>",
                css_attr(&token.name),
                esc(&token.name),
                esc(&token.value)
            );
        }
        html.push_str("</div></div>");
    }

    if !motions.is_empty() {
        html.push_str("<div class=\"sg-group\"><div class=\"sg-group-head\"><h3 class=\"sg-subtitle\">Motion</h3><span class=\"sg-group-note\">duration &amp; easing tokens</span></div><div class=\"sg-chips\">");
        for token in &motions {
            let _ = write!(
                html,
                "<span class=\"sg-chip-meta\"><code>{}</code> {}</span>",
                esc(&token.name),
                esc(&token.value)
            );
        }
        html.push_str("</div></div>");
    }

    html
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

fn pick_family(doc: &TokenDocument) -> String {
    let families: Vec<&CssToken> = unique_light_tokens(doc)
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
    "var(--sg-font-body-fallback)".to_string()
}

fn pick_mono_family(doc: &TokenDocument) -> String {
    let families: Vec<&CssToken> = unique_light_tokens(doc)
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
    "var(--sg-font-mono-fallback)".to_string()
}

fn render_component_vars(doc: &TokenDocument) -> String {
    let family = pick_family(doc);
    let mono = pick_mono_family(doc);
    let mut css = format!(":root {{\n  --sg-font-body: {family};\n  --sg-font-mono: {mono};\n}}\n");
    css.push_str(".sg-preview {\n");
    let _ = writeln!(
        css,
        "  --pv-primary: {};",
        pick_var(
            doc,
            &[
                "--color-primary",
                "--color-accent-1",
                "--color-accent",
                "--color-brand",
                "--color-link"
            ],
            "--sg-accent"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-primary-ink: {};",
        pick_var(
            doc,
            &[
                "--color-on-primary",
                "--color-bg",
                "--color-white",
                "--color-surface"
            ],
            "--sg-surface"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-surface: {};",
        pick_var(
            doc,
            &[
                "--color-bg",
                "--color-surface",
                "--surface-subtle",
                "--surface-base"
            ],
            "--sg-surface"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-card: {};",
        pick_var(
            doc,
            &[
                "--color-card",
                "--color-surface",
                "--surface-subtle",
                "--surface-card"
            ],
            "--sg-surface-alt"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-ink: {};",
        pick_var(
            doc,
            &[
                "--color-text",
                "--ink-primary",
                "--color-black",
                "--color-foreground"
            ],
            "--sg-ink"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-muted: {};",
        pick_var(
            doc,
            &[
                "--color-muted-text",
                "--color-neutral-icon",
                "--color-text-secondary",
                "--ink-secondary"
            ],
            "--sg-ink-3"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-border: {};",
        pick_var(
            doc,
            &[
                "--color-neutral-border",
                "--color-divider",
                "--color-border",
                "--border-default"
            ],
            "--sg-border"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-success: {};",
        pick_var(
            doc,
            &["--color-positive", "--color-success", "--color-correct-bg"],
            "--sg-positive"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-danger: {};",
        pick_var(
            doc,
            &[
                "--color-want",
                "--color-negative",
                "--color-error",
                "--color-wrong-bg"
            ],
            "--sg-negative"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-warning: {};",
        pick_var(
            doc,
            &["--color-warning", "--color-caution"],
            "--sg-accent-hover"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-radius: {};",
        pick_var(
            doc,
            &["--radius-control", "--radius-card", "--radius-bar"],
            "--sg-radius"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-radius-pill: {};",
        pick_var(
            doc,
            &["--radius-pill", "--radius-pill-lg", "--radius-full"],
            "--sg-radius-pill"
        )
    );
    let _ = writeln!(
        css,
        "  --pv-gap: {};",
        pick_var(doc, &["--space-5", "--space-4", "--space-2"], "--sg-gap")
    );
    let _ = writeln!(
        css,
        "  --pv-pad: {};",
        pick_var(doc, &["--space-7", "--space-6", "--space-5"], "--sg-pad")
    );
    let _ = writeln!(
        css,
        "  --pv-pad-lg: {};",
        pick_var(
            doc,
            &["--space-10", "--space-9", "--space-8"],
            "--sg-pad-lg"
        )
    );
    let _ = writeln!(css, "  --pv-font: {family};");
    let _ = writeln!(css, "  --pv-mono: {mono};");
    css.push_str("}\n");
    css
}

fn render_components_section() -> String {
    r#"<span class="sg-section-note">rendered strictly from the system's resolved CSS variables</span>
<div class="sg-preview">
  <div class="pv-row">
    <button class="pv-btn pv-btn-primary" type="button">Primary action</button>
    <button class="pv-btn pv-btn-secondary" type="button">Secondary</button>
    <button class="pv-btn pv-btn-ghost" type="button">Ghost</button>
  </div>
  <div class="pv-row">
    <span class="pv-badge pv-badge-success">+ 2.4%</span>
    <span class="pv-badge pv-badge-danger">− 1.1%</span>
    <span class="pv-badge pv-badge-warning">Pending</span>
  </div>
  <label class="pv-label">Label / email
    <input class="pv-input" type="email" placeholder="you@example.com" value="">
  </label>
  <div class="pv-card">
    <div class="pv-card-label">Total balance</div>
    <div class="pv-card-value">$12,480.55</div>
    <div class="pv-card-meta">+ $320.10 this month</div>
  </div>
</div>"#
        .to_string()
}

/// The system's own component recipes: index, then one card per recipe with
/// its rule, facts, frozen specimen and notes. Specimen HTML is the system's
/// own file, inserted as-is (it is the thing being shown).
fn render_recipes_section(set: &ComponentSet) -> String {
    let mut html = String::new();
    let source = set
        .manifest
        .source
        .as_ref()
        .map(|s| {
            let mut parts = Vec::new();
            if let Some(p) = &s.package {
                parts.push(p.clone());
            }
            if let Some(r) = &s.git_ref {
                parts.push(format!("@ {r}"));
            }
            parts.join(" ")
        })
        .filter(|s| !s.is_empty())
        .map(|s| format!(" · from {}", esc(&s)))
        .unwrap_or_default();
    let _ = write!(
        html,
        "<span class=\"sg-section-note\">{} recipes{source} · reuse, don't rebuild</span>\n<nav class=\"sg-comp-index\" aria-label=\"Recipes\">",
        set.components.len()
    );
    for component in &set.components {
        let name = esc(&component.spec.name);
        let _ = write!(
            html,
            "<a href=\"#component-{name}\">{}</a>",
            esc(&component.spec.title)
        );
    }
    html.push_str("</nav>\n");

    for component in &set.components {
        let spec = &component.spec;
        let name = esc(&spec.name);
        let _ = write!(
            html,
            "<article class=\"sg-comp\" id=\"component-{name}\" tabindex=\"-1\"><div class=\"sg-comp-head\"><h3 class=\"sg-comp-title\">{}</h3>",
            esc(&spec.title)
        );
        if let Some(root) = &spec.root {
            let _ = write!(html, "<code class=\"sg-comp-root\">.{}</code>", esc(root));
        }
        let _ = write!(
            html,
            "</div><p class=\"sg-comp-summary\">{}</p>",
            esc(&spec.summary)
        );

        let mut facts = String::new();
        let mut fact = |label: &str, value: &str| {
            if !value.is_empty() {
                let _ = write!(facts, "<dt>{label}</dt><dd>{}</dd>", esc(value));
            }
        };
        fact("variants", &spec.variants.join(", "));
        fact("sizes", &spec.sizes.join(", "));
        fact("states", &spec.states.join(", "));
        fact("app code", spec.code.as_deref().unwrap_or(""));
        fact("import", spec.import.as_deref().unwrap_or(""));
        fact("source", spec.source.as_deref().unwrap_or(""));
        fact("recipe", &format!("loom component {}", spec.name));
        let _ = write!(html, "<dl class=\"sg-comp-facts\">{facts}</dl>");

        let _ = write!(
            html,
            "<div class=\"sg-specimen\">\n{}\n</div>",
            component.html.trim()
        );
        if !spec.notes.is_empty() {
            html.push_str("<ul class=\"sg-comp-notes\">");
            for note in &spec.notes {
                let _ = write!(html, "<li>{}</li>", esc(note));
            }
            html.push_str("</ul>");
        }
        html.push_str("</article>\n");
    }
    html
}

/// Recipe CSS plus the optional specimen canvas (a token, never a literal).
fn recipes_css(set: &ComponentSet) -> String {
    // The document root is outside @scope. Put recipe aliases on each specimen instead.
    let mut bundle = set.bundle_css();
    for span in lex_css(&bundle).root_selectors.iter().rev() {
        bundle.replace_range(span.start..span.end, ":scope");
    }
    let mut css = format!(
        "@scope (.sg-specimen) {{\n{}\n}}\n",
        sanitize_style_payload(&bundle)
    );
    if let Some(canvas) = set
        .manifest
        .canvas
        .as_deref()
        .filter(|c| is_safe_var_name(c))
    {
        let _ = writeln!(css, ".sg-specimen {{ background: var({canvas}); }}");
    }
    css
}

fn render_rule_card(title: &str, modifier: &str, rules: &[RuleDisplay], empty: &str) -> String {
    let mut html = String::new();
    let _ = write!(
        html,
        "<div class=\"sg-rule-card sg-rule-{modifier}\"><h3 class=\"sg-rule-title\">{title}</h3>"
    );
    if rules.is_empty() {
        let _ = write!(html, "<p class=\"sg-rule-empty\">{}</p>", esc(empty));
    } else {
        html.push_str("<ul class=\"sg-rule-list\">");
        for rule in rules {
            let badge = if rule.enforced {
                "<span class=\"sg-badge sg-badge-enforced\">enforced</span>"
            } else {
                "<span class=\"sg-badge sg-badge-guidance\">guidance</span>"
            };
            let _ = write!(
                html,
                "<li class=\"sg-rule\"><p class=\"sg-rule-text\">{}</p><div class=\"sg-rule-meta\">{badge}<code>{}</code></div></li>",
                esc(&rule.text),
                esc(&rule.id)
            );
        }
        html.push_str("</ul>");
    }
    html.push_str("</div>");
    html
}

fn render_rules_section(do_rules: &[RuleDisplay], dont_rules: &[RuleDisplay]) -> String {
    format!(
        "<span class=\"sg-section-note\">merged from builtin → global → system YAML</span><div class=\"sg-rules\">{}{}</div>",
        render_rule_card("Do", "do", do_rules, "No Do rules declared."),
        render_rule_card("Don't", "dont", dont_rules, "No Don't rules declared.")
    )
}

const STYLEGUIDE_CHROME_CSS: &str = r##"
/* ---- loom style-guide chrome (review surface, not the system) ---- */
:root {
  --sg-canvas: #fcfcfb;
  --sg-surface: #ffffff;
  --sg-surface-alt: #efefed;
  --sg-border: #dededb;
  --sg-ink: #202120;
  --sg-ink-2: #484946;
  --sg-ink-3: #646560;
  --sg-accent: #d97706;
  --sg-accent-hover: #b45309;
  --sg-accent-soft: #fef3c7;
  --sg-accent-ink: #92400e;
  --sg-positive: #15803d;
  --sg-positive-soft: #dcfce7;
  --sg-negative: #b91c1c;
  --sg-negative-soft: #fee2e2;
  --sg-checker-a: #e9e4da;
  --sg-checker-b: #ffffff;
  --sg-font-body-fallback: system-ui, sans-serif;
  --sg-font-mono-fallback: ui-monospace, "SF Mono", SFMono-Regular, Menlo, monospace;
  --sg-radius: 12px;
  --sg-radius-pill: 999px;
  --sg-gap: 8px;
  --sg-pad: 12px;
  --sg-pad-lg: 16px;
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --sg-canvas: #151515;
  --sg-surface: #1b1b1b;
  --sg-surface-alt: #2c2c2c;
  --sg-border: #363636;
  --sg-ink: #f3f3f2;
  --sg-ink-2: #cececb;
  --sg-ink-3: #a8a8a4;
  --sg-accent: #f59e0b;
  --sg-accent-hover: #fbbf24;
  --sg-accent-soft: #3a2c17;
  --sg-accent-ink: #fcd34d;
  --sg-positive: #4ade80;
  --sg-positive-soft: #1c3326;
  --sg-negative: #f87171;
  --sg-negative-soft: #3a1d1d;
  --sg-checker-a: #2c2c2c;
  --sg-checker-b: #1b1b1b;
}
* { box-sizing: border-box; }
html { -webkit-text-size-adjust: 100%; }
body { margin: 0; background: var(--sg-canvas); color: var(--sg-ink);
  font-family: var(--sg-font-body-fallback); font-size: 15px; line-height: 1.55; }
.sg-shell { display: grid; grid-template-columns: 256px minmax(0, 1fr);
  grid-template-rows: auto minmax(0, 1fr); height: 100vh; height: 100dvh; }
.sg-shell :focus-visible { outline: 2px solid var(--sg-accent-hover); outline-offset: 2px; }
.sg-header, .sg-nav { background: var(--sg-surface); }
.sg-header { grid-column: 1 / -1; display: flex; align-items: center;
  gap: 12px; padding: 12px 20px; border-bottom: 1px solid var(--sg-border); }
.sg-brand { font-size: 21px; font-weight: 700; letter-spacing: -0.05em;
  padding-right: 16px; border-right: 1px solid var(--sg-border); }
.sg-name { margin: 0; font-size: 16px; font-weight: 600; overflow: hidden;
  white-space: nowrap; text-overflow: ellipsis; }
.sg-slug { font-size: 12px; color: var(--sg-ink-3); overflow-wrap: anywhere; }
.sg-nav { padding: 20px 12px; border-right: 1px solid var(--sg-border); overflow: auto; }
.sg-nav svg, .sg-source svg { width: 18px; height: 18px; flex: none; fill: none;
  stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; }
.sg-links a, .sg-search, #sg-picker { align-items: center; gap: 10px;
  padding: 10px 12px; border-radius: 8px; font-size: 14px; color: var(--sg-ink-2); }
.sg-links a:not([hidden]) { display: flex; text-decoration: none; }
.sg-links a:hover { background: var(--sg-canvas); color: var(--sg-ink); }
.sg-links a[aria-current] { background: var(--sg-surface-alt); color: var(--sg-ink); font-weight: 600; }
.sg-links a[aria-current]::after { content: ""; margin-left: auto; width: 6px;
  height: 6px; border-radius: 50%; background: var(--sg-accent); }
.sg-nav .sg-empty { padding: 0 12px; }
.sg-search, #sg-picker, .sg-toggle { display: none; }
.sg-ready .sg-search { display: flex; margin-bottom: 16px; background: var(--sg-canvas);
  border: 1px solid var(--sg-border); color: var(--sg-ink-3); }
.sg-search:focus-within { outline: 2px solid var(--sg-accent-hover); }
.sg-search input { width: 100%; min-width: 0; padding: 0; background: none;
  border: 0; font: inherit; color: var(--sg-ink); }
.sg-search input::placeholder { color: var(--sg-ink-3); }
.sg-search input:focus-visible { outline: none; }
.sg-source { display: flex; gap: 12px; padding: 16px; background: var(--sg-surface);
  border-radius: 12px; border: 1px solid var(--sg-border); color: var(--sg-ink-2); font-size: 14px; }
.sg-source svg { margin-top: 2px; color: var(--sg-ink-3); }
.sg-source code { background: var(--sg-surface-alt); padding: 2px 4px; border-radius: 4px; }
.sg-intro h3, .sg-conventions h3 { font-size: 20px; margin: 0; }
.sg-description { max-width: 720px; margin: 6px 0 0; font-size: 16px; color: var(--sg-ink-2); }
.sg-facts { display: flex; flex-wrap: wrap; gap: 16px 40px; margin: 0;
  padding: 18px 0; border-block: 1px solid var(--sg-border); }
.sg-facts dt { font-size: 13px; color: var(--sg-ink-3); }
.sg-facts dd { margin: 6px 0 0; font-size: 14px; }
.sg-conventions ul { margin: 16px 0; padding: 0; color: var(--sg-ink-2); }
.sg-conventions li { display: grid; grid-template-columns: 56px 1fr; gap: 12px; margin-bottom: 12px; }
.sg-conventions strong { align-self: start; text-align: center; padding: 2px 0;
  background: var(--sg-surface-alt); border-radius: 6px; font-size: 12px; }
.sg-conventions a { color: var(--sg-accent-ink); text-underline-offset: 4px; }
.sg-pill { display: inline-flex; align-items: center; gap: 6px;
  font-family: var(--sg-font-mono); font-size: 12px; padding: 4px 10px;
  border-radius: 999px; border: 1px solid var(--sg-border);
  background: var(--sg-surface); color: var(--sg-ink-2); }
.sg-pill-pass { color: var(--sg-positive); background: var(--sg-positive-soft);
  border-color: var(--sg-positive-soft); }
.sg-pill-fail { color: var(--sg-negative); background: var(--sg-negative-soft);
  border-color: var(--sg-negative-soft); }
.sg-pill-none { color: var(--sg-ink-3); }
.sg-dot { width: 8px; height: 8px; border-radius: 999px;
  background: currentColor; display: inline-block; }
.sg-ready .sg-toggle { display: inline-flex; margin-left: auto; flex: none;
  font: inherit; font-size: 14px; padding: 6px 14px; border-radius: 8px;
  border: 1px solid var(--sg-border); background: var(--sg-surface);
  color: var(--sg-ink); cursor: pointer; }
.sg-toggle:hover { border-color: var(--sg-accent); color: var(--sg-accent-ink); }
.sg-main { overflow: auto; padding: 0 5%; overflow-wrap: anywhere; }
.sg-section { display: flex; flex-direction: column; gap: 24px;
  max-width: 1040px; margin: auto; padding: 36px 0 56px; }
.sg-section-title { font: 500 36px/1.2 Georgia, serif; letter-spacing: -0.02em;
  margin: 0; width: fit-content; }
.sg-section-note { font-size: 14px; color: var(--sg-ink-3);
  margin-top: -12px; padding-bottom: 16px; border-bottom: 1px solid var(--sg-border); }
.sg-group { display: flex; flex-direction: column; gap: 10px; }
.sg-group-head { display: flex; flex-wrap: wrap; align-items: baseline;
  justify-content: space-between; gap: 8px; }
.sg-subtitle { font-size: 14px; font-weight: 700; margin: 0; color: var(--sg-ink); }
.sg-group-note { font-size: 12px; color: var(--sg-ink-3); }
.sg-empty { margin: 0; font-size: 13px; color: var(--sg-ink-3); }
.sg-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 12px; }
.sg-swatch { display: flex; align-items: center; gap: 12px;
  background: var(--sg-surface); border: 1px solid var(--sg-border);
  border-radius: 14px; padding: 10px; min-width: 0; }
.sg-chip { width: 48px; height: 48px; border-radius: 10px;
  border: 1px solid var(--sg-border); overflow: hidden; flex: 0 0 auto;
  background-color: var(--sg-checker-b);
  background-image: repeating-conic-gradient(var(--sg-checker-a) 0% 25%, var(--sg-checker-b) 0% 50%);
  background-size: 12px 12px; }
.sg-chip-fill { display: block; width: 100%; height: 100%; }
.sg-swatch-body { min-width: 0; display: flex; flex-direction: column; gap: 2px; }
.sg-copy { display: block; border: 0; padding: 0; background: none;
  color: var(--sg-ink); font-family: var(--sg-font-mono); font-size: 12px;
  font-weight: 600; text-align: left; cursor: copy; overflow-wrap: anywhere; }
.sg-copy:hover { color: var(--sg-accent-ink); }
.sg-value { font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-2); display: flex; flex-wrap: wrap; gap: 6px;
  align-items: baseline; }
.sg-copy-value { font-size: 11px; font-weight: 400; color: var(--sg-ink-2); }
.sg-usage { color: var(--sg-accent-ink); }
.sg-lum { font-family: var(--sg-font-mono); font-size: 10px; color: var(--sg-ink-3); }
.sg-comment { font-size: 11px; color: var(--sg-ink-3); margin: 2px 0 0;
  overflow-wrap: anywhere; }
.sg-family-list { display: flex; flex-direction: column; }
.sg-family-row { display: flex; flex-wrap: wrap; align-items: baseline;
  justify-content: space-between; gap: 12px; padding: 10px 0;
  border-bottom: 1px solid var(--sg-border); }
.sg-family-sample { font-size: 20px; overflow-wrap: anywhere; }
.sg-type-list { display: flex; flex-direction: column; }
.sg-type-row { display: grid; grid-template-columns: 220px minmax(0, 1fr);
  gap: 20px; align-items: baseline; padding: 12px 0;
  border-bottom: 1px solid var(--sg-border); }
.sg-type-row:last-child { border-bottom: 0; }
.sg-type-meta { display: flex; flex-wrap: wrap; align-items: baseline;
  gap: 6px; font-family: var(--sg-font-mono); font-size: 12px;
  color: var(--sg-ink-3); overflow-wrap: anywhere; }
.sg-type-meta code { color: var(--sg-ink); }
.sg-role { font-size: 10px; font-weight: 700; letter-spacing: 0.08em;
  text-transform: uppercase; color: var(--sg-accent-ink); }
.sg-type-sample { min-width: 0; overflow-wrap: anywhere; line-height: 1.15;
  font-family: var(--sg-font-body); }
.sg-weight-list { display: flex; flex-direction: column; }
.sg-weight-row { display: grid; grid-template-columns: 220px minmax(0, 1fr);
  gap: 20px; align-items: baseline; padding: 8px 0; }
.sg-weight-sample { font-size: 22px; line-height: 1.3;
  font-family: var(--sg-font-body); overflow-wrap: anywhere; }
.sg-mono { font-family: var(--sg-font-mono); }
.sg-fs-40 { font-size: 40px; }
.sg-fs-32 { font-size: 32px; }
.sg-fs-24 { font-size: 24px; }
.sg-fs-20 { font-size: 20px; }
.sg-fs-16 { font-size: 16px; }
.sg-fs-14 { font-size: 14px; }
.sg-fs-13 { font-size: 13px; }
.sg-fs-12 { font-size: 12px; }
.sg-bars { display: flex; flex-direction: column; gap: 8px; }
.sg-bar-row { display: grid; grid-template-columns: 180px minmax(0, 1fr) 70px;
  gap: 12px; align-items: center; }
.sg-bar-label { font-family: var(--sg-font-mono); font-size: 12px;
  color: var(--sg-ink-3); overflow-wrap: anywhere; }
.sg-bar-track { background: var(--sg-surface-alt); border-radius: 4px;
  overflow: hidden; height: 12px; }
.sg-bar-fill { height: 100%; min-width: 2px; background: var(--sg-accent);
  border-radius: 4px; }
.sg-bar-value { font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-3); text-align: right; }
.sg-radii { display: grid; grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
  gap: 12px; }
.sg-radius-box { background: var(--sg-surface); border: 1px solid var(--sg-border);
  padding: 14px; display: flex; flex-direction: column; gap: 8px; min-width: 0; }
.sg-radius-shape { width: 100%; height: 56px; background: var(--sg-accent-soft);
  border: 1px solid var(--sg-border); }
.sg-radius-meta { font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-3); display: flex; justify-content: space-between;
  gap: 8px; overflow-wrap: anywhere; }
.sg-radius-meta code { color: var(--sg-ink); }
.sg-shadows { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 12px; }
.sg-shadow-box { background: var(--sg-surface); border: 1px solid var(--sg-border);
  border-radius: 12px; padding: 18px; min-height: 80px; display: flex;
  flex-direction: column; justify-content: space-between; gap: 10px; }
.sg-shadow-demo { width: 100%; height: 40px; border-radius: 8px;
  background: var(--sg-surface-alt); }
.sg-shadow-meta { font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-3); overflow-wrap: anywhere; }
.sg-chips { display: flex; flex-wrap: wrap; gap: 8px; }
.sg-chip-meta { font-family: var(--sg-font-mono); font-size: 12px;
  border: 1px solid var(--sg-border); background: var(--sg-surface);
  border-radius: 999px; padding: 5px 12px; color: var(--sg-ink-2); }
.sg-preview { background: var(--sg-surface); border: 1px solid var(--sg-border);
  border-radius: 16px; padding: 28px; display: flex; flex-direction: column;
  gap: 20px; }
.pv-row { display: flex; flex-wrap: wrap; align-items: center; gap: var(--pv-gap); }
.pv-btn { font-family: var(--pv-font); font-size: 15px; font-weight: 600;
  line-height: 1; border-radius: var(--pv-radius); padding: 12px 20px;
  border: 1px solid currentColor; cursor: pointer; }
.pv-btn-primary { background: var(--pv-primary); color: var(--pv-primary-ink);
  border-color: var(--pv-primary); }
.pv-btn-secondary { background: var(--pv-card); color: var(--pv-ink);
  border-color: var(--pv-border); }
.pv-btn-ghost { background: none; color: var(--pv-primary);
  border-color: var(--pv-border); }
.pv-badge { display: inline-flex; align-items: center; gap: 6px;
  font-family: var(--pv-mono); font-size: 12px; font-weight: 600;
  padding: 4px 10px; border-radius: 999px; border: 1px solid var(--pv-border); }
.pv-badge-success { background: var(--pv-surface); color: var(--pv-success); }
.pv-badge-danger { background: var(--pv-surface); color: var(--pv-danger); }
.pv-badge-warning { background: var(--pv-surface); color: var(--pv-warning); }
.pv-label { display: flex; flex-direction: column; gap: 6px; font-size: 12px;
  color: var(--pv-muted); max-width: 360px; }
.pv-input { font: inherit; font-size: 15px; padding: 12px 14px;
  border-radius: var(--pv-radius); border: 1px solid var(--pv-border);
  background: var(--pv-surface); color: var(--pv-ink); }
.pv-card { background: var(--pv-card); border: 1px solid var(--pv-border);
  border-radius: var(--pv-radius); padding: var(--pv-pad-lg);
  display: flex; flex-direction: column; gap: 6px; max-width: 360px; }
.pv-card-label { font-size: 12px; letter-spacing: 0.06em;
  text-transform: uppercase; color: var(--pv-muted); }
.pv-card-value { font-size: 32px; font-weight: 700; letter-spacing: -0.02em;
  font-variant-numeric: tabular-nums; color: var(--pv-ink); }
.pv-card-meta { font-family: var(--pv-mono); font-size: 12px;
  color: var(--pv-success); font-variant-numeric: tabular-nums; }
.sg-comp-index { display: flex; flex-wrap: wrap; gap: 6px; }
.sg-comp-index a { font-family: var(--sg-font-mono); font-size: 12px;
  color: var(--sg-ink-2); text-decoration: none; border: 1px solid var(--sg-border);
  border-radius: 999px; padding: 3px 10px; }
.sg-comp-index a:hover { color: var(--sg-accent-ink); border-color: var(--sg-accent); }
.sg-comp { display: flex; flex-direction: column; gap: 12px; padding-top: 20px;
  border-top: 1px solid var(--sg-border); scroll-margin-top: 16px; }
.sg-comp-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: 10px; }
.sg-comp-title { font-size: 18px; font-weight: 700; margin: 0; color: var(--sg-ink); }
.sg-comp-root { font-family: var(--sg-font-mono); font-size: 12px; color: var(--sg-ink-2); }
.sg-comp-summary { margin: 0; color: var(--sg-ink-2); font-size: 14px; max-width: 760px; }
.sg-comp-facts { display: grid; grid-template-columns: max-content minmax(0, 1fr);
  gap: 4px 12px; font-size: 12px; margin: 0; }
.sg-comp-facts dt { color: var(--sg-ink-3); font-family: var(--sg-font-mono); }
.sg-comp-facts dd { margin: 0; font-family: var(--sg-font-mono); color: var(--sg-ink-2);
  overflow-wrap: anywhere; }
.sg-specimen { background: var(--sg-surface); border: 1px solid var(--sg-border);
  border-radius: 16px; padding: 24px; overflow-x: auto; }
.sg-comp-notes { margin: 0; padding-left: 18px; font-size: 13px; color: var(--sg-ink-2);
  display: flex; flex-direction: column; gap: 4px; }
.loom-specimen-row { display: flex; flex-wrap: wrap; align-items: center; gap: 12px;
  margin-bottom: 16px; }
.loom-specimen-row:last-child { margin-bottom: 0; }
.loom-specimen-label { font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-3); margin: 0 0 8px; }
.sg-rules { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 16px; }
.sg-rule-card { background: var(--sg-surface); border: 1px solid var(--sg-border);
  border-radius: 16px; padding: 20px; }
.sg-rule-title { font-size: 12px; font-weight: 700; letter-spacing: 0.09em;
  text-transform: uppercase; margin: 0 0 12px; }
.sg-rule-do .sg-rule-title { color: var(--sg-positive); }
.sg-rule-dont .sg-rule-title { color: var(--sg-negative); }
.sg-rule-list { list-style: none; padding: 0; margin: 0; display: flex;
  flex-direction: column; gap: 12px; }
.sg-rule { display: flex; flex-direction: column; gap: 6px; padding-top: 12px;
  border-top: 1px solid var(--sg-border); }
.sg-rule:first-child { border-top: 0; padding-top: 0; }
.sg-rule-text { margin: 0; font-size: 14px; line-height: 1.5;
  overflow-wrap: anywhere; }
.sg-rule-meta { display: flex; flex-wrap: wrap; align-items: center;
  gap: 8px; font-family: var(--sg-font-mono); font-size: 11px;
  color: var(--sg-ink-3); }
.sg-badge { display: inline-flex; padding: 2px 8px; border-radius: 999px;
  font-size: 10px; font-weight: 700; letter-spacing: 0.06em;
  text-transform: uppercase; }
.sg-badge-enforced { background: var(--sg-positive-soft); color: var(--sg-positive); }
.sg-badge-guidance { background: var(--sg-accent-soft); color: var(--sg-accent-ink); }
.sg-rule-empty { margin: 0; font-size: 13px; color: var(--sg-ink-3); }
.sg-toast { position: fixed; right: 24px; bottom: 24px; background: var(--sg-ink);
  color: var(--sg-canvas); font-family: var(--sg-font-mono); font-size: 12px;
  padding: 8px 14px; border-radius: 999px; opacity: 0; pointer-events: none;
  transform: translateY(6px); transition: opacity 160ms ease, transform 160ms ease;
  z-index: 20; max-width: 420px; overflow-wrap: anywhere; }
.sg-toast.is-on { opacity: 1; transform: translateY(0); }
.sg-chrome-legend { margin-top: 40px; padding-top: 20px;
  border-top: 1px solid var(--sg-border); font-size: 12px;
  color: var(--sg-ink-3); }
.sg-chrome-legend h3 { font-size: 12px; font-weight: 700;
  letter-spacing: 0.09em; text-transform: uppercase; margin: 0 0 6px;
  color: var(--sg-ink-3); }
.sg-chrome-legend p { margin: 0 0 10px; max-width: 860px; }
.sg-legend-values { display: flex; flex-wrap: wrap; align-items: center;
  gap: 6px; }
.sg-legend-label { font-family: var(--sg-font-mono); font-size: 10px;
  font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase;
  color: var(--sg-accent-ink); }
.sg-legend-values code { font-family: var(--sg-font-mono); font-size: 10px;
  background: var(--sg-surface-alt); border: 1px solid var(--sg-border);
  padding: 1px 6px; border-radius: 4px; color: var(--sg-ink-2); }
@media screen {
  .sg-ready .sg-main > .sg-section:not(.sg-active) { display: none; }
}
@media screen and (max-width: 760px) {
  .sg-shell { display: flex; flex-direction: column; }
  .sg-header { flex: none; padding: 10px 16px; }
  .sg-slug { display: none; }
  .sg-nav { padding: 8px 16px; border: 0; border-bottom: 1px solid var(--sg-border);
    max-height: 55%; flex: none; }
  .sg-ready #sg-picker { display: flex; width: 100%; font-family: inherit;
    cursor: pointer; border: 0; background: var(--sg-surface-alt); }
  #sg-picker::after { content: "⌄"; margin-left: auto; }
  #sg-picker[aria-expanded="true"]::after { transform: rotate(180deg); }
  .sg-ready #sg-picker[aria-expanded="false"] + #sg-menu { display: none; }
  #sg-menu { padding: 8px 0; }
  .sg-search input { font-size: 16px; }
  .sg-main { flex: 1; padding: 0 16px; }
  .sg-section { gap: 20px; padding-top: 24px; }
  .sg-section-title { font-size: 30px; }
  .sg-preview, .sg-specimen { padding: 16px; }
  .pv-input { min-width: 0; }
  .sg-type-row, .sg-weight-row { grid-template-columns: minmax(0, 1fr); gap: 6px; }
  .sg-rules { grid-template-columns: minmax(0, 1fr); }
  .sg-bar-row { grid-template-columns: 120px minmax(0, 1fr) 56px; }
}
@media print {
  .sg-shell, .sg-main, .sg-section, .sg-group, .sg-comp { display: block; height: auto; overflow: visible; }
  .sg-nav, .sg-ready .sg-toggle, .sg-toast { display: none; }
  .sg-section > * { margin: 12px 0; }
  .sg-swatch, .sg-rule, .sg-type-row { break-inside: avoid; }
  .sg-shell { print-color-adjust: exact; background: var(--sg-canvas); }
}
"##;

/// Dark-mode fallback for light-only systems. Uses the dark chrome palette so
/// the component preview stays legible; the header says this is a preview.
const STYLEGUIDE_LIGHT_ONLY_DARK_CSS: &str = r#"
/* light-only system: dark mode is a loom preview, not a system theme */
[data-theme="dark"] .sg-preview {
  --pv-primary: var(--sg-accent);
  --pv-primary-ink: var(--sg-canvas);
  --pv-surface: var(--sg-surface);
  --pv-card: var(--sg-surface-alt);
  --pv-ink: var(--sg-ink);
  --pv-muted: var(--sg-ink-3);
  --pv-border: var(--sg-border);
  --pv-success: var(--sg-positive);
  --pv-danger: var(--sg-negative);
  --pv-warning: var(--sg-accent-hover);
}
"#;

const GUIDE_SCRIPT: &str = r#"
(function () {
  var root = document.documentElement;
  const main = document.querySelector('.sg-main');
  const sections = Array.from(main.children);
  // Specimen HTML can contain its own IDs, including "rules" or another recipe's ID.
  const recipes = Array.from(main.querySelectorAll(':scope > #components > .sg-comp'));
  const nav = document.querySelector('.sg-nav');
  const links = nav.querySelectorAll('.sg-links a');
  const picker = nav.querySelector('#sg-picker');
  const search = nav.querySelector('input');
  const empty = nav.querySelector('[role=status]');

  function filter() {
    const query = search.value.trim().toLowerCase();
    let matches = 0;
    for (const link of links) {
      link.hidden = !link.textContent.toLowerCase().includes(query);
      if (!link.hidden) matches++;
    }
    empty.textContent = matches ? '' : 'No matching sections. Clear search with Escape.';
  }
  function clearSearch() {
    search.value = '';
    filter();
  }
  search.addEventListener('input', filter);
  picker.addEventListener('click', () => {
    const open = picker.getAttribute('aria-expanded') !== 'true';
    picker.setAttribute('aria-expanded', String(open));
    if (open) search.focus();
  });
  nav.addEventListener('keydown', event => {
    if (event.key !== 'Escape') return;
    event.preventDefault();
    if (search.value) {
      clearSearch();
      search.focus();
    } else if (picker.getAttribute('aria-expanded') === 'true') {
      picker.setAttribute('aria-expanded', 'false');
      picker.focus();
    }
  });

  function navigate(moveFocus) {
    const id = location.hash.slice(1);
    const recipe = recipes.find(article => article.id === id);
    const active = recipe ? recipe.parentElement : sections.find(section => section.id === id) || sections[0];
    for (const section of sections) section.classList.toggle('sg-active', section === active);
    for (const link of links) {
      if (link.hash === '#' + active.id) {
        link.setAttribute('aria-current', 'page');
        picker.querySelector('span').textContent = link.textContent;
      } else {
        link.removeAttribute('aria-current');
      }
    }
    clearSearch();
    picker.setAttribute('aria-expanded', 'false');
    root.classList.add('sg-ready');
    if (moveFocus) (recipe || active.firstElementChild).focus({preventScroll: true});
    if (recipe) recipe.scrollIntoView();
    else main.scrollTop = 0;
  }
  window.addEventListener('hashchange', () => navigate(true));
  // Selecting the current section again doesn't fire hashchange.
  nav.addEventListener('click', event => {
    const link = event.target.closest('a');
    if (link && link.hash === location.hash) navigate(true);
  });
  navigate(Boolean(location.hash));

  var button = document.getElementById('sg-theme-toggle');
  var toast = document.getElementById('sg-toast');
  var timer = null;
  function remember(theme) {
    root.setAttribute('data-theme', theme);
    root.classList.toggle('dark', theme === 'dark');
    button.setAttribute('aria-pressed', theme === 'dark' ? 'true' : 'false');
    button.textContent = theme === 'dark' ? '☀ Light' : '☾ Dark';
  }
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
  button.addEventListener('click', function () {
    remember(root.getAttribute('data-theme') === 'dark' ? 'light' : 'dark');
  });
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

fn check_pill(check_pass: Option<bool>) -> String {
    match check_pass {
        Some(true) => {
            "<span class=\"sg-pill sg-pill-pass\"><span class=\"sg-dot\"></span>check: PASS</span>"
                .to_string()
        }
        Some(false) => {
            "<span class=\"sg-pill sg-pill-fail\"><span class=\"sg-dot\"></span>check: FAIL</span>"
                .to_string()
        }
        None => {
            "<span class=\"sg-pill sg-pill-none\"><span class=\"sg-dot\"></span>check: —</span>"
                .to_string()
        }
    }
}

fn overview(input: &StyleGuideInput<'_>) -> String {
    let name = esc(input.name);
    let slug = esc(input.slug);
    let provenance = esc(input.provenance);
    let check = check_pill(input.check_pass);
    let description = input
        .description
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("<p class=\"sg-description\">{}</p>", esc(s)))
        .unwrap_or_default();
    let mut tokens = format!("{} light", input.token_doc.light.len());
    let themes = if input.token_doc.has_dark() {
        let _ = write!(tokens, " · {} dark", input.token_doc.dark.len());
        "Light and dark"
    } else {
        "Light only · dark preview"
    };
    let mut html = format!(
        r##"<div class="sg-source">
<svg aria-hidden="true" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-9v.5"/></svg>
<div>Offline snapshot · {provenance}<br>Rebuild with <code>loom open {slug} --regenerate</code> after editing the system.</div></div>
<div class="sg-intro"><h3>{name}</h3>{description}</div>
<dl class="sg-facts"><div><dt>Themes</dt><dd>{themes}</dd></div>
<div><dt>Tokens</dt><dd>{tokens}</dd></div>
<div><dt>At generation</dt><dd>{check}</dd></div></dl>"##
    );

    if !input.do_rules.is_empty() || !input.dont_rules.is_empty() {
        html.push_str("<div class=\"sg-conventions\"><h3>Conventions</h3><ul>");
        for (label, rules) in [("Do", input.do_rules), ("Don't", input.dont_rules)] {
            for rule in rules.iter().take(2) {
                let _ = write!(
                    html,
                    "<li><strong>{label}</strong><span>{}</span></li>",
                    esc(&rule.text)
                );
            }
        }
        html.push_str("</ul><a href=\"#rules\">View all rules →</a></div>");
    }
    html
}

/// Render a complete, self-contained style-guide HTML document.
pub fn render_style_guide(input: &StyleGuideInput<'_>) -> String {
    let tokens_css = sanitize_style_payload(input.tokens_css);
    let (chrome_colors, chrome_lengths) = collect_chrome(&[STYLEGUIDE_CHROME_CSS]);
    let chrome_lengths = merge_condition_lengths(chrome_lengths, &tokens_css);
    let manifest = manifest_comment(&chrome_colors, &chrome_lengths, "style-guide chrome");
    let legend = legend_values_html(&chrome_colors, &chrome_lengths, "sg-legend");

    let recipes = input.components.filter(|set| !set.components.is_empty());
    let components = recipes.map_or_else(render_components_section, render_recipes_section);
    let recipe_css = recipes.map(recipes_css).unwrap_or_default();
    let mut rules = render_rules_section(input.do_rules, input.dont_rules);
    let _ = write!(
        rules,
        r#"<footer class="sg-chrome-legend"><h3>Style-guide chrome legend</h3>
<p>Loom lists the viewer's own colors and lengths in the <code>gap-manifest</code>. These exceptions let <code>loom check</code> distinguish the viewer from the system's tokens.</p>
<div class="sg-legend-values">{legend}</div></footer>"#
    );

    // Keep the original fragment names even where the visible label has changed.
    let sections = [
        (
            "overview",
            "Overview",
            "M12 6Q7 3 2 5v14q5-2 10 1 5-3 10-1V5q-5-2-10 1v14",
            overview(input),
        ),
        (
            "palette",
            "Colors",
            "M12 3a9 9 0 1 0 0 18c4 0-1-6 4-6 8 0 6-12-4-12ZM7 11h1m2-4h1m4 1h1",
            render_palette_section(input.token_doc),
        ),
        (
            "typography",
            "Typography",
            "M9 5h12m-6 0v15M3 11h6m-3 0v9",
            render_typography_section(input),
        ),
        (
            "spacing",
            "Spacing & Radii",
            "M3 5v14m18-14v14M7 12h10m-8-3-3 3 3 3m6-6 3 3-3 3",
            render_spacing_radii_section(input.token_doc),
        ),
        (
            "elevation",
            "Elevation & Motion",
            "M2 8l10-5 10 5-10 5ZM2 12l10 5 10-5M2 16l10 5 10-5",
            render_elevation_motion_section(input.token_doc),
        ),
        (
            "components",
            "Components",
            "M12 2 3 7v10l9 5 9-5V7ZM3 7l9 5 9-5m-9 5v10",
            components,
        ),
        (
            "rules",
            "Rules",
            "M3 6l2 2 4-4m3 2h9M3 16l2 2 4-4m3 2h9",
            rules,
        ),
    ];
    let mut links = String::new();
    let mut panels = String::new();
    for (id, title, icon, body) in sections {
        if body.is_empty() {
            continue;
        }
        let label = esc(title);
        let _ = writeln!(
            links,
            r##"<a href="#{id}"><svg aria-hidden="true" viewBox="0 0 24 24"><path d="{icon}"/></svg>{label}</a>"##
        );
        let _ = writeln!(
            panels,
            r#"<section class="sg-section" id="{id}" aria-labelledby="title-{id}"><h2 class="sg-section-title" id="title-{id}" tabindex="-1">{label}</h2>{body}</section>"#
        );
    }

    let name = esc(input.name);
    let slug = esc(input.slug);
    let light_only_css = if input.token_doc.has_dark() {
        ""
    } else {
        STYLEGUIDE_LIGHT_ONLY_DARK_CSS
    };
    let preview_css = render_component_vars(input.token_doc);

    format!(
        r#"<!doctype html>
<html lang="en" data-theme="light">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} — loom style guide</title>
<style>
{manifest}{tokens_css}
{STYLEGUIDE_CHROME_CSS}
{preview_css}
{recipe_css}
{light_only_css}</style>
</head>
<body>
<div class="sg-shell">
<header class="sg-header">
<span class="sg-brand">loom</span>
<h1 class="sg-name">{name}</h1><code class="sg-slug">{slug}</code>
<button class="sg-toggle" id="sg-theme-toggle" type="button" aria-pressed="false">☾ Dark</button>
</header>
<nav class="sg-nav" aria-label="Guide sections">
<button type="button" id="sg-picker" aria-controls="sg-menu" aria-expanded="false">Sections · <span></span></button>
<div id="sg-menu">
<label class="sg-search">
<svg aria-hidden="true" viewBox="0 0 24 24"><circle cx="10" cy="10" r="7"/><path d="m15 15 6 6"/></svg>
<input type="search" aria-label="Search sections" placeholder="Search sections" autocomplete="off">
</label>
<div class="sg-links">{links}</div>
<div role="status" class="sg-empty"></div>
</div>
</nav>
<main class="sg-main">
{panels}</main>
</div>
<div class="sg-toast" id="sg-toast" role="status" aria-live="polite"></div>
<script>{GUIDE_SCRIPT}</script>
</body>
</html>
"#
    )
}

pub const ARTBOARD_TEMPLATE: &str = include_str!("../../templates/artboard.html");

fn artboard_style_block(template: &str) -> &str {
    let Some(open) = template.find("<style>") else {
        return "";
    };
    let start = open + "<style>".len();
    let Some(close_rel) = template[start..].find("</style>") else {
        return &template[start..];
    };
    &template[start..start + close_rel]
}

/// Accept either a full `tokens.css` document or a bare declaration fragment
/// (the v0.1 `cast` shape) and make sure the artboard gets a valid rule block.
fn wrap_token_fragment(tokens_css: &str) -> String {
    let trimmed = tokens_css.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if !trimmed.contains('{') && trimmed.contains(':') {
        format!(":root {{\n{trimmed}\n}}\n")
    } else {
        tokens_css.to_string()
    }
}

/// Render the artboard scaffold, escaping `title`/`slug` and filling the
/// gap-manifest + visible legend from the template's own chrome declarations.
/// `components_css` is the system's recipe bundle (empty when it ships none).
pub fn render_artboard(title: &str, slug: &str, tokens_css: &str, components_css: &str) -> String {
    let template = ARTBOARD_TEMPLATE;
    let style = artboard_style_block(template);
    let wrapped = wrap_token_fragment(tokens_css);
    let tokens = sanitize_style_payload(&wrapped);
    let components = if components_css.trim().is_empty() {
        "/* this system ships no component recipes */".to_string()
    } else {
        sanitize_style_payload(components_css)
    };
    let (chrome_colors, chrome_lengths) = collect_chrome(&[style]);
    let chrome_lengths = merge_condition_lengths(chrome_lengths, &tokens);
    let chrome_lengths = merge_condition_lengths(chrome_lengths, &components);
    let manifest = manifest_comment(&chrome_colors, &chrome_lengths, "artboard chrome");
    let legend = legend_values_html(&chrome_colors, &chrome_lengths, "ab-legend");

    let title = esc(title);
    let slug = esc(slug);

    fill_template(
        template,
        &[
            ("__TITLE__", title.as_str()),
            ("__SLUG__", slug.as_str()),
            ("__TOKENS__", tokens.as_str()),
            ("__COMPONENTS__", components.as_str()),
            ("__GAP_MANIFEST__", manifest.as_str()),
            ("__LEGEND_VALUES__", legend.as_str()),
        ],
    )
}

/// Single-pass placeholder replacement (never re-scans inserted values).
pub(crate) fn fill_template(template: &str, replacements: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut i = 0;
    while i < template.len() {
        let mut matched: Option<(usize, &str)> = None;
        for (key, value) in replacements {
            if template[i..].starts_with(key) {
                matched = Some((key.len(), value));
                break;
            }
        }
        if let Some((len, value)) = matched {
            out.push_str(value);
            i += len;
        } else {
            let Some(ch) = template[i..].chars().next() else {
                break;
            };
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tokens::parse_tokens_css;

    const PENNY_STYLE: &str = r#"
/* Penny-style system — arbitrary --ink-*, --surface-*, --bg-* prefixes. */
:root {
  --color-text: #35333a;
  --ink-primary: #35333a;
  --surface-subtle: #f9f5f2;
  --bg-app: #f9f5f2;
  --color-primary: #a35555;
  --color-positive: #4caf50;
  --color-warning: #ff9800;
  --color-want: #f44336;
  --color-divider: rgba(0, 0, 0, 0.12);
  --color-muted-text: rgba(53, 51, 58, 0.7);
  --font-1: Inter, system-ui, sans-serif;
  --font-mono: ui-monospace, monospace;
  --type-title: 36px;
  --type-h1: 28px;                  /* weight 700 */
  --type-body: 16px;                /* weight 400, line-height 1.5 */
  --type-caption: 12px;             /* weight 700 */
  --font-weight-1: 400;             /* 260 uses */
  --font-weight-2: 700;             /* 42 uses */
  --space-1: 4px;
  --space-5: 8px;
  --space-10: 16px;
  --radius-control: 12px;
  --radius-card: 16px;
  --radius-pill: 34px;
  --elevation-1dp: 0 1px 2px rgba(53, 51, 58, 0.08);
  --duration-fast: 120ms;
  --ease-out: cubic-bezier(0.2, 0, 0, 1);
}
"#;

    fn penny_input<'a>(
        doc: &'a TokenDocument,
        css: &'a str,
        do_rules: &'a [RuleDisplay],
        dont_rules: &'a [RuleDisplay],
        weights: &'a [(String, usize)],
    ) -> StyleGuideInput<'a> {
        StyleGuideInput {
            slug: "penny",
            name: "Penny Personal Finance",
            description: None,
            provenance: "imported from ~/.design-studio/penny",
            tokens_css: css,
            token_doc: doc,
            check_pass: Some(true),
            do_rules,
            dont_rules,
            font_weights: weights,
            components: None,
        }
    }

    #[test]
    fn style_guide_with_off_scale_token_media_query_passes_strict_check() {
        let css =
            format!("{PENNY_STYLE}\n@media (min-width: 613px) {{ :root {{ --oil: 1px }} }}\n");
        let doc = parse_tokens_css(&css);
        let input = penny_input(&doc, &css, &[], &[], &[]);
        let html = render_style_guide(&input);
        let report = crate::core::conformance::check_artifact_strict(&html, &css);
        assert!(report.ok, "{:?}", report.violations);
        assert!(
            report
                .gaps_used
                .lengths
                .iter()
                .any(|length| length == "613px"),
            "{:?}",
            report.gaps_used
        );
    }

    #[test]
    fn style_guide_em_breakpoint_passes_at_a_custom_root_em() {
        let css = format!("{PENNY_STYLE}\n@media (min-width: 40em) {{ :root {{ --oil: 1px }} }}\n");
        let doc = parse_tokens_css(&css);
        let input = penny_input(&doc, &css, &[], &[], &[]);
        let html = render_style_guide(&input);
        let report = crate::core::conformance::check_artifact(
            &html,
            &css,
            &crate::core::conformance::CheckOptions {
                root_em_px: 10.0,
                ..crate::core::conformance::CheckOptions::default()
            },
        );
        // Chrome em lengths are collected at the default root size, so at a
        // custom root they can still mismatch below; the media condition
        // itself must be covered at the system's own root size.
        assert!(
            report.violations.iter().all(|v| v.prop != "@media"),
            "{:?}",
            report.violations
        );
        assert!(
            report
                .gaps_used
                .lengths
                .iter()
                .any(|length| length == "400px"),
            "{:?}",
            report.gaps_used
        );
    }

    #[test]
    fn artboard_with_off_scale_token_media_query_passes_strict_check() {
        let css =
            format!("{PENNY_STYLE}\n@media (min-width: 613px) {{ :root {{ --oil: 1px }} }}\n");
        let html = render_artboard("Board", "demo", &css, "");
        let report = crate::core::conformance::check_artifact_strict(&html, &css);
        assert!(report.ok, "{:?}", report.violations);
        assert!(
            report
                .gaps_used
                .lengths
                .iter()
                .any(|length| length == "613px"),
            "{:?}",
            report.gaps_used
        );

        let components = "@media (max-width: 613px) { .x { color: var(--color-text) } }";
        let html = render_artboard("Board", "demo", PENNY_STYLE, components);
        let report = crate::core::conformance::check_artifact_strict(&html, PENNY_STYLE);
        assert!(report.ok, "{:?}", report.violations);
    }

    fn manifest_values(html: &str) -> (Vec<String>, Vec<String>) {
        let start = html.find("gap-manifest:").expect("manifest exists");
        let end = html[start..].find("*/").expect("manifest closes") + start;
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
            colors.into_iter().collect(),
            lengths
                .into_iter()
                .map(crate::core::normalize::format_px)
                .collect(),
        )
    }

    fn legend_section<'a>(html: &'a str, marker: &str) -> &'a str {
        let start = html.find(marker).expect("legend marker");
        &html[start..]
    }

    #[test]
    fn renders_core_sections_and_viewport() {
        let doc = parse_tokens_css(PENNY_STYLE);
        let do_rules = vec![RuleDisplay {
            id: "tabular-figures".into(),
            text: "font-variant-numeric: tabular-nums on all currency amounts.".into(),
            enforced: true,
        }];
        let dont_rules = vec![RuleDisplay {
            id: "no-status-rainbow".into(),
            text: "Don't invent status badge colors.".into(),
            enforced: false,
        }];
        let weights = vec![
            ("body".to_string(), 400usize),
            ("bold".to_string(), 700usize),
        ];
        let input = penny_input(&doc, PENNY_STYLE, &do_rules, &dont_rules, &weights);
        let html = render_style_guide(&input);

        assert!(html
            .contains("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"));
        assert!(html.contains("data-theme=\"light\""));
        assert!(html.contains("sg-theme-toggle"));
        assert!(html.contains("check: PASS"));
        assert!(html.contains("Penny Personal Finance"));
        assert!(html.contains("imported from ~/.design-studio/penny"));

        // Palette: arbitrary prefixes, alpha card, checkerboard.
        assert!(html.contains("--ink-primary"));
        assert!(html.contains("--surface-subtle"));
        assert!(html.contains("--bg-app"));
        assert!(html.contains("rgba(0, 0, 0, 0.12)"));
        assert!(html.contains("repeating-conic-gradient"));
        assert!(html.contains("alpha 12%"), "alpha should be shown: {html}");

        // Typography: weights visibly rendered from tokens/comments.
        assert!(html.contains("font-weight: 700"));
        assert!(html.contains("font-weight: 400"));
        assert!(html.contains(">700</code>"));
        assert!(html.contains("--type-title"));

        // Spacing / radii / elevation / motion.
        assert!(html.contains("style=\"width: var(--space-5)\""));
        assert!(html.contains("style=\"border-radius: var(--radius-card)\""));
        assert!(html.contains("style=\"box-shadow: var(--elevation-1dp)\""));
        assert!(html.contains("--duration-fast"));

        // Components + do/don't.
        assert!(html.contains("pv-btn-primary"));
        assert!(html.contains("tabular-nums"));
        assert!(html.contains("sg-badge-enforced"));
        assert!(html.contains("sg-badge-guidance"));
        assert!(html.contains("no-status-rainbow"));

        // Copy affordances.
        assert!(html.contains("data-copy=\"--color-primary\""));
        assert!(html.contains("data-copy=\"#a35555\""));
    }

    #[test]
    fn guide_links_follow_the_sections_in_order() {
        let doc = parse_tokens_css(PENNY_STYLE);
        let html = render_style_guide(&penny_input(&doc, PENNY_STYLE, &[], &[], &[]));
        let links = html
            .split_once("<div class=\"sg-links\">")
            .unwrap()
            .1
            .split_once("</div>")
            .unwrap()
            .0;
        let mut previous = 0;
        for id in [
            "overview",
            "palette",
            "typography",
            "spacing",
            "elevation",
            "components",
            "rules",
        ] {
            let href = format!("href=\"#{id}\"");
            assert_eq!(links.matches(&href).count(), 1);
            let index = links.find(&href).unwrap();
            assert!(index > previous);
            previous = index;
            assert_eq!(html.matches(&format!(" id=\"{id}\"")).count(), 1);
        }
        assert_eq!(links.matches("href=").count(), 7);
        assert_eq!(html.matches("<section class=\"sg-section\"").count(), 7);
        assert!(html.contains("</svg>Colors</a>"));
        assert!(html.contains("aria-controls=\"sg-menu\""));
        assert!(html.contains("@media print"));
    }

    #[test]
    fn escapes_hostile_user_text() {
        let doc = parse_tokens_css(PENNY_STYLE);
        let do_rules = vec![RuleDisplay {
            id: "<script>id</script>".into(),
            text: "</style><script>alert('xss')</script>".into(),
            enforced: true,
        }];
        let input = StyleGuideInput {
            slug: "\"><script>alert(1)</script>",
            name: "<script>alert('name')</script>",
            description: Some("</p><script>description</script>"),
            provenance: "<img src=x onerror=alert(1)> & \"quotes\"",
            tokens_css: PENNY_STYLE,
            token_doc: &doc,
            check_pass: None,
            do_rules: &do_rules,
            dont_rules: &[],
            font_weights: &[],
            components: None,
        };
        let html = render_style_guide(&input);

        assert!(html.contains("&lt;script&gt;alert(&#39;name&#39;)&lt;/script&gt;"));
        assert!(html.contains("&lt;/style&gt;&lt;script&gt;alert(&#39;xss&#39;)&lt;/script&gt;"));
        assert!(!html.contains("<script>alert('name')</script>"));
        assert!(html.contains("&lt;/p&gt;&lt;script&gt;description&lt;/script&gt;"));
        assert!(!html.contains("<img src=x onerror=alert(1)>"));
        assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
        assert!(html.contains("check: —"));
        // The only executable script is Loom's viewer.
        assert_eq!(html.matches("<script>").count(), 1);
    }

    #[test]
    fn renders_dark_tokens_and_light_only_preview() {
        let light_only = parse_tokens_css(PENNY_STYLE);
        let html = render_style_guide(&penny_input(&light_only, PENNY_STYLE, &[], &[], &[]));
        assert!(html.contains("Light only · dark preview"));
        assert!(html.contains(STYLEGUIDE_LIGHT_ONLY_DARK_CSS.trim()));

        let with_dark = format!(
            "{PENNY_STYLE}\n[data-theme=\"dark\"] {{\n  --color-text: #f5efe6;\n  --color-bg: #16130e;\n  --color-primary: #f59e0b;\n}}\n"
        );
        let doc = parse_tokens_css(&with_dark);
        assert!(doc.has_dark());
        let html = render_style_guide(&penny_input(&doc, &with_dark, &[], &[], &[]));
        assert!(html.contains("Light and dark"));
        assert!(html.contains("#f5efe6"));
        assert!(html.contains("#16130e"));
        assert!(!html.contains("Light only · dark preview"));
    }

    #[test]
    fn parses_weights_from_type_comments_without_explicit_weight_tokens() {
        let css = r#"
:root {
  --type-title: 36px; /* weight 700 — AuthPage title */
  --type-body: 16px;  /* weight 400, line-height 1.5 */
  --type-label: 12px; /* weight 500 */
}
"#;
        let doc = parse_tokens_css(css);
        let html = render_style_guide(&StyleGuideInput {
            slug: "s",
            name: "S",
            description: None,
            provenance: "",
            tokens_css: css,
            token_doc: &doc,
            check_pass: None,
            do_rules: &[],
            dont_rules: &[],
            font_weights: &[],
            components: None,
        });
        assert!(html.contains("font-weight: 500"), "{html}");
        assert!(html.contains("font-weight: 700"), "{html}");
        assert!(html.contains("font-weight: 400"), "{html}");
        assert!(html.contains(">Medium</span>"));
    }

    #[test]
    fn manifest_values_all_appear_in_visible_legend() {
        let doc = parse_tokens_css(PENNY_STYLE);
        let html = render_style_guide(&penny_input(&doc, PENNY_STYLE, &[], &[], &[]));
        let (colors, lengths) = manifest_values(&html);
        assert!(!colors.is_empty());
        assert!(!lengths.is_empty());

        let legend = legend_section(&html, "<div class=\"sg-legend-values\">");
        let legend_colors: BTreeSet<String> = extract_colors(legend, false)
            .into_iter()
            .map(|(_, c)| c.hex_of())
            .collect();
        let mut legend_lengths: Vec<f64> = extract_lengths(legend, PX_PER_EM)
            .into_iter()
            .map(|(_, px)| px)
            .collect();
        legend_lengths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let legend_lengths: Vec<String> = legend_lengths
            .into_iter()
            .map(crate::core::normalize::format_px)
            .collect();

        for color in &colors {
            assert!(
                legend_colors.contains(color),
                "missing color {color} in legend"
            );
        }
        for length in &lengths {
            assert!(
                legend_lengths.contains(length),
                "missing length {length} in legend; have {legend_lengths:?}"
            );
        }
    }

    #[test]
    fn penny_style_and_light_dark_tokens_render_cleanly() {
        for css in [
            PENNY_STYLE.to_string(),
            format!(
                "{PENNY_STYLE}\n[data-theme=\"dark\"] {{\n  --color-text: #f5efe6;\n  --surface-subtle: #201c15;\n  --color-divider: rgba(255, 255, 255, 0.16);\n}}\n"
            ),
        ] {
            let doc = parse_tokens_css(&css);
            let html = render_style_guide(&penny_input(&doc, &css, &[], &[], &[]));
            assert!(html.starts_with("<!doctype html>"));
            assert!(html.contains("--color-primary"));
            assert!(html.contains("</html>"));
            assert!(!html.contains("<link "), "must be dependency-free");
            assert!(!html.contains(" src="), "must be dependency-free");
        }
    }

    #[test]
    fn artboard_wraps_bare_declaration_fragments() {
        let html = render_artboard(
            "Fragment",
            "frag",
            "--color-primary: #a35555;\n  --space-1: 4px;",
            "",
        );
        assert!(html.contains(":root {"));
        assert!(html.contains("--color-primary: #a35555;"));
        assert!(html.contains("--space-1: 4px;"));
    }

    #[test]
    fn artboard_escapes_title_and_has_synced_legend() {
        let css = ":root {\n  --color-primary: #a35555;\n}\n";
        let html = render_artboard(
            "<script>alert('title')</script>",
            "penny\"><script>alert('slug')</script>",
            css,
            ".x { color: var(--color-primary); }</style><script>",
        );
        assert!(html.contains(".x { color: var(--color-primary); }<\\/style><script>"));
        assert!(!html.contains("__COMPONENTS__"));
        assert!(html.contains("&lt;script&gt;alert(&#39;title&#39;)&lt;/script&gt;"));
        assert!(!html.contains("<script>alert('title')</script>"));
        assert!(!html.contains("__GAP_MANIFEST__"));
        assert!(!html.contains("__LEGEND_VALUES__"));
        assert!(!html.contains("__TOKENS__"));
        assert!(html.contains("--color-primary: #a35555;"));
        assert!(html
            .contains("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">"));

        let (colors, lengths) = manifest_values(&html);
        assert!(!colors.is_empty(), "artboard chrome must declare colors");
        assert!(!lengths.is_empty(), "artboard chrome must declare lengths");
        let legend = legend_section(&html, "<div class=\"legend-values\">");
        let legend_colors: BTreeSet<String> = extract_colors(legend, false)
            .into_iter()
            .map(|(_, c)| c.hex_of())
            .collect();
        let mut legend_lengths: Vec<f64> = extract_lengths(legend, PX_PER_EM)
            .into_iter()
            .map(|(_, px)| px)
            .collect();
        legend_lengths.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let legend_lengths: Vec<String> = legend_lengths
            .into_iter()
            .map(crate::core::normalize::format_px)
            .collect();
        for color in &colors {
            assert!(
                legend_colors.contains(color),
                "missing artboard color {color}"
            );
        }
        for length in &lengths {
            assert!(
                legend_lengths.contains(length),
                "missing artboard length {length}; have {legend_lengths:?}"
            );
        }
    }
}
