//! Codebase token extraction.
//!
//! Pure text-in / tokens-out extractors for the five formats loom understands:
//!
//! 1. CSS / SCSS custom properties (`:root` = light, `[data-theme="dark"]` /
//!    `.dark` = dark).
//! 2. Style Dictionary / W3C Design Tokens JSON (`value` / `$value` leaves).
//! 3. Tailwind config literals (`colors`, `spacing`, `borderRadius`,
//!    `fontSize`).
//! 4. Jetpack Compose Kotlin colour/radius/dp/sp literals.
//! 5. Flutter Dart colour/radius/inset/font-size literals.
//!
//! No filesystem access happens here; [`extract_from_files`] takes the file
//! name/content pairs a caller already read.

use std::collections::{BTreeMap, BTreeSet};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::core::diff::{token_category, value_category};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ExtractedCodeToken {
    pub name: String,
    pub value: String,
    /// One of `color`, `space`, `radius`, `type`, `shadow`, `other`.
    pub category: String,
    pub source_file: String,
    /// `light` or `dark`.
    pub theme: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeExtractionResult {
    pub tokens: Vec<ExtractedCodeToken>,
    pub sources_scanned: usize,
    pub formats_detected: Vec<String>,
}

#[derive(Debug)]
struct RawToken {
    name: String,
    value: String,
    category: &'static str,
    theme: &'static str,
}

/// Extract tokens from a single source file.
pub fn extract_from_source(filename: &str, content: &str) -> CodeExtractionResult {
    let (format, raw) = extract_file(filename, content);
    let mut result = CodeExtractionResult {
        tokens: Vec::new(),
        sources_scanned: 1,
        formats_detected: format
            .map(|name| vec![name.to_string()])
            .unwrap_or_default(),
    };
    result.tokens = finish_tokens(raw, filename);
    result
}

/// Alias for [`extract_from_source`] for callers that read more naturally with
/// a verb-first name.
pub fn extract_source(filename: &str, content: &str) -> CodeExtractionResult {
    extract_from_source(filename, content)
}

/// Extract tokens from many files, deduplicating by `(name, theme)`.
pub fn extract_from_files(files: &[(String, String)]) -> CodeExtractionResult {
    let mut result = CodeExtractionResult {
        tokens: Vec::new(),
        sources_scanned: files.len(),
        formats_detected: Vec::new(),
    };
    let mut raw = Vec::new();
    let mut formats: Vec<&'static str> = Vec::new();

    for (filename, content) in files {
        let (format, mut tokens) = extract_file(filename, content);
        if let Some(format) = format {
            if !formats.contains(&format) {
                formats.push(format);
            }
        }
        raw.append(&mut tokens);
    }

    result.tokens = finish_tokens(raw, "");
    result.formats_detected = formats.into_iter().map(str::to_string).collect();
    result
}

/// Render a canonical `tokens.css` for an extraction result.
///
/// Structural zeros (`--space-0`, `--color-transparent`) are always emitted so
/// the strict gate's zero policy has something to validate against.
pub fn render_extracted_tokens_css(result: &CodeExtractionResult, origin: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "/* tokens.css — extracted by loom from {} */\n",
        sanitize_comment(origin)
    ));
    out.push_str("/* Generated file — edit tokens through loom, not by hand. */\n");

    let light: Vec<&ExtractedCodeToken> = result
        .tokens
        .iter()
        .filter(|token| token.theme != "dark")
        .collect();
    let dark: Vec<&ExtractedCodeToken> = result
        .tokens
        .iter()
        .filter(|token| token.theme == "dark")
        .collect();

    let mut light_entries = collect_entries(&light);
    light_entries
        .entry("--space-0".to_string())
        .or_insert(("0px".to_string(), "space".to_string()));
    light_entries
        .entry("--color-transparent".to_string())
        .or_insert(("transparent".to_string(), "color".to_string()));
    render_block(&mut out, ":root", light_entries);

    if !dark.is_empty() {
        out.push('\n');
        render_block(&mut out, "[data-theme=\"dark\"]", collect_entries(&dark));
    }

    out
}

fn extract_file(filename: &str, content: &str) -> (Option<&'static str>, Vec<RawToken>) {
    let lower = filename.to_ascii_lowercase();
    let basename = lower.rsplit(['/', '\\']).next().unwrap_or(lower.as_str());

    if basename.starts_with("tailwind.config.")
        && (lower.ends_with(".js")
            || lower.ends_with(".ts")
            || lower.ends_with(".cjs")
            || lower.ends_with(".mjs"))
    {
        (Some("tailwind"), extract_tailwind(content, filename))
    } else if lower.ends_with(".css") || lower.ends_with(".scss") {
        (Some("css"), extract_css(content))
    } else if lower.ends_with(".json") {
        (
            Some("style-dictionary"),
            extract_style_dictionary(content, filename),
        )
    } else if lower.ends_with(".kt") {
        (Some("compose"), extract_compose(content, filename))
    } else if lower.ends_with(".dart") {
        (Some("flutter"), extract_flutter(content, filename))
    } else {
        (None, Vec::new())
    }
}

