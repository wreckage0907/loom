//! Pure tokens.css / tokens.json parsing, rendering, merging, and renaming.
//!
//! The parser is deliberately small but structural: it understands `:root`,
//! `[data-theme="dark"]`, `.dark`, and `@media (prefers-color-scheme: dark)`
//! blocks without relying on brittle regexes. It works on generated token
//! files *and* hand-authored systems with arbitrary prefixes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::aggregate::{AggregatedTokens, TokenEntry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TokenTheme {
    Light,
    Dark,
}

impl TokenTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CssToken {
    pub name: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub theme: TokenTheme,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenDocument {
    #[serde(default)]
    pub light: Vec<CssToken>,
    #[serde(default)]
    pub dark: Vec<CssToken>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_comment: Option<String>,
}

impl TokenDocument {
    pub fn all_tokens(&self) -> impl Iterator<Item = &CssToken> {
        self.light.iter().chain(self.dark.iter())
    }

    pub fn light_map(&self) -> BTreeMap<String, String> {
        self.light
            .iter()
            .map(|t| (t.name.clone(), t.value.clone()))
            .collect()
    }

    pub fn dark_map(&self) -> BTreeMap<String, String> {
        self.dark
            .iter()
            .map(|t| (t.name.clone(), t.value.clone()))
            .collect()
    }

    pub fn count(&self) -> usize {
        self.light.len() + self.dark.len()
    }