fn finish_tokens(raw: Vec<RawToken>, source_file: &str) -> Vec<ExtractedCodeToken> {
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut tokens = Vec::new();

    for token in raw {
        if !is_valid_token_name(&token.name) {
            continue;
        }
        let key = (token.name.clone(), token.theme.to_string());
        if !seen.insert(key) {
            continue;
        }
        tokens.push(ExtractedCodeToken {
            name: token.name,
            value: token.value,
            category: token.category.to_string(),
            source_file: source_file.to_string(),
            theme: token.theme.to_string(),
        });
    }

    tokens.sort_by(|left, right| {
        theme_rank(&left.theme)
            .cmp(&theme_rank(&right.theme))
            .then_with(|| category_rank(&left.category).cmp(&category_rank(&right.category)))
            .then_with(|| left.name.cmp(&right.name))
    });
    tokens
}

fn classify(name: &str, value: &str) -> &'static str {
    let by_name = token_category(name);
    if by_name == "other" {
        value_category(value)
    } else {
        by_name
    }
}

fn theme_for_name(name: &str, filename: &str) -> &'static str {
    let name = name.to_ascii_lowercase();
    let filename = filename.to_ascii_lowercase();
    if name.contains("dark") || filename.contains("dark") {
        "dark"
    } else {
        "light"
    }
}

fn is_valid_token_name(name: &str) -> bool {
    name.starts_with("--")
        && name.len() > 2
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Convert `fooBarBaz` / `foo_bar` / `foo.bar` into `foo-bar-baz`.
pub fn to_kebab_case(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();

    for (index, character) in chars.iter().copied().enumerate() {
        if character.is_ascii_uppercase() {
            let previous = if index > 0 {
                Some(chars[index - 1])
            } else {
                None
            };
            let next = chars.get(index + 1).copied();
            let boundary = index > 0
                && (previous.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                    || (previous.is_some_and(|c| c.is_ascii_uppercase())
                        && next.is_some_and(|c| c.is_ascii_lowercase())));
            if boundary {
                out.push('-');
            }
            out.push(character.to_ascii_lowercase());
        } else if character.is_ascii_alphanumeric() || character == '-' {
            out.push(character.to_ascii_lowercase());
        } else {
            out.push('-');
        }
    }

    collapse_dashes(&out)
}

fn collapse_dashes(input: &str) -> String {
    input
        .split('-')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Normalise an extracted identifier into a CSS custom-property name and add a
/// category prefix (`color`, `space`, …) unless it is already present.
pub fn normalize_token_name(raw: &str, prefix: &str) -> String {
    let base = raw.trim().trim_start_matches('-');
    let kebab = to_kebab_case(base);
    let prefix = prefix.trim().trim_matches('-').to_ascii_lowercase();

    if kebab.is_empty() {
        if prefix.is_empty() {
            return "--token".to_string();
        }
        return format!("--{prefix}");
    }

    if prefix.is_empty()
        || kebab == prefix
        || kebab.starts_with(&format!("{prefix}-"))
        || kebab.starts_with(&format!("{}s-", prefix))
    {
        format!("--{kebab}")
    } else {
        format!("--{prefix}-{kebab}")
    }
}

fn strip_prefix<'a>(name: &'a str, prefixes: &[&str]) -> &'a str {
    for prefix in prefixes {
        if let Some(rest) = name.strip_prefix(&format!("{prefix}-")) {
            if !rest.is_empty() {
                return rest;
            }
        }
        if name == *prefix {
            return name;
        }
    }
    name
}

#[derive(Debug)]
struct CssBlock<'a> {
    chain: Vec<String>,
    body: &'a str,
}

fn extract_css(content: &str) -> Vec<RawToken> {
    let cleaned = strip_css_comments(content);
    let declaration_re = static_regex!(r"(--[A-Za-z0-9_-]+)\s*:\s*([^;{}]+);?");
    let mut tokens = Vec::new();

    for block in scan_css_blocks(&cleaned) {
        let dark = block.chain.iter().any(|selector| {
            let lower = selector.to_ascii_lowercase();
            lower.contains("[data-theme=\"dark\"]")
                || lower.contains("[data-theme='dark']")
                || lower.contains("data-theme=dark")
                || lower.contains(".dark")
                || lower.contains("prefers-color-scheme: dark")
                || lower.contains("prefers-color-scheme:dark")
        });
        let root = block
            .chain
            .iter()
            .any(|selector| selector.contains(":root"));
        if !root && !dark {
            continue;
        }

        let body = strip_nested_blocks(block.body);
        for capture in declaration_re.captures_iter(&body) {
            let name = normalize_token_name(&capture[1], "");
            let value = clean_css_value(&capture[2]);
            if value.is_empty() {
                continue;
            }
            let theme = if dark { "dark" } else { "light" };
            let category = classify(&name, &value);
            tokens.push(RawToken {
                name,
                value,
                category,
                theme,
            });
        }
    }

    // SCSS files occasionally carry a "dark" marker in the file name, but the
    // block scanner already attributes theme from selectors/at-rules.
    tokens
}

fn scan_css_blocks(text: &str) -> Vec<CssBlock<'_>> {
    let mut blocks = Vec::new();
    let mut stack: Vec<(String, usize)> = Vec::new();
    let mut prelude_start = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut index = 0usize;

    while index < chars.len() {
        let (byte_index, character) = chars[index];

        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            index += 1;
            continue;
        }

        if character == '/' && chars.get(index + 1).is_some_and(|(_, c)| *c == '*') {
            // Comments were stripped before scanning, but stay defensive.
            index += 1;
            continue;
        }

        match character {
            '"' | '\'' => quote = Some(character),
            '{' => {
                let prelude = text[prelude_start..byte_index].trim();
                let selector = prelude
                    .rsplit(';')
                    .next()
                    .unwrap_or(prelude)
                    .trim()
                    .to_string();
                stack.push((selector, byte_index + 1));
                prelude_start = byte_index + 1;
            }
            '}' => {
                if let Some((selector, body_start)) = stack.pop() {
                    let mut chain: Vec<String> =
                        stack.iter().map(|(selector, _)| selector.clone()).collect();
                    chain.push(selector);
                    blocks.push(CssBlock {
                        chain,
                        body: &text[body_start..byte_index],
                    });
                }
                prelude_start = byte_index + 1;
            }
            ';' => {
                prelude_start = byte_index + 1;
            }
            _ => {}
        }
        index += 1;
    }

    blocks
}

fn strip_css_comments(content: &str) -> String {
    let comment_re = static_regex!(r"(?s)/\*.*?\*/");
    comment_re.replace_all(content, " ").into_owned()
}

/// Remove nested `{ ... }` blocks from a declaration body while preserving
/// top-level declarations (and braces inside strings).
fn strip_nested_blocks(body: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for character in body.chars() {
        if let Some(active) = quote {
            if depth == 0 {
                out.push(character);
            }
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            continue;
        }

        match character {
            '"' | '\'' => {
                quote = Some(character);
                if depth == 0 {
                    out.push(character);
                }
            }
            '{' => depth += 1,
            '}' => {
                if depth > 0 {
                    depth -= 1;
                } else {
                    out.push(character);
                }
            }
            _ => {
                if depth == 0 {
                    out.push(character);
                }
            }
        }
    }

    out
}

fn clean_css_value(raw: &str) -> String {
    let value = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let value = static_regex!(r"(?i)\s*!important\s*$")
        .replace(&value, "")
        .into_owned();
    value.trim().trim_end_matches(';').trim().to_string()
}

fn extract_style_dictionary(content: &str, _filename: &str) -> Vec<RawToken> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content) else {
        return Vec::new();
    };

    let mut leaves: Vec<(Vec<String>, String)> = Vec::new();
    walk_json(&json, &mut Vec::new(), &mut leaves);

    leaves
        .into_iter()
        .filter_map(|(path, value)| {
            if path.is_empty() {
                return None;
            }
            let theme = if path
                .iter()
                .any(|segment| segment.eq_ignore_ascii_case("dark"))
            {
                "dark"
            } else {
                "light"
            };
            let mut segments: Vec<String> = path
                .iter()
                .filter(|segment| {
                    !segment.eq_ignore_ascii_case("dark") && !segment.eq_ignore_ascii_case("light")
                })
                .cloned()
                .collect();
            if segments.is_empty() {
                return None;
            }
            segments[0] = singular_segment(&segments[0]);
            let joined = segments.join("-");
            let name = normalize_token_name(&joined, "");
            let category = classify(&name, &value);
            Some(RawToken {
                name,
                value,
                category,
                theme,
            })
        })
        .collect()
}

fn walk_json(
    node: &serde_json::Value,
    path: &mut Vec<String>,
    leaves: &mut Vec<(Vec<String>, String)>,
) {
    let Some(object) = node.as_object() else {
        return;
    };

    let value = object
        .get("$value")
        .or_else(|| object.get("value"))
        .and_then(json_value_to_css);
    if let Some(value) = value {
        leaves.push((path.clone(), value));
    }

    for (key, child) in object {
        if key == "$value"
            || key == "value"
            || key.starts_with('$')
            || key == "comment"
            || key == "description"
        {
            continue;
        }
        if !child.is_object() {
            continue;
        }
        path.push(key.clone());
        walk_json(child, path, leaves);
        path.pop();
    }
}

fn json_value_to_css(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Object(map) => map
            .get("hex")
            .and_then(|hex| hex.as_str())
            .or_else(|| map.get("value").and_then(|value| value.as_str()))
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty()),
        _ => None,
    }
}