    pub fn has_dark(&self) -> bool {
        !self.dark.is_empty()
    }
}

fn is_comment_start(chars: &[char], i: usize, end: usize) -> bool {
    i + 1 < end && chars[i] == '/' && chars[i + 1] == '*'
}

/// Index just past the closing `*/` (or `end` when unterminated).
fn skip_comment(chars: &[char], i: usize, end: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < end {
        if chars[j] == '*' && chars[j + 1] == '/' {
            return j + 2;
        }
        j += 1;
    }
    end
}

/// Index just past the closing quote (or `end` when unterminated).
fn skip_string(chars: &[char], i: usize, end: usize) -> usize {
    let quote = chars[i];
    let mut j = i + 1;
    while j < end {
        if chars[j] == '\\' {
            j += 2;
            continue;
        }
        if chars[j] == quote {
            return j + 1;
        }
        j += 1;
    }
    end
}

/// Given the index of an opening `{`, return the index of its matching `}`.
fn find_block_end(chars: &[char], open: usize, end: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < end {
        if is_comment_start(chars, i, end) {
            i = skip_comment(chars, i, end);
            continue;
        }
        match chars[i] {
            '\'' | '"' => {
                i = skip_string(chars, i, end);
            }
            '{' => {
                depth += 1;
                i += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn selector_is_dark(selector: &str) -> bool {
    // `:root:not([data-theme="dark"])` names the dark theme to leave it out.
    let excluded = static_regex!(r":not\((?:[^()]|\([^()]*\))*\)");
    let lower = selector.to_ascii_lowercase();
    let lower = excluded.replace_all(&lower, "");
    if lower.contains("[data-theme=\"dark\"]")
        || lower.contains("[data-theme='dark']")
        || lower.contains("[data-theme=dark]")
    {
        return true;
    }
    // `.dark` as a complete class token (not `.darkest`).
    let mut from = 0;
    while let Some(rel) = lower[from..].find(".dark") {
        let pos = from + rel + ".dark".len();
        let next = lower[pos..].chars().next();
        if !matches!(next, Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return true;
        }
        from = pos;
    }
    false
}

fn selector_is_dark_media(selector: &str) -> bool {
    let lower = selector.to_ascii_lowercase();
    lower.contains("prefers-color-scheme") && lower.contains("dark")
}

/// A step through the rules of a `tokens.css`, in source order.
pub enum TokenStep<'a> {
    /// Into an at-rule that holds other rules, such as `@media (…)`.
    Enter(&'a str),
    Leave,
    /// A selector and the tokens it declares.
    Rule(&'a str, &'a [CssToken]),
}

/// Parse a `tokens.css` document into light and dark token lists.
pub fn parse_tokens_css(css: &str) -> TokenDocument {
    walk_tokens_css(css, &mut |_| {})
}

/// Parse a `tokens.css` document and visit its rules, for a caller that needs
/// the selectors and conditions that the two lists leave out.
pub fn walk_tokens_css(css: &str, visit: &mut dyn FnMut(TokenStep<'_>)) -> TokenDocument {
    let chars: Vec<char> = css.chars().collect();
    let mut doc = TokenDocument::default();
    let (end, light) = (chars.len(), TokenTheme::Light);
    parse_rule_list(&chars, 0, end, light, &mut doc, visit);
    doc
}

fn parse_rule_list(
    chars: &[char],
    start: usize,
    end: usize,
    parent_theme: TokenTheme,
    doc: &mut TokenDocument,
    visit: &mut dyn FnMut(TokenStep<'_>),
) {
    let top_level = start == 0;
    let mut i = start;
    while i < end {
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            break;
        }

        // Leading comments: the first top-level one becomes the header.
        if is_comment_start(chars, i, end) {
            let cend = skip_comment(chars, i, end);
            if top_level
                && doc.header_comment.is_none()
                && doc.light.is_empty()
                && doc.dark.is_empty()
            {
                let close = cend.saturating_sub(2).max(i + 2);
                let text: String = chars[i + 2..close.min(end)].iter().collect();
                let text = text.trim();
                if !text.is_empty() {
                    doc.header_comment = Some(text.to_string());
                }
            }
            i = cend;
            continue;
        }

        // Read the rule prelude up to `{`, `;`, or `}`.
        let mut prelude = String::new();
        let mut terminator = None;
        while i < end {
            if is_comment_start(chars, i, end) {
                i = skip_comment(chars, i, end);
                continue;
            }
            let c = chars[i];
            match c {
                '{' => {
                    terminator = Some('{');
                    break;
                }
                ';' => {
                    terminator = Some(';');
                    break;
                }
                '}' => {
                    terminator = Some('}');
                    break;
                }
                '\'' | '"' => {
                    let send = skip_string(chars, i, end);
                    prelude.extend(&chars[i..send]);
                    i = send;
                }
                _ => {
                    prelude.push(c);
                    i += 1;
                }
            }
        }

        match terminator {
            Some(';') => {
                // At-rule statement such as `@import ...;`
                i += 1;
            }
            Some('}') => {
                break;
            }
            Some('{') => {
                let Some(close) = find_block_end(chars, i, end) else {
                    break;
                };
                let body_start = i + 1;
                let selector = prelude.trim();
                if selector.starts_with('@') {
                    let child = if selector_is_dark_media(selector) {
                        TokenTheme::Dark
                    } else {
                        parent_theme
                    };
                    visit(TokenStep::Enter(selector));
                    parse_rule_list(chars, body_start, close, child, doc, visit);
                    visit(TokenStep::Leave);
                } else {
                    let theme = if selector_is_dark(selector) || parent_theme == TokenTheme::Dark {
                        TokenTheme::Dark
                    } else {
                        TokenTheme::Light
                    };
                    let tokens = parse_declarations(chars, body_start, close, theme);
                    visit(TokenStep::Rule(selector, &tokens));
                    match theme {
                        TokenTheme::Light => doc.light.extend(tokens),
                        TokenTheme::Dark => doc.dark.extend(tokens),
                    }
                }
                i = close + 1;
            }
            _ => break,
        }
    }
}

fn append_comment(token: &mut CssToken, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    match &mut token.comment {
        Some(existing) if !existing.is_empty() => {
            existing.push(' ');
            existing.push_str(text);
        }
        Some(existing) => *existing = text.to_string(),
        None => token.comment = Some(text.to_string()),
    }
}

fn parse_declarations(
    chars: &[char],
    start: usize,
    end: usize,
    theme: TokenTheme,
) -> Vec<CssToken> {
    let mut tokens: Vec<CssToken> = Vec::new();
    let mut i = start;
    let mut decl_start: Option<usize> = None;
    let mut last_semicolon: Option<usize> = None;
    let mut paren_depth = 0i32;
    let mut in_string: Option<char> = None;

    while i < end {
        let c = chars[i];

        if let Some(quote) = in_string {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == quote {
                in_string = None;
            }
            i += 1;
            continue;
        }

        if c == '\'' || c == '"' {
            in_string = Some(c);
            i += 1;
            continue;
        }

        if is_comment_start(chars, i, end) {
            let cend = skip_comment(chars, i, end);
            if decl_start.is_none() {
                // A comment immediately after a declaration (same line) is
                // that declaration's evidence comment.
                let gap_start = last_semicolon.map_or(start, |s| s + 1);
                let gap: String = chars[gap_start..i].iter().collect();
                if last_semicolon.is_some() && !gap.contains('\n') {
                    let close = cend.saturating_sub(2).max(i + 2);
                    let text: String = chars[i + 2..close.min(end)].iter().collect();
                    if let Some(token) = tokens.last_mut() {
                        append_comment(token, &text);
                    }
                }
            }
            i = cend;
            continue;
        }

        match c {
            '(' => {
                paren_depth += 1;
                if decl_start.is_none() {
                    decl_start = Some(i);
                }
                i += 1;
            }
            ')' => {
                if paren_depth > 0 {
                    paren_depth -= 1;
                }
                i += 1;
            }
            ';' if paren_depth == 0 => {
                if let Some(s) = decl_start {
                    if let Some(token) = parse_segment(&chars[s..i], theme) {
                        tokens.push(token);
                    }
                }
                last_semicolon = Some(i);
                decl_start = None;
                i += 1;
            }
            ch if ch.is_whitespace() && decl_start.is_none() => {
                i += 1;
            }
            _ => {
                if decl_start.is_none() {
                    decl_start = Some(i);
                }
                i += 1;
            }
        }
    }

    if let Some(s) = decl_start {
        if let Some(token) = parse_segment(&chars[s..end], theme) {
            tokens.push(token);
        }
    }

    tokens
}

fn parse_segment(segment: &[char], theme: TokenTheme) -> Option<CssToken> {
    let raw: String = segment.iter().collect();
    let colon = raw.find(':')?;
    let name = raw[..colon].trim();
    if !name.starts_with("--") || name.len() <= 2 {
        return None;
    }

    let (value, comments) = extract_comments(&raw[colon + 1..]);
    let value = normalize_value(&value);
    if value.is_empty() {
        return None;
    }

    Some(CssToken {
        name: name.to_string(),
        value,
        comment: if comments.is_empty() {
            None
        } else {
            Some(comments.join(" "))
        },
        theme,
    })
}

fn extract_comments(input: &str) -> (String, Vec<String>) {
    let mut value = String::with_capacity(input.len());
    let mut comments = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if is_comment_start(&chars, i, chars.len()) {
            let end = skip_comment(&chars, i, chars.len());
            let close = end.saturating_sub(2).max(i + 2);
            let text: String = chars[i + 2..close.min(chars.len())].iter().collect();
            let text = text.trim();
            if !text.is_empty() {
                comments.push(text.to_string());
            }
            i = end;
        } else {
            value.push(chars[i]);
            i += 1;
        }
    }
    (value, comments)
}

fn normalize_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut pending_space = false;
    let mut in_string: Option<char> = None;
    let mut escaped = false;

    for c in input.chars() {
        if let Some(quote) = in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                in_string = None;
            }
            continue;
        }

        if c == '\'' || c == '"' {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            in_string = Some(c);
            out.push(c);
            continue;
        }

        if c.is_whitespace() {
            pending_space = true;
            continue;
        }

        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(c);
    }

    out.trim().to_string()
}

fn sanitize_comment(comment: &str) -> String {
    comment.replace("*/", "* /").trim().to_string()
}

fn render_entry(out: &mut String, entry: &TokenEntry) {
    out.push_str("  ");
    out.push_str(&entry.name);
    out.push_str(": ");
    out.push_str(&entry.value);
    out.push(';');
    if let Some(comment) = &entry.comment {
        let comment = sanitize_comment(comment);
        if !comment.is_empty() {
            out.push_str(" /* ");
            out.push_str(&comment);
            out.push_str(" */");
        }
    }
    out.push('\n');
}

fn render_section(out: &mut String, heading: &str, entries: impl Iterator<Item = TokenEntry>) {
    let entries: Vec<TokenEntry> = entries.collect();
    if entries.is_empty() {
        return;
    }
    out.push_str("  /* ");
    out.push_str(heading);
    out.push_str(" */\n");
    for entry in &entries {
        render_entry(out, entry);
    }
}

fn structural_entry<'a>(agg: &'a AggregatedTokens, name: &str) -> Option<&'a TokenEntry> {
    agg.structural.iter().find(|t| t.name == name)
}