fn singular_segment(segment: &str) -> String {
    let lower = segment.to_ascii_lowercase();
    match lower.as_str() {
        "colors" | "colours" => "color".to_string(),
        "spacings" | "spaces" => "space".to_string(),
        "radii" => "radius".to_string(),
        "fonts" => "font".to_string(),
        "shadows" => "shadow".to_string(),
        "sizes" => "size".to_string(),
        _ => segment.to_string(),
    }
}

fn extract_tailwind(content: &str, _filename: &str) -> Vec<RawToken> {
    let cleaned = strip_js_comments(content);
    let sections: [(&str, &str, &str); 4] = [
        ("colors", "color", "color"),
        ("spacing", "space", "space"),
        ("borderRadius", "radius", "radius"),
        ("fontSize", "font-size", "type"),
    ];
    let mut tokens = Vec::new();

    for (key, prefix, category) in sections {
        let Some(block) = find_js_section(&cleaned, key) else {
            continue;
        };
        for (path, value) in parse_js_object(block) {
            let mut path = path;
            if path.is_empty() {
                path.push("default".to_string());
            }
            let joined = path.join("-");
            let name = normalize_token_name(&joined, prefix);
            let category = if category == "color" {
                classify(&name, &value)
            } else {
                category
            };
            tokens.push(RawToken {
                name,
                value,
                category,
                theme: "light",
            });
        }
    }

    tokens
}

fn strip_js_comments(content: &str) -> String {
    let chars: Vec<char> = content.chars().collect();
    let mut out = String::with_capacity(content.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut index = 0usize;

    while index < chars.len() {
        let character = chars[index];

        if let Some(active) = quote {
            out.push(character);
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            index += 1;
            continue;
        }

        match character {
            '"' | '\'' | '`' => {
                quote = Some(character);
                out.push(character);
                index += 1;
            }
            '/' if chars.get(index + 1) == Some(&'/') => {
                while index < chars.len() && chars[index] != '\n' {
                    index += 1;
                }
                out.push('\n');
            }
            '/' if chars.get(index + 1) == Some(&'*') => {
                index += 2;
                while index < chars.len() {
                    if chars[index] == '*' && chars.get(index + 1) == Some(&'/') {
                        index += 2;
                        break;
                    }
                    index += 1;
                }
                out.push(' ');
            }
            _ => {
                out.push(character);
                index += 1;
            }
        }
    }

    out
}

fn find_js_section<'a>(source: &'a str, key: &str) -> Option<&'a str> {
    let pattern = format!(r"(?m)\b{}\s*:\s*\{{", regex::escape(key));
    let regex = Regex::new(&pattern).ok()?;
    let start = regex.find(source)?.end();
    let mut depth = 1usize;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (offset, character) in source[start..].char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            continue;
        }

        match character {
            '"' | '\'' | '`' => quote = Some(character),
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&source[start..start + offset]);
                }
            }
            _ => {}
        }
    }

    None
}

fn parse_js_object(body: &str) -> Vec<(Vec<String>, String)> {
    let mut result = Vec::new();

    for part in split_top_level(body, ',') {
        let part = part.trim();
        if part.is_empty() || part.starts_with("...") {
            continue;
        }
        let Some(colon) = find_top_level_char(part, ':') else {
            continue;
        };
        let raw_key = part[..colon].trim().trim_matches(|c| c == '"' || c == '\'');
        if raw_key.is_empty() {
            continue;
        }
        let value = part[colon + 1..].trim();
        let mut path = if raw_key.eq_ignore_ascii_case("DEFAULT") {
            Vec::new()
        } else {
            vec![to_kebab_case(raw_key)]
        };
        path.retain(|segment| !segment.is_empty());

        if value.starts_with('{') {
            if let Some(close) = value.rfind('}') {
                let inner = &value[1..close];
                for (mut child_path, child_value) in parse_js_object(inner) {
                    let mut full = path.clone();
                    full.append(&mut child_path);
                    if !full.is_empty() {
                        result.push((full, child_value));
                    }
                }
            }
        } else if let Some(literal) = parse_js_literal(value) {
            result.push((path, literal));
        }
    }

    result
}

fn parse_js_literal(value: &str) -> Option<String> {
    let value = value.trim().trim_end_matches([',', ';']).trim();
    if value.is_empty() {
        return None;
    }

    let first = value.chars().next()?;
    match first {
        '"' | '\'' | '`' => {
            let mut escaped = false;
            for (offset, character) in value[1..].char_indices() {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == first {
                    let literal = &value[1..1 + offset];
                    return Some(literal.to_string());
                }
            }
            None
        }
        '[' => {
            let close = value.rfind(']')?;
            let inner = &value[1..close];
            for part in split_top_level(inner, ',') {
                if let Some(literal) = parse_js_literal(part) {
                    return Some(literal);
                }
            }
            None
        }
        _ => {
            let cleaned = value.trim_end_matches([',', ';']).trim();
            if !cleaned.is_empty()
                && cleaned
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '+')
            {
                Some(cleaned.to_string())
            } else {
                None
            }
        }
    }
}

fn split_top_level(input: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (index, character) in input.char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            continue;
        }

        match character {
            '"' | '\'' | '`' => quote = Some(character),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if character == separator && depth == 0 => {
                parts.push(&input[start..index]);
                start = index + character.len_utf8();
            }
            _ => {}
        }
    }

    parts.push(&input[start..]);
    parts
}

fn find_top_level_char(input: &str, target: char) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for (index, character) in input.char_indices() {
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == active {
                quote = None;
            }
            continue;
        }

        match character {
            '"' | '\'' | '`' => quote = Some(character),
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            _ if character == target && depth == 0 => return Some(index),
            _ => {}
        }
    }

    None
}

fn extract_compose(content: &str, filename: &str) -> Vec<RawToken> {
    let mut tokens = Vec::new();

    let color_re = static_regex!(
        r"(?m)\bval\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::\s*[A-Za-z0-9_.<>?\[\]]+\s*)?=\s*Color\(\s*0x([0-9A-Fa-f]{8})\s*\)"
    );
    for capture in color_re.captures_iter(content) {
        let identifier = &capture[1];
        let value = argb_to_css(&capture[2]);
        tokens.push(RawToken {
            name: normalize_token_name(identifier, "color"),
            value,
            category: "color",
            theme: theme_for_name(identifier, filename),
        });
    }

    let named_radius_re = static_regex!(
        r"(?m)\bval\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::\s*[A-Za-z0-9_.<>?\[\]]+\s*)?=\s*RoundedCornerShape\(\s*(\d+(?:\.\d+)?)\.dp\s*\)"
    );
    let mut radius_ranges = Vec::new();
    for capture in named_radius_re.captures_iter(content) {
        let Some(whole) = capture.get(0) else {
            continue;
        };
        radius_ranges.push((whole.start(), whole.end()));
        let kebab = to_kebab_case(&capture[1]);
        let identifier = strip_prefix(&kebab, &["radius", "rounded", "round"]);
        tokens.push(RawToken {
            name: normalize_token_name(identifier, "radius"),
            value: format!("{}px", &capture[2]),
            category: "radius",
            theme: theme_for_name(&capture[1], filename),
        });
    }

    let radius_re = static_regex!(r"RoundedCornerShape\(\s*(\d+(?:\.\d+)?)\.dp\s*\)");
    for mat in radius_re.find_iter(content) {
        if radius_ranges
            .iter()
            .any(|(start, end)| mat.start() >= *start && mat.end() <= *end)
        {
            continue;
        }
        let Some(value) = radius_re.captures(mat.as_str()) else {
            continue;
        };
        tokens.push(RawToken {
            name: normalize_token_name(&format!("radius-{}", &value[1]), "radius"),
            value: format!("{}px", &value[1]),
            category: "radius",
            theme: "light",
        });
    }

    let spacing_re = static_regex!(
        r"(?m)\bval\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::\s*[A-Za-z0-9_.<>?\[\]]+\s*)?=\s*(\d+(?:\.\d+)?)\.dp\b"
    );
    for capture in spacing_re.captures_iter(content) {
        let kebab = to_kebab_case(&capture[1]);
        let identifier = strip_prefix(&kebab, &["spacing", "space"]);
        tokens.push(RawToken {
            name: normalize_token_name(identifier, "space"),
            value: format!("{}px", &capture[2]),
            category: "space",
            theme: theme_for_name(&capture[1], filename),
        });
    }

    let typography_re = static_regex!(
        r"(?m)\bval\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?::\s*[A-Za-z0-9_.<>?\[\]]+\s*)?=\s*(\d+(?:\.\d+)?)\.sp\b"
    );
    for capture in typography_re.captures_iter(content) {
        let kebab = to_kebab_case(&capture[1]);
        let identifier = strip_prefix(&kebab, &["font-size", "font", "text", "typography"]);
        tokens.push(RawToken {
            name: normalize_token_name(identifier, "font-size"),
            value: format!("{}px", &capture[2]),
            category: "type",
            theme: theme_for_name(&capture[1], filename),
        });
    }

    tokens
}