fn render_theme_body(out: &mut String, agg: &AggregatedTokens, include_structural: bool) {
    // Color: always include the structural transparent token in the light theme.
    out.push_str("  /* color */\n");
    if include_structural {
        if let Some(token) = structural_entry(agg, "--color-transparent") {
            render_entry(out, token);
        } else {
            out.push_str("  --color-transparent: transparent; /* structural zero */\n");
        }
    }
    for entry in &agg.accents {
        render_entry(out, entry);
    }
    for entry in &agg.neutrals {
        render_entry(out, entry);
    }

    render_section(out, "type — families", agg.fonts.iter().cloned());
    render_section(out, "type — weights", agg.font_weights.iter().cloned());
    render_section(out, "type — scale", agg.font_sizes.iter().cloned());

    // Spacing: the light theme always carries the structural zero.
    let mut spacing: Vec<TokenEntry> = Vec::new();
    if include_structural {
        if let Some(token) = structural_entry(agg, "--space-0") {
            spacing.push(token.clone());
        } else {
            spacing.push(TokenEntry {
                name: "--space-0".into(),
                value: "0px".into(),
                count: 0,
                category: "space".into(),
                comment: Some("structural zero".into()),
            });
        }
    }
    spacing.extend(
        agg.spacing
            .iter()
            .filter(|t| !(include_structural && t.name == "--space-0"))
            .cloned(),
    );
    render_section(
        out,
        "spacing (de-facto observed scale)",
        spacing.into_iter(),
    );

    render_section(out, "radius", agg.radii.iter().cloned());
    render_section(out, "elevation", agg.shadows.iter().cloned());
    render_section(out, "motion", agg.motions.iter().cloned());
}