fn extract_flutter(content: &str, filename: &str) -> Vec<RawToken> {
    let mut tokens = Vec::new();

    let named_color_re = static_regex!(
        r"(?m)\b(?:static\s+const|static\s+final|const|final)\s+(?:Color\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(?:const\s+)?Color\(\s*0x([0-9A-Fa-f]{8})\s*\)"
    );
    let mut color_ranges = Vec::new();
    for capture in named_color_re.captures_iter(content) {
        let Some(whole) = capture.get(0) else {
            continue;
        };
        color_ranges.push((whole.start(), whole.end()));
        let kebab = to_kebab_case(&capture[1]);
        let identifier = strip_prefix(&kebab, &["color"]);
        tokens.push(RawToken {
            name: normalize_token_name(identifier, "color"),
            value: argb_to_css(&capture[2]),
            category: "color",
            theme: theme_for_name(&capture[1], filename),
        });
    }

    let color_re = static_regex!(r"Color\(\s*0x([0-9A-Fa-f]{8})\s*\)");
    for mat in color_re.find_iter(content) {
        if color_ranges
            .iter()
            .any(|(start, end)| mat.start() >= *start && mat.end() <= *end)
        {
            continue;
        }
        let Some(capture) = color_re.captures(mat.as_str()) else {
            continue;
        };
        let value = argb_to_css(&capture[1]);
        tokens.push(RawToken {
            name: format!("--color-{}", capture[1][2..].to_ascii_lowercase()),
            value,
            category: "color",
            theme: theme_for_name("", filename),
        });
    }

    let radius_re = static_regex!(r"BorderRadius\.circular\(\s*(\d+(?:\.\d+)?)\s*\)");
    for capture in radius_re.captures_iter(content) {
        tokens.push(RawToken {
            name: normalize_token_name(&format!("radius-{}", &capture[1]), "radius"),
            value: format!("{}px", &capture[1]),
            category: "radius",
            theme: theme_for_name("", filename),
        });
    }

    let inset_re = static_regex!(r"EdgeInsets\.(?:all|symmetric|only|fromLTRB)\(\s*([^)]*)\)");
    let number_re = static_regex!(r"\d+(?:\.\d+)?");
    for capture in inset_re.captures_iter(content) {
        for number in number_re.find_iter(&capture[1]) {
            let value = number.as_str();
            if value == "0" {
                continue;
            }
            tokens.push(RawToken {
                name: normalize_token_name(&format!("space-{}", value.replace('.', "-")), "space"),
                value: format!("{value}px"),
                category: "space",
                theme: theme_for_name("", filename),
            });
        }
    }

    let font_re = static_regex!(r"fontSize\s*:\s*(\d+(?:\.\d+)?)");
    for capture in font_re.captures_iter(content) {
        tokens.push(RawToken {
            name: normalize_token_name(
                &format!("font-size-{}", capture[1].replace('.', "-")),
                "font-size",
            ),
            value: format!("{}px", &capture[1]),
            category: "type",
            theme: theme_for_name("", filename),
        });
    }

    tokens
}

/// Convert Kotlin/Dart `0xAARRGGBB` to `#rrggbb` (opaque) or `rgba(r, g, b, a)`.
pub fn argb_to_css(hex: &str) -> String {
    let hex = hex.trim().trim_start_matches("0x").trim_start_matches("0X");
    if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return format!("#{hex}");
    }
    let alpha = u8::from_str_radix(&hex[0..2], 16).unwrap_or(255);
    let red = u8::from_str_radix(&hex[2..4], 16).unwrap_or(0);
    let green = u8::from_str_radix(&hex[4..6], 16).unwrap_or(0);
    let blue = u8::from_str_radix(&hex[6..8], 16).unwrap_or(0);

    if alpha == 255 {
        format!("#{red:02x}{green:02x}{blue:02x}")
    } else {
        format!("rgba({red}, {green}, {blue}, {})", format_alpha(alpha))
    }
}

fn format_alpha(alpha: u8) -> String {
    if alpha == 0 {
        return "0".to_string();
    }
    let mut text = format!("{:.3}", alpha as f64 / 255.0);
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.push('0');
    }
    text
}

fn collect_entries(tokens: &[&ExtractedCodeToken]) -> BTreeMap<String, (String, String)> {
    let mut entries = BTreeMap::new();
    for token in tokens {
        entries
            .entry(token.name.clone())
            .or_insert((token.value.clone(), token.category.clone()));
    }
    entries
}

fn render_block(out: &mut String, selector: &str, entries: BTreeMap<String, (String, String)>) {
    let mut sorted: Vec<(String, String, String)> = entries
        .into_iter()
        .map(|(name, (value, category))| (name, value, category))
        .collect();
    sorted.sort_by(|left, right| {
        category_rank(&left.2)
            .cmp(&category_rank(&right.2))
            .then_with(|| left.0.cmp(&right.0))
    });

    out.push_str(&format!("{selector} {{\n"));
    let mut active_category = String::new();
    for (name, value, category) in &sorted {
        if !is_valid_token_name(name) {
            continue;
        }
        if *category != active_category {
            if !active_category.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("  /* {category} */\n"));
            active_category = category.clone();
        }
        out.push_str(&format!("  {name}: {};\n", sanitize_css_value(value)));
    }
    out.push_str("}\n");
}

fn category_rank(category: &str) -> usize {
    match category {
        "color" => 0,
        "space" => 1,
        "radius" => 2,
        "type" => 3,
        "shadow" => 4,
        _ => 5,
    }
}

fn theme_rank(theme: &str) -> usize {
    if theme == "dark" {
        1
    } else {
        0
    }
}