/// Render a complete `tokens.css` document, including a dark block when the
/// aggregate carries one.
pub fn render_tokens_css(agg: &AggregatedTokens) -> String {
    let src = if agg.meta.url.trim().is_empty() {
        "harvest"
    } else {
        agg.meta.url.trim()
    };
    let date = if agg.meta.harvested_at.trim().is_empty() {
        "unknown time"
    } else {
        agg.meta.harvested_at.trim()
    };

    let mut out = String::new();
    out.push_str(&format!(
        "/* tokens.css — generated by loom from {src} on {date}\n"
    ));
    out.push_str("   Provisional names (accent-1, neutral-2, ...) are placeholders.\n");
    out.push_str("   Rename to roles (--color-primary etc.) — check compares values,\n");
    out.push_str("   not names, and the counts below are observed uses. */\n\n");
    out.push_str(":root {\n");
    render_theme_body(&mut out, agg, true);
    out.push_str("}\n");

    if let Some(dark) = &agg.dark {
        out.push('\n');
        out.push_str(&render_dark_block(dark));
    }

    out
}

fn render_dark_block(dark: &AggregatedTokens) -> String {
    let mut out = String::new();
    out.push_str("[data-theme=\"dark\"] {\n");
    render_theme_body(&mut out, dark, false);
    out.push_str("}\n");
    out
}

fn entry_json(entry: &TokenEntry) -> Value {
    let mut obj = Map::new();
    obj.insert("name".into(), Value::String(entry.name.clone()));
    obj.insert("value".into(), Value::String(entry.value.clone()));
    obj.insert("uses".into(), Value::from(entry.count));
    obj.insert("count".into(), Value::from(entry.count));
    obj.insert("category".into(), Value::String(entry.category.clone()));
    if let Some(comment) = &entry.comment {
        obj.insert("comment".into(), Value::String(comment.clone()));
    }
    Value::Object(obj)
}

fn entries_json(entries: &[TokenEntry]) -> Value {
    Value::Array(entries.iter().map(entry_json).collect())
}

fn tokens_json(agg: &AggregatedTokens, include_dark: bool) -> Value {
    let colors: Vec<TokenEntry> = agg.colors().cloned().collect();
    let mut obj = Map::new();
    obj.insert(
        "meta".into(),
        serde_json::to_value(&agg.meta).unwrap_or(Value::Null),
    );
    obj.insert("colors".into(), entries_json(&colors));
    obj.insert("accents".into(), entries_json(&agg.accents));
    obj.insert("neutrals".into(), entries_json(&agg.neutrals));
    obj.insert("fonts".into(), entries_json(&agg.fonts));
    obj.insert("fontSizes".into(), entries_json(&agg.font_sizes));
    obj.insert("fontWeights".into(), entries_json(&agg.font_weights));
    obj.insert("radii".into(), entries_json(&agg.radii));
    obj.insert("spacing".into(), entries_json(&agg.spacing));
    obj.insert("shadows".into(), entries_json(&agg.shadows));
    obj.insert("motions".into(), entries_json(&agg.motions));
    obj.insert("structural".into(), entries_json(&agg.structural));
    obj.insert(
        "dark".into(),
        if include_dark {
            agg.dark
                .as_deref()
                .map(|dark| tokens_json(dark, false))
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    Value::Object(obj)
}

/// Machine index for an aggregate: values, categories, frequencies, dark tokens.
pub fn render_tokens_json(agg: &AggregatedTokens) -> Value {
    tokens_json(agg, true)
}

fn token_json(token: &CssToken) -> Value {
    let mut obj = Map::new();
    obj.insert("name".into(), Value::String(token.name.clone()));
    obj.insert("value".into(), Value::String(token.value.clone()));
    obj.insert(
        "theme".into(),
        Value::String(token.theme.as_str().to_string()),
    );
    if let Some(comment) = &token.comment {
        obj.insert("comment".into(), Value::String(comment.clone()));
    }
    Value::Object(obj)
}

fn tokens_of_theme(tokens: &[CssToken]) -> Value {
    Value::Array(tokens.iter().map(token_json).collect())
}

fn map_json(map: &BTreeMap<String, String>) -> Value {
    let mut obj = Map::new();
    for (key, value) in map {
        obj.insert(key.clone(), Value::String(value.clone()));
    }
    Value::Object(obj)
}

/// Machine index for a parsed CSS document.
pub fn token_doc_to_json(doc: &TokenDocument) -> Value {
    let mut obj = Map::new();
    obj.insert("count".into(), Value::from(doc.count()));
    obj.insert("hasDark".into(), Value::Bool(doc.has_dark()));
    obj.insert("light".into(), tokens_of_theme(&doc.light));
    obj.insert("dark".into(), tokens_of_theme(&doc.dark));
    obj.insert("lightMap".into(), map_json(&doc.light_map()));
    obj.insert("darkMap".into(), map_json(&doc.dark_map()));
    if let Some(header) = &doc.header_comment {
        obj.insert("headerComment".into(), Value::String(header.clone()));
    }
    Value::Object(obj)
}

/// Remove top-level dark rule blocks from a CSS document, returning the rest
/// verbatim. Recognizes `[data-theme="dark"]`, `.dark`, and dark media queries.
fn remove_dark_blocks(css: &str) -> String {
    let chars: Vec<char> = css.chars().collect();
    let end = chars.len();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;

    while i < end {
        while i < end && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= end {
            break;
        }
        if is_comment_start(&chars, i, end) {
            i = skip_comment(&chars, i, end);
            continue;
        }

        let prelude_start = i;
        let mut terminator = None;
        while i < end {
            if is_comment_start(&chars, i, end) {
                i = skip_comment(&chars, i, end);
                continue;
            }
            match chars[i] {
                '{' => {
                    terminator = Some('{');
                    break;
                }
                ';' => {
                    terminator = Some(';');
                    break;
                }
                '}' => {
                    terminator = Some('}');
                    break;
                }
                '\'' | '"' => i = skip_string(&chars, i, end),
                _ => i += 1,
            }
        }

        match terminator {
            Some(';') => i += 1,
            Some('}') => i += 1,
            Some('{') => {
                let Some(close) = find_block_end(&chars, i, end) else {
                    break;
                };
                let selector: String = chars[prelude_start..i].iter().collect();
                let selector = selector.trim();
                if selector_is_dark(selector) || selector_is_dark_media(selector) {
                    ranges.push((prelude_start, close + 1));
                }
                i = close + 1;
            }
            _ => break,
        }
    }

    let mut out = String::new();
    let mut cursor = 0;
    for (start, stop) in ranges {
        out.extend(&chars[cursor..start]);
        cursor = stop;
    }
    out.extend(&chars[cursor..]);
    out.trim_end().to_string()
}

/// Preserve the existing light `:root` block verbatim and insert/replace the
/// `[data-theme="dark"]` block.
pub fn merge_dark_tokens_css(existing_light_css: &str, dark_agg: &AggregatedTokens) -> String {
    let preserved = remove_dark_blocks(existing_light_css);
    let dark = render_dark_block(dark_agg);
    if preserved.trim().is_empty() {
        dark
    } else {
        format!("{preserved}\n\n{dark}")
    }
}

/// `name` with its leading `--`, or `None` when it cannot name a token.
pub fn token_name(name: &str) -> Option<String> {
    let name = normalize_token_name(name);
    crate::core::styleguide::is_safe_var_name(&name).then_some(name)
}

fn normalize_token_name(name: &str) -> String {
    let trimmed = name.trim();
    if let Some(rest) = trimmed.strip_prefix("--") {
        format!("--{rest}")
    } else {
        format!("--{trimmed}")
    }
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Replace `name` in `haystack` where it is a complete custom-property token.
fn replace_name(haystack: &str, name: &str, replacement: &str) -> (String, usize) {
    if name.is_empty() || name == replacement {
        return (haystack.to_string(), 0);
    }

    let mut out = String::with_capacity(haystack.len());
    let mut cursor = 0;
    let mut count = 0;

    for (pos, found) in haystack.match_indices(name) {
        let before_ok = haystack[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !is_name_char(c));
        let after_pos = pos + found.len();
        let after_ok = haystack[after_pos..]
            .chars()
            .next()
            .is_none_or(|c| !is_name_char(c));
        if !before_ok || !after_ok {
            continue;
        }
        out.push_str(&haystack[cursor..pos]);
        out.push_str(replacement);
        cursor = after_pos;
        count += 1;
    }

    if count == 0 {
        return (haystack.to_string(), 0);
    }
    out.push_str(&haystack[cursor..]);
    (out, count)
}

/// Rename a custom property in CSS, covering declarations *and* `var(--x)`
/// references. Names are normalized with or without their leading `--`.
pub fn rename_token_in_css(css: &str, old_name: &str, new_name: &str) -> (String, usize) {
    let old = normalize_token_name(old_name);
    let new = normalize_token_name(new_name);
    replace_name(css, &old, &new)
}

fn rename_json_value(value: &mut Value, old: &str, new: &str, count: &mut usize) {
    match value {
        Value::Object(map) => {
            let old_map = std::mem::take(map);
            for (key, mut child) in old_map {
                let renamed_key = if key == old {
                    Some(new.to_string())
                } else {
                    None
                };
                let (key, extra_changes) = match renamed_key {
                    Some(new_key) => {
                        *count += 1;
                        (new_key, 0)
                    }
                    None => (key, 0),
                };
                *count += extra_changes;
                rename_json_value(&mut child, old, new, count);
                map.insert(key, child);
            }
        }
        Value::Array(items) => {
            for item in items {
                rename_json_value(item, old, new, count);
            }
        }
        Value::String(text) => {
            if text == old {
                *count += 1;
                *text = new.to_string();
            } else if text.contains(old) {
                let (replaced, n) = replace_name(text, old, new);
                if n > 0 {
                    *count += n;
                    *text = replaced;
                }
            }
        }
        _ => {}
    }
}

/// Rename a token throughout a JSON index (keys and string values/references).
pub fn rename_token_in_json(json: &mut Value, old_name: &str, new_name: &str) -> usize {
    let old = normalize_token_name(old_name);
    let new = normalize_token_name(new_name);
    let old_bare = old.trim_start_matches("--").to_string();
    let new_bare = new.trim_start_matches("--").to_string();

    let mut count = 0;
    rename_json_value(json, &old, &new, &mut count);

    // Also handle bare-name keys/values (`"color-text"`).
    let mut bare_count = 0;
    rename_json_value(json, &old_bare, &new_bare, &mut bare_count);
    count + bare_count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::aggregate::{build_tokens, Harvest};
    use serde_json::json;

    fn sample_harvest() -> Harvest {
        serde_json::from_str(include_str!("../../tests/fixtures/harvest.sample.json"))
            .expect("fixture deserializes")
    }

    fn sample_agg() -> AggregatedTokens {
        build_tokens(&sample_harvest())
    }

    #[test]
    fn a_selector_that_excludes_dark_is_light() {
        for (selector, dark) in [
            (":root:not([data-theme=dark])", false),
            (
                "[data-theme=light], :root:not([data-theme=\"dark\"])",
                false,
            ),
            (":root:NOT(.dark)", false),
            (":root:not(:is(.dark, .dim))", false),
            (".dark:not(.dim)", true),
            (":root:not(.light).dark", true),
            (":root:is(.dark, .dim)", true),
            (".darkest", false),
        ] {
            assert_eq!(selector_is_dark(selector), dark, "{selector}");
        }
        // Merging a dark theme replaces dark blocks only.
        let light = ":root:not([data-theme=dark]) { --a: 1px; }";
        assert_eq!(remove_dark_blocks(light), light);
    }

    #[test]
    fn walking_visits_rules_with_their_conditions_in_order() {
        let css = "/* a */ :root { --a: 1px; } @layer base { @media print { .dark { --b: 2px; --c: 3px } } } p { color: red }";
        let mut steps = Vec::new();
        let doc = walk_tokens_css(css, &mut |step| {
            steps.push(match step {
                TokenStep::Enter(prelude) => format!("{prelude} {{"),
                TokenStep::Leave => "}".into(),
                TokenStep::Rule(selector, tokens) => format!("{selector} {}", tokens.len()),
            });
        });
        let expected = [
            ":root 1",
            "@layer base {",
            "@media print {",
            ".dark 2",
            "}",
            "}",
            "p 0",
        ];
        assert_eq!(steps, expected);
        assert_eq!(doc, parse_tokens_css(css));
    }

    #[test]
    fn render_tokens_css_carries_evidence_and_structural_zeros() {
        let agg = sample_agg();
        let css = render_tokens_css(&agg);
        assert!(css.contains("--color-accent-1: #635bff; /* 87 uses */"));
        assert!(css.contains(":root {"));
        assert!(css.contains("--type-2: 14px;"));
        assert!(css.contains("--space-0: 0px;"));
        assert!(css.contains("--color-transparent: transparent;"));
        assert!(css.to_lowercase().contains("provisional"));
        assert!(css.contains("--font-weight-1: 400; /* 260 uses */"));
    }

    #[test]
    fn roundtrip_generated_css() {
        let agg = sample_agg();
        let css = render_tokens_css(&agg);
        let doc = parse_tokens_css(&css);

        assert!(!doc.has_dark());
        let expected = agg.accents.len()
            + agg.neutrals.len()
            + agg.fonts.len()
            + agg.font_weights.len()
            + agg.font_sizes.len()
            + agg.spacing.len()
            + agg.radii.len()
            + agg.shadows.len()
            + agg.motions.len()
            + agg.structural.len();
        assert_eq!(doc.count(), expected, "css=\n{css}");

        let map = doc.light_map();
        assert_eq!(
            map.get("--color-accent-1").map(String::as_str),
            Some("#635bff")
        );
        assert_eq!(map.get("--type-2").map(String::as_str), Some("14px"));
        assert_eq!(map.get("--space-0").map(String::as_str), Some("0px"));
        assert_eq!(
            map.get("--color-transparent").map(String::as_str),
            Some("transparent")
        );

        let accent = doc
            .light
            .iter()
            .find(|t| t.name == "--color-accent-1")
            .unwrap();
        assert_eq!(accent.comment.as_deref(), Some("87 uses"));
        assert_eq!(accent.theme, TokenTheme::Light);
        assert!(doc
            .header_comment
            .as_deref()
            .unwrap()
            .contains("tokens.css"));
    }

    #[test]
    fn render_and_parse_dark_block_without_clobbering_light() {
        let mut agg = sample_agg();
        let light_count = agg.accents.len() + agg.neutrals.len();

        let mut dark = build_tokens(&Harvest {
            colors: vec![("rgb(1, 2, 3)".into(), 50)],
            ..Harvest::default()
        });
        dark.dark = None;
        agg.dark = Some(Box::new(dark));

        let css = render_tokens_css(&agg);
        assert!(css.contains(":root {"));
        assert!(css.contains("[data-theme=\"dark\"] {"));

        let doc = parse_tokens_css(&css);
        assert!(doc.has_dark());
        assert_eq!(
            doc.light.len(),
            light_count
                + agg.fonts.len()
                + agg.font_weights.len()
                + agg.font_sizes.len()
                + agg.spacing.len()
                + agg.radii.len()
                + agg.shadows.len()
                + agg.motions.len()
                + agg.structural.len()
        );
        assert_eq!(
            doc.dark_map().get("--color-neutral-0").map(String::as_str),
            Some("#010203")
        );
        // light accent survived
        assert_eq!(
            doc.light_map().get("--color-accent-1").map(String::as_str),
            Some("#635bff")
        );
    }

    #[test]
    fn parses_penny_style_tokens_with_arbitrary_prefixes() {
        let css = r#"
/* Penny design system — tokens.css
   Source of truth. */
:root {
  /* ---- Brand palette ---- */
  --color-text: #35333a;            /* PennyColors.TEXT — default ink */
  --ink-primary: #35333a;           /* ink alias */
  --surface-subtle: #f9f5f2;
  --type-h1: 28px;                  /* weight 700 */
  --space-5: 8px;
  --radius-card: 16px;
  --elevation-1dp: 0 1px 2px rgba(53, 51, 58, 0.08);   /* CardDefaults 1.dp */
  --border-hairline: 1px;           /* option borders */
}
"#;
        let doc = parse_tokens_css(css);
        assert!(!doc.has_dark());
        assert_eq!(doc.light.len(), 8);
        let map = doc.light_map();
        assert_eq!(map.get("--color-text").map(String::as_str), Some("#35333a"));
        assert_eq!(
            map.get("--ink-primary").map(String::as_str),
            Some("#35333a")
        );
        assert_eq!(
            map.get("--surface-subtle").map(String::as_str),
            Some("#f9f5f2")
        );
        assert_eq!(map.get("--type-h1").map(String::as_str), Some("28px"));
        assert_eq!(map.get("--space-5").map(String::as_str), Some("8px"));
        assert_eq!(map.get("--radius-card").map(String::as_str), Some("16px"));
        assert_eq!(
            map.get("--elevation-1dp").map(String::as_str),
            Some("0 1px 2px rgba(53, 51, 58, 0.08)")
        );
        assert_eq!(
            map.get("--border-hairline").map(String::as_str),
            Some("1px")
        );

        let elevation = doc
            .light
            .iter()
            .find(|t| t.name == "--elevation-1dp")
            .unwrap();
        assert_eq!(elevation.comment.as_deref(), Some("CardDefaults 1.dp"));
        assert!(doc
            .header_comment
            .as_deref()
            .unwrap()
            .contains("Penny design system"));
    }

    #[test]
    fn parses_dark_selector_variants_and_media_query() {
        let css = r#"
:root { --color-bg: #ffffff; }
.dark { --color-bg: #000000; }
[data-theme="dark"] { --color-text: #eeeeee; }
@media (prefers-color-scheme: dark) {
  :root { --color-border: #222222; }
}
"#;
        let doc = parse_tokens_css(css);
        assert_eq!(doc.light.len(), 1);
        assert!(doc.has_dark());
        assert_eq!(doc.dark.len(), 3);
        let dark = doc.dark_map();
        assert_eq!(dark.get("--color-bg").map(String::as_str), Some("#000000"));
        assert_eq!(
            dark.get("--color-text").map(String::as_str),
            Some("#eeeeee")
        );
        assert_eq!(
            dark.get("--color-border").map(String::as_str),
            Some("#222222")
        );
    }

    #[test]
    fn merge_dark_preserves_light_root_and_replaces_old_dark() {
        let light = "/* tokens.css */\n:root {\n  --color-bg: #ffffff;\n  --color-text: #111111;\n}\n\n[data-theme=\"dark\"] {\n  --color-bg: #000000;\n}\n";
        let dark_agg = build_tokens(&Harvest {
            colors: vec![("rgb(1, 2, 3)".into(), 50)],
            ..Harvest::default()
        });

        let merged = merge_dark_tokens_css(light, &dark_agg);
        assert!(merged.contains(":root {\n  --color-bg: #ffffff;\n  --color-text: #111111;\n}"));
        assert!(merged.contains("[data-theme=\"dark\"] {"));
        assert!(merged.contains("--color-neutral-0: #010203;"));
        assert!(!merged.contains("--color-bg: #000000"));
        assert_eq!(merged.matches("[data-theme=\"dark\"]").count(), 1);
    }

    #[test]
    fn rename_css_declarations_and_var_references() {
        let css = ":root {\n  --color-primary: #635bff;\n  --color-primary-muted: #cccccc;\n}\n.btn { color: var(--color-primary); background: var(--color-primary-muted); }\n";
        let (out, count) = rename_token_in_css(css, "--color-primary", "--color-brand");
        assert_eq!(count, 2, "{out}");
        assert!(out.contains("--color-brand: #635bff;"));
        assert!(out.contains("var(--color-brand)"));
        // the longer token is untouched
        assert!(out.contains("--color-primary-muted: #cccccc;"));
        assert!(out.contains("var(--color-primary-muted)"));
        assert!(!out.contains("--color-primary:"));

        // Names without the leading -- are accepted too.
        let (out2, count2) = rename_token_in_css(css, "color-primary", "color-brand");
        assert_eq!(count2, 2);
        assert_eq!(out2, out);
    }

    #[test]
    fn rename_json_keys_and_references() {
        let mut value = json!({
            "--color-primary": "#635bff",
            "colors": [
                {"name": "--color-primary", "value": "#635bff", "ref": "var(--color-primary)"}
            ],
            "font": "color-primary"
        });
        let count = rename_token_in_json(&mut value, "color-primary", "color-brand");
        assert_eq!(count, 4);
        assert_eq!(
            value.get("--color-brand").and_then(Value::as_str),
            Some("#635bff")
        );
        assert!(value.get("--color-primary").is_none());
        assert_eq!(value["colors"][0]["name"].as_str(), Some("--color-brand"));
        assert_eq!(
            value["colors"][0]["ref"].as_str(),
            Some("var(--color-brand)")
        );
        assert_eq!(value["font"].as_str(), Some("color-brand"));
    }

    #[test]
    fn token_json_indexes_include_dark() {
        let mut agg = sample_agg();
        agg.dark = Some(Box::new(build_tokens(&Harvest {
            colors: vec![("rgb(1, 2, 3)".into(), 50)],
            ..Harvest::default()
        })));
        let index = render_tokens_json(&agg);
        assert!(index["dark"].is_object());
        assert!(!index["colors"].as_array().unwrap().is_empty());
        assert_eq!(
            index["colors"][0]["name"].as_str(),
            Some("--color-accent-1")
        );
        assert_eq!(index["colors"][0]["uses"].as_u64(), Some(87));
        assert_eq!(index["structural"][0]["name"].as_str(), Some("--space-0"));

        let doc = parse_tokens_css(&render_tokens_css(&agg));
        let doc_json = token_doc_to_json(&doc);
        assert_eq!(doc_json["hasDark"].as_bool(), Some(true));
        assert!(doc_json["darkMap"]["--color-neutral-0"].is_string());
        assert_eq!(
            doc_json["lightMap"]["--color-accent-1"].as_str(),
            Some("#635bff")
        );
    }
}