fn sanitize_css_value(value: &str) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = collapsed
        .replace("/*", "")
        .replace("*/", "")
        .replace(['{', '}'], "")
        .replace(';', ",");
    let cleaned = cleaned.trim().trim_end_matches(',').trim();
    if cleaned.is_empty() {
        "initial".to_string()
    } else {
        cleaned.to_string()
    }
}

fn sanitize_comment(text: &str) -> String {
    text.replace("*/", "* /").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(result: &CodeExtractionResult) -> Vec<String> {
        result
            .tokens
            .iter()
            .map(|token| token.name.clone())
            .collect()
    }

    fn find<'a>(result: &'a CodeExtractionResult, name: &str) -> &'a ExtractedCodeToken {
        result
            .tokens
            .iter()
            .find(|token| token.name == name)
            .unwrap_or_else(|| panic!("missing token {name} in {:?}", names(result)))
    }

    #[test]
    fn css_extracts_light_and_dark_custom_properties() {
        let css = r#"
            :root {
              --color-primary: #112233;
              --space-4: 16px;
              --radius-lg: 12px;
              --font-family: "IBM Plex Sans", system-ui;
            }
            [data-theme="dark"] {
              --color-primary: #eeeeee;
              --surface-bg: #000000;
            }
            .button { color: red; }
        "#;

        let result = extract_from_source("tokens.css", css);
        assert_eq!(result.formats_detected, vec!["css"]);
        assert_eq!(result.sources_scanned, 1);

        let primary = find(&result, "--color-primary");
        assert_eq!(primary.category, "color");
        assert_eq!(primary.theme, "light");
        assert_eq!(primary.value, "#112233");

        let dark_primary: Vec<_> = result
            .tokens
            .iter()
            .filter(|token| token.name == "--color-primary" && token.theme == "dark")
            .collect();
        assert_eq!(dark_primary.len(), 1);
        assert_eq!(dark_primary[0].value, "#eeeeee");

        assert_eq!(find(&result, "--space-4").category, "space");
        assert_eq!(find(&result, "--radius-lg").category, "radius");
        assert_eq!(find(&result, "--font-family").category, "type");
        // Component rules are not token sources.
        assert!(!result.tokens.iter().any(|token| token.name == "--button"));
    }

    #[test]
    fn css_handles_dark_media_query_and_comments() {
        let css = r#"
            /* --color-fake: #000; */
            @media (prefers-color-scheme: dark) {
              :root {
                --color-bg: #101010;
              }
            }
        "#;

        let result = extract_from_source("theme.scss", css);
        let bg = find(&result, "--color-bg");
        assert_eq!(bg.theme, "dark");
        assert_eq!(bg.value, "#101010");
        assert!(!result
            .tokens
            .iter()
            .any(|token| token.name == "--color-fake"));
    }

    #[test]
    fn style_dictionary_json_extracts_nested_values() {
        let json = r##"{
            "color": {
                "primary": { "$value": "#ff0000", "$type": "color" },
                "surface": { "value": "#ffffff" }
            },
            "space": {
                "4": { "value": "16px" }
            },
            "dark": {
                "color": { "bg": { "$value": "#000000" } }
            }
        }"##;

        let result = extract_from_source("tokens.json", json);

        assert_eq!(result.formats_detected, vec!["style-dictionary"]);
        let primary = find(&result, "--color-primary");
        assert_eq!(primary.value, "#ff0000");
        assert_eq!(primary.category, "color");
        assert_eq!(primary.theme, "light");
        assert_eq!(find(&result, "--space-4").value, "16px");
        assert_eq!(find(&result, "--color-bg").theme, "dark");
        assert_eq!(find(&result, "--color-bg").value, "#000000");
    }

    #[test]
    fn tailwind_config_extracts_sections_and_nested_colors() {
        let js = r##"
            import type { Config } from "tailwindcss";
            export default {
              theme: {
                extend: {
                  colors: {
                    primary: "#0f172a",
                    brand: {
                      500: "#3366ff",
                      DEFAULT: "#2244cc",
                    },
                  },
                  spacing: { 4: "1rem", 8: "2rem" },
                  borderRadius: { lg: "0.75rem" },
                  fontSize: { base: ["1rem", { lineHeight: "1.5" }] },
                },
              },
            } satisfies Config;
        "##;

        let result = extract_from_source("tailwind.config.ts", js);

        assert_eq!(result.formats_detected, vec!["tailwind"]);
        assert_eq!(find(&result, "--color-primary").value, "#0f172a");
        assert_eq!(find(&result, "--color-brand-500").value, "#3366ff");
        assert_eq!(find(&result, "--color-brand").value, "#2244cc");
        assert_eq!(find(&result, "--space-4").value, "1rem");
        assert_eq!(find(&result, "--radius-lg").value, "0.75rem");
        assert_eq!(find(&result, "--font-size-base").value, "1rem");
        assert_eq!(find(&result, "--font-size-base").category, "type");
    }

    #[test]
    fn compose_extracts_argb_colors_radius_dp_and_sp() {
        let kotlin = r#"
            private val Primary = Color(0xFFFF0000)
            private val Overlay = Color(0x80000000)
            val CardShape = RoundedCornerShape(12.dp)
            val SpacingSmall = 8.dp
            val BodyFont = 15.sp
        "#;

        let result = extract_from_source("Theme.kt", kotlin);

        assert_eq!(result.formats_detected, vec!["compose"]);
        assert_eq!(find(&result, "--color-primary").value, "#ff0000");
        let overlay = find(&result, "--color-overlay");
        assert_eq!(overlay.value, "rgba(0, 0, 0, 0.502)");
        assert_eq!(find(&result, "--radius-card-shape").value, "12px");
        assert_eq!(find(&result, "--space-small").value, "8px");
        assert_eq!(find(&result, "--font-size-body-font").value, "15px");
        assert_eq!(find(&result, "--font-size-body-font").category, "type");
    }

    #[test]
    fn compose_detects_dark_colors_from_identifier() {
        let kotlin = "val PrimaryDark = Color(0xFFEEEEEE)";
        let result = extract_from_source("Theme.kt", kotlin);
        let token = find(&result, "--color-primary-dark");
        assert_eq!(token.theme, "dark");
    }

    #[test]
    fn flutter_extracts_colors_radius_insets_and_fonts() {
        let dart = r#"
            class AppColors {
              static const Color primary = Color(0xFF00AAFF);
              static final brand = Color(0x80FF0000);
            }
            const cardRadius = BorderRadius.circular(12);
            const padding = EdgeInsets.all(16);
            const sym = EdgeInsets.symmetric(horizontal: 24, vertical: 8);
            const style = TextStyle(fontSize: 16);
        "#;

        let result = extract_from_source("theme.dart", dart);

        assert_eq!(result.formats_detected, vec!["flutter"]);
        assert_eq!(find(&result, "--color-primary").value, "#00aaff");
        assert_eq!(
            find(&result, "--color-brand").value,
            "rgba(255, 0, 0, 0.502)"
        );
        assert_eq!(find(&result, "--radius-12").value, "12px");
        assert_eq!(find(&result, "--space-16").value, "16px");
        assert_eq!(find(&result, "--space-24").value, "24px");
        assert_eq!(find(&result, "--space-8").value, "8px");
        assert_eq!(find(&result, "--font-size-16").value, "16px");
    }

    #[test]
    fn deduplicates_and_counts_files() {
        let files = vec![
            (
                "a.css".to_string(),
                ":root { --color-primary: #111111; }".to_string(),
            ),
            (
                "b.css".to_string(),
                ":root { --color-primary: #111111; --space-2: 8px; }".to_string(),
            ),
        ];

        let result = extract_from_files(&files);

        assert_eq!(result.sources_scanned, 2);
        assert_eq!(
            result
                .tokens
                .iter()
                .filter(|t| t.name == "--color-primary")
                .count(),
            1
        );
        assert_eq!(names(&result), vec!["--color-primary", "--space-2"]);
    }

    #[test]
    fn renders_valid_tokens_css_with_zero_semantics() {
        let files = vec![(
            "theme.css".to_string(),
            r#":root { --color-primary: #112233; --space-4: 16px; }
               [data-theme="dark"] { --color-primary: #eeeeee; }"#
                .to_string(),
        )];
        let result = extract_from_files(&files);
        let css = render_extracted_tokens_css(&result, "https://example.com");

        assert!(css.contains("extracted by loom from https://example.com"));
        assert!(css.contains(":root {"));
        assert!(css.contains("--space-0: 0px;"));
        assert!(css.contains("--color-transparent: transparent;"));
        assert!(css.contains("--color-primary: #112233;"));
        assert!(css.contains("[data-theme=\"dark\"] {"));
        assert!(css.contains("--color-primary: #eeeeee;"));
        // Both themes are present, not clobbered.
        assert_eq!(css.matches("--color-primary").count(), 2);
    }

    #[test]
    fn argb_conversion_handles_opaque_transparent_and_alpha() {
        assert_eq!(argb_to_css("0xFFFF0000"), "#ff0000");
        assert_eq!(argb_to_css("0xFF00FF00"), "#00ff00");
        assert_eq!(argb_to_css("0x00000000"), "rgba(0, 0, 0, 0)");
        assert_eq!(argb_to_css("0x80FFFFFF"), "rgba(255, 255, 255, 0.502)");
    }

    #[test]
    fn token_name_normalisation_is_clean() {
        assert_eq!(
            normalize_token_name("PrimaryDark", "color"),
            "--color-primary-dark"
        );
        assert_eq!(normalize_token_name("color.primary", ""), "--color-primary");
        assert_eq!(
            normalize_token_name("font-size-body", "font-size"),
            "--font-size-body"
        );
        assert_eq!(
            normalize_token_name("Brand_500", "color"),
            "--color-brand-500"
        );
    }
}
