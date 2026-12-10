//! Span-aware CSS / HTML style lexer.
//!
//! The reference checker (`skills/design/scripts/check_conformance.py`) works on
//! Python strings and computes line numbers after the fact. This module is the
//! pure-Rust structural replacement: it walks CSS character by character,
//! preserving exact 1-based line numbers and byte spans while understanding
//! comments, quoted strings, parentheses and nested blocks.
//!
//! Key behaviours ported from the reference implementation:
//!
//! * A comment *inside* a rule body attaches to the nearest declaration (in
//!   the declaration's own segment, or as a leading/trailing comment).
//! * A comment *outside* any rule body is a standalone comment (a gap manifest
//!   candidate). It can never be attached to a declaration in a later rule —
//!   this is the v0.1 "comment between rules exempts the wrong declaration" bug.
//! * `;`, `{`, `}` and `/*` inside strings, comments or `url(...)` never split
//!   declarations.
//! * Multi-line declarations, `url(#grad)` fragments, HTML entities and
//!   numeric anchors are preserved verbatim and left for the normalizer to
//!   interpret.
//!
//! The lexer also extracts HTML style contexts (`<style>…</style>`, inline
//! `style="…"` attributes, and SVG presentation attributes) plus the visible
//! text used by the legend cross-check.

use regex::Regex;

/// An exact region of the source text.
///
/// `start`/`end` are byte offsets (end exclusive); `line` is 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
}

/// Where a declaration came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleContext {
    /// Inside a `<style>…</style>` block (or a standalone CSS document).
    StyleBlock,
    /// Inside an inline `style="…"` attribute.
    StyleAttribute,
    /// An SVG presentation attribute such as `fill` or `stroke`.
    SvgAttribute,
}

/// Which at-rule a condition belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionAtRule {
    Media,
    Container,
}

impl ConditionAtRule {
    /// `"@media"` or `"@container"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Media => "@media",
            Self::Container => "@container",
        }
    }
}

/// The condition text of an `@media` / `@container` rule, with its position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtRuleCondition {
    pub at_rule: ConditionAtRule,
    /// Prelude text after the at-rule keyword, comments stripped, trimmed.
    /// `@media (max-width: 613px)` -> `(max-width: 613px)`.
    pub condition: String,
    /// 1-based line of the `@` that starts the rule.
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

/// A CSS comment, with its exact span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssComment {
    /// Comment body (without the `/*` and `*/` delimiters).
    pub text: String,
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub span: Span,
}

/// A single CSS declaration.
///
/// `leading_comment` holds comments that appeared in a comment-only segment
/// immediately before the declaration; `inline_comment` holds comments that
/// appeared inside the declaration's own segment (before the value, inside
/// the value, or immediately trailing it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssDeclaration {
    pub prop: String,
    pub value: String,
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub leading_comment: Option<String>,
    pub inline_comment: Option<String>,
    pub is_custom_prop: bool,
    pub context: StyleContext,
}

impl CssDeclaration {
    pub fn span(&self) -> Span {
        Span {
            start: self.byte_start,
            end: self.byte_end,
            line: self.line,
        }
    }

    /// Every comment attached to this declaration (leading then inline).
    pub fn attached_comments(&self) -> impl Iterator<Item = &str> {
        self.leading_comment
            .iter()
            .chain(self.inline_comment.iter())
            .map(String::as_str)
    }

    /// True when an attached comment mentions `gap` (case-insensitive).
    pub fn has_gap_comment(&self) -> bool {
        self.attached_comments()
            .any(|comment| comment.to_ascii_lowercase().contains("gap"))
    }
}

/// A standalone (outside-any-body) CSS comment.
#[derive(Debug, Clone, Default)]
pub struct LexedCss {
    pub declarations: Vec<CssDeclaration>,
    pub standalone_comments: Vec<CssComment>,
    pub conditions: Vec<AtRuleCondition>,
}

/// A raw CSS region with a line anchor, used by pattern rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CssRegion {
    pub text: String,
    /// 1-based line of the region's first character in the original document.
    pub line: usize,
    /// Byte offset of the region's first character in the original document.
    pub byte_start: usize,
}

/// Everything the conformance checker needs from an HTML or CSS document.
#[derive(Debug, Clone, Default)]
pub struct LexedStyles {
    pub declarations: Vec<CssDeclaration>,
    pub standalone_comments: Vec<CssComment>,
    pub conditions: Vec<AtRuleCondition>,
    /// Visible text (outside `<style>`, `<script>`, tags and comments).
    pub legend_text: String,
    /// Raw CSS regions (style blocks / style attributes / whole CSS document).
    pub css_regions: Vec<CssRegion>,
}

/// Character-indexed view of a string with byte and line lookup tables.
struct Source {
    chars: Vec<char>,
    byte_at: Vec<usize>,
    line_at: Vec<usize>,
}

impl Source {
    fn new(text: &str) -> Self {
        let mut chars = Vec::with_capacity(text.len());
        let mut byte_at = Vec::with_capacity(text.len() + 1);
        let mut line_at = Vec::with_capacity(text.len() + 1);
        let mut line = 1usize;

        for (byte, ch) in text.char_indices() {
            chars.push(ch);
            byte_at.push(byte);
            line_at.push(line);
            if ch == '\n' {
                line += 1;
            }
        }
        byte_at.push(text.len());
        line_at.push(line);

        Self {
            chars,
            byte_at,
            line_at,
        }
    }

    fn len(&self) -> usize {
        self.chars.len()
    }

    fn byte(&self, index: usize) -> usize {
        self.byte_at[index.min(self.byte_at.len() - 1)]
    }

    fn line(&self, index: usize) -> usize {
        self.line_at[index.min(self.line_at.len() - 1)]
    }
}

fn is_comment_start(src: &Source, i: usize, hi: usize) -> bool {
    i + 1 < hi && src.chars[i] == '/' && src.chars[i + 1] == '*'
}

/// Index just past the closing `*/` (or `hi` when unterminated) plus the text.
fn read_comment(src: &Source, i: usize, hi: usize) -> (usize, String) {
    let mut j = i + 2;
    while j + 1 < hi {
        if src.chars[j] == '*' && src.chars[j + 1] == '/' {
            let text: String = src.chars[i + 2..j].iter().collect();
            return (j + 2, text);
        }
        j += 1;
    }
    let end = hi.min(src.chars.len());
    let text: String = src.chars[i + 2..end].iter().collect();
    (hi, text)
}

/// Index just past the closing quote (or `hi` when unterminated).
fn skip_string(src: &Source, i: usize, hi: usize) -> usize {
    let quote = src.chars[i];
    let mut j = i + 1;
    while j < hi {
        if src.chars[j] == '\\' {
            j += 2;
            continue;
        }
        if src.chars[j] == quote {
            return j + 1;
        }
        j += 1;
    }
    hi
}

/// Like `skip_string`, for text between rules: the index after the string and
/// whether it was closed. A raw newline ends a CSS string, so an unterminated
/// quote cannot hide the rules after it.
fn skip_prelude_string(src: &Source, i: usize, hi: usize) -> (usize, bool) {
    let quote = src.chars[i];
    let mut j = i + 1;
    while j < hi {
        match src.chars[j] {
            '\\' => j += 2,
            ch if ch == quote => return (j + 1, true),
            '\n' => return (j, false),
            _ => j += 1,
        }
    }
    (hi, false)
}

/// Index of the `}` matching the `{` at `open`, or `hi` when unmatched.
fn match_brace(src: &Source, open: usize, hi: usize) -> usize {
    let mut depth = 0i32;
    let mut i = open;
    while i < hi {
        if is_comment_start(src, i, hi) {
            let (end, _) = read_comment(src, i, hi);
            i = end;
            continue;
        }
        match src.chars[i] {
            '\'' | '"' => i = skip_string(src, i, hi),
            '{' => {
                depth += 1;
                i += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    hi
}

/// True for a character that continues an at-rule keyword, as in `@mediafoo`.
fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_' || ch == '-'
}

/// True for characters that fill a prelude without being content: whitespace
/// and a leading UTF-8 byte-order mark (U+FEFF).
fn is_prelude_filler(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{feff}'
}

/// First and last (exclusive) non-filler indices in `lo..hi`, ignoring
/// comments, plus the comment-stripped text. A byte-order mark is replaced by
/// a space like a comment so it never becomes the first content character.
fn condition_text(src: &Source, lo: usize, hi: usize) -> Option<(usize, usize, String)> {
    let mut stripped = String::with_capacity(hi.saturating_sub(lo));
    let mut first: Option<usize> = None;
    let mut last_end = lo;
    let mut i = lo;
    while i < hi {
        if is_comment_start(src, i, hi) {
            let (end, _) = read_comment(src, i, hi);
            stripped.push(' ');
            i = end;
            continue;
        }
        let ch = src.chars[i];
        if is_prelude_filler(ch) {
            stripped.push(if ch.is_whitespace() { ch } else { ' ' });
            i += 1;
            continue;
        }
        stripped.push(ch);
        if first.is_none() {
            first = Some(i);
        }
        last_end = i + 1;
        i += 1;
    }
    Some((first?, last_end, stripped))
}

/// Match a stripped prelude against `@media` / `@container`.
fn condition_at_rule(text: &str) -> Option<(ConditionAtRule, usize)> {
    let rest = text.strip_prefix('@')?;
    let lower = rest.to_ascii_lowercase();
    for (keyword, at_rule) in [
        ("media", ConditionAtRule::Media),
        ("container", ConditionAtRule::Container),
    ] {
        if lower.starts_with(keyword) {
            let next = rest[keyword.len()..].chars().next();
            if next.is_none_or(|ch| !is_ident_char(ch)) {
                return Some((at_rule, keyword.len()));
            }
        }
    }
    None
}

/// Record the condition of an `@media` / `@container` prelude at `lo..hi`.
/// First non-filler, non-comment index in `lo..hi`, so ordinary selectors
/// never pay for a stripped prelude string.
fn first_prelude_content(src: &Source, lo: usize, hi: usize) -> Option<usize> {
    let mut i = lo;
    while i < hi {
        if is_comment_start(src, i, hi) {
            let (end, _) = read_comment(src, i, hi);
            i = end;
            continue;
        }
        if is_prelude_filler(src.chars[i]) {
            i += 1;
            continue;
        }
        return Some(i);
    }
    None
}

fn record_condition(src: &Source, lo: usize, hi: usize, out: &mut LexedCss) {
    let Some(first) = first_prelude_content(src, lo, hi) else {
        return;
    };
    if src.chars[first] != '@' {
        return;
    }
    let Some((at, end, stripped)) = condition_text(src, lo, hi) else {
        return;
    };
    if src.chars[at] != '@' {
        return;
    }
    let text = stripped.trim_matches(is_prelude_filler);
    let Some((at_rule, keyword_len)) = condition_at_rule(text) else {
        return;
    };
    out.conditions.push(AtRuleCondition {
        at_rule,
        condition: text[1 + keyword_len..].trim().to_string(),
        line: src.line(at),
        byte_start: src.byte(at),
        byte_end: src.byte(end),
    });
}

/// Parse a full CSS document (a flat list of rules / at-rules).
pub fn lex_css(css: &str) -> LexedCss {
    let src = Source::new(css);
    let mut out = LexedCss::default();
    parse_block(&src, 0, src.len(), &mut out);
    out
}

/// Parse an HTML attribute body such as the contents of `style="…"`.
pub fn lex_declaration_body(body: &str) -> LexedCss {
    let src = Source::new(body);
    let mut out = LexedCss::default();
    parse_body(&src, 0, src.len(), &mut out, StyleContext::StyleAttribute);
    out
}

fn parse_block(src: &Source, lo: usize, hi: usize, out: &mut LexedCss) {
    let mut seg_start = lo;
    let mut i = lo;
    while i < hi {
        if is_comment_start(src, i, hi) {
            let (end, text) = read_comment(src, i, hi);
            out.standalone_comments.push(CssComment {
                text: text.trim().to_string(),
                line: src.line(i),
                byte_start: src.byte(i),
                byte_end: src.byte(end),
                span: Span {
                    start: src.byte(i),
                    end: src.byte(end),
                    line: src.line(i),
                },
            });
            i = end;
            continue;
        }
        // A CSS escape (`\'`, `\{`, `\;`) is data, never a delimiter.
        if src.chars[i] == '\\' {
            i += 2;
            continue;
        }
        // A quote outside a comment opens a string; `{`, `}` and `;` inside it
        // are data, so skip to its end before looking for block delimiters.
        if src.chars[i] == '\'' || src.chars[i] == '"' {
            let (end, closed) = skip_prelude_string(src, i, hi);
            i = end;
            if !closed {
                seg_start = i;
            }
            continue;
        }
        if src.chars[i] == '{' {
            record_condition(src, seg_start, i, out);
            let close = match_brace(src, i, hi);
            parse_body(src, i + 1, close.min(hi), out, StyleContext::StyleBlock);
            i = if close < hi { close + 1 } else { hi };
            seg_start = i;
            continue;
        }
        if src.chars[i] == ';' {
            seg_start = i + 1;
        }
        i += 1;
    }
}

fn parse_body(src: &Source, lo: usize, hi: usize, out: &mut LexedCss, context: StyleContext) {
    let mut pending: Vec<String> = Vec::new();
    let mut seg_start = lo;
    let mut i = lo;
    let mut in_string: Option<char> = None;
    let mut paren = 0i32;
    let mut last_decl: Option<usize> = None;

    while i < hi {
        let ch = src.chars[i];

        if let Some(quote) = in_string {
            if ch == '\\' {
                i += 2;
                continue;
            }
            if ch == quote {
                in_string = None;
            }
            i += 1;
            continue;
        }

        if ch == '\'' || ch == '"' {
            in_string = Some(ch);
            i += 1;
            continue;
        }

        if is_comment_start(src, i, hi) {
            let (end, _) = read_comment(src, i, hi);
            i = end;
            continue;
        }

        match ch {
            '(' => {
                paren += 1;
                i += 1;
            }
            ')' => {
                paren = (paren - 1).max(0);
                i += 1;
            }
            '{' if paren == 0 => {
                // Nested block (e.g. @media / @keyframes): the preceding text
                // is a selector, not a declaration.
                record_condition(src, seg_start, i, out);
                let close = match_brace(src, i, hi);
                parse_body(src, i + 1, close.min(hi), out, context);
                i = if close < hi { close + 1 } else { hi };
                seg_start = i;
                pending.clear();
            }
            ';' if paren == 0 => {
                flush_segment(
                    src,
                    seg_start,
                    i,
                    &mut pending,
                    out,
                    &mut last_decl,
                    context,
                );
                seg_start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }

    // Trailing segment (last declaration without a semicolon).
    flush_segment(
        src,
        seg_start,
        hi,
        &mut pending,
        out,
        &mut last_decl,
        context,
    );

    // A trailing comment-only segment attaches to the previous declaration.
    if !pending.is_empty() {
        if let Some(index) = last_decl {
            let trailing = pending.join(" ");
            append_inline_comment(&mut out.declarations[index], &trailing);
        }
    }
}

fn flush_segment(
    src: &Source,
    lo: usize,
    hi: usize,
    pending: &mut Vec<String>,
    out: &mut LexedCss,
    last_decl: &mut Option<usize>,
    context: StyleContext,
) -> bool {
    // Collect comments and build the comment-free text in one pass. Comments
    // inside strings are *not* comments; quoted text is preserved verbatim.
    // Each comment remembers its position so comments before the property are
    // reported as `leading` and comments after it as `inline`.
    let mut internal: Vec<(usize, String)> = Vec::new();
    let mut stripped = String::with_capacity(hi.saturating_sub(lo));
    let mut first_content: Option<usize> = None;
    let mut last_content = lo;
    let mut in_string: Option<char> = None;
    let mut j = lo;

    while j < hi {
        let ch = src.chars[j];

        if let Some(quote) = in_string {
            if ch == '\\' {
                stripped.push(ch);
                if j + 1 < hi {
                    stripped.push(src.chars[j + 1]);
                }
                if first_content.is_none() {
                    first_content = Some(j);
                }
                last_content = (j + 2).min(hi);
                j += 2;
                continue;
            }
            if ch == quote {
                in_string = None;
            }
            stripped.push(ch);
            if first_content.is_none() {
                first_content = Some(j);
            }
            last_content = j + 1;
            j += 1;
            continue;
        }

        if ch == '\'' || ch == '"' {
            in_string = Some(ch);
            stripped.push(ch);
            if first_content.is_none() {
                first_content = Some(j);
            }
            last_content = j + 1;
            j += 1;
            continue;
        }

        if is_comment_start(src, j, hi) {
            let (end, text) = read_comment(src, j, hi);
            internal.push((j, text));
            stripped.push(' ');
            j = end;
            continue;
        }

        stripped.push(ch);
        if !ch.is_whitespace() {
            if first_content.is_none() {
                first_content = Some(j);
            }
            last_content = j + 1;
        }
        j += 1;
    }

    let trimmed = stripped.trim();
    let content_start = first_content.unwrap_or(lo);
    let internal_texts: Vec<String> = internal.iter().map(|(_, text)| text.clone()).collect();
    let mut comments = pending.clone();
    comments.extend(internal_texts.iter().cloned());

    if trimmed.is_empty() {
        if !comments.is_empty() {
            *pending = comments;
        }
        return false;
    }

    let Some((prop, value)) = split_prop_value(trimmed) else {
        // Reference parity: a non-empty segment that is not a declaration
        // drops its own comments and leaves any pending comments unchanged.
        return false;
    };

    let mut leading = pending.clone();
    let mut inline: Vec<String> = Vec::new();
    for (position, text) in internal {
        if position < content_start {
            leading.push(text);
        } else {
            inline.push(text);
        }
    }

    let declaration = CssDeclaration {
        prop: prop.clone(),
        value,
        line: src.line(content_start),
        byte_start: src.byte(content_start),
        byte_end: src.byte(last_content.max(content_start).min(src.len())),
        leading_comment: if leading.is_empty() {
            None
        } else {
            Some(leading.join(" "))
        },
        inline_comment: if inline.is_empty() {
            None
        } else {
            Some(inline.join(" "))
        },
        is_custom_prop: prop.starts_with("--"),
        context,
    };
    out.declarations.push(declaration);
    *last_decl = Some(out.declarations.len() - 1);
    pending.clear();
    true
}

fn append_inline_comment(decl: &mut CssDeclaration, comment: &str) {
    match &mut decl.inline_comment {
        Some(existing) if !existing.is_empty() => {
            existing.push(' ');
            existing.push_str(comment);
        }
        Some(existing) => *existing = comment.to_string(),
        None => decl.inline_comment = Some(comment.to_string()),
    }
}

/// Split `"margin: 7px"` into `("margin", "7px")`.
///
/// Mirrors the reference implementation: a colon inside parentheses is part of
/// the value, and selector-like fragments are rejected.
fn split_prop_value(seg: &str) -> Option<(String, String)> {
    let mut depth = 0i32;
    for (byte_index, ch) in seg.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ':' if depth == 0 => {
                let prop = seg[..byte_index].trim();
                let value = seg[byte_index + ch.len_utf8()..].trim();

                if (prop.is_empty() || prop.contains(' '))
                    && (prop.chars().any(char::is_whitespace) || prop.contains('{'))
                {
                    return None;
                }
                if is_valid_prop_name(prop) || prop.starts_with("--") {
                    return Some((prop.to_string(), value.to_string()));
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

/// Custom-property / ident character check mirroring
/// `^[@.#\[a-zA-Z_\w-]*$` (an empty string is accepted, like Python's regex).
fn is_valid_prop_name(prop: &str) -> bool {
    prop.chars()
        .all(|ch| matches!(ch, '@' | '.' | '#' | '[' | '_' | '-') || ch.is_alphanumeric())
}

fn style_block_re() -> &'static Regex {
    static_regex!(r"(?is)<style\b[^>]*>(.*?)</style\s*>")
}

fn script_block_re() -> &'static Regex {
    static_regex!(r"(?is)<script\b[^>]*>.*?</script\s*>")
}

fn html_comment_re() -> &'static Regex {
    static_regex!(r"(?s)<!--.*?-->")
}

fn style_attr_re() -> &'static Regex {
    static_regex!(r#"(?i)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
}

fn svg_attr_re() -> &'static Regex {
    static_regex!(
        r#"(?i)\b(fill|stroke|stop-color|flood-color|lighting-color|stroke-width|font-size)\s*=\s*(?:"([^"]*)"|'([^']*)')"#
    )
}

fn line_of_byte(text: &str, byte: usize) -> usize {
    let end = byte.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

fn inside_ranges(pos: usize, ranges: &[(usize, usize)]) -> bool {
    ranges
        .iter()
        .any(|(start, end)| pos >= *start && pos < *end)
}

fn offset_decl(decl: &mut CssDeclaration, base_line: usize, base_byte: usize) {
    decl.line += base_line.saturating_sub(1);
    decl.byte_start += base_byte;
    decl.byte_end += base_byte;
}

fn offset_comment(comment: &mut CssComment, base_line: usize, base_byte: usize) {
    comment.line += base_line.saturating_sub(1);
    comment.byte_start += base_byte;
    comment.byte_end += base_byte;
    comment.span.start += base_byte;
    comment.span.end += base_byte;
    comment.span.line += base_line.saturating_sub(1);
}

fn offset_condition(condition: &mut AtRuleCondition, base_line: usize, base_byte: usize) {
    condition.line += base_line.saturating_sub(1);
    condition.byte_start += base_byte;
    condition.byte_end += base_byte;
}

/// Lex an HTML artifact into declarations, standalone comments, CSS regions and
/// visible legend text.
pub fn lex_html(html: &str) -> LexedStyles {
    let mut out = LexedStyles::default();
    let mut style_block_ranges: Vec<(usize, usize)> = Vec::new();

    // 1. <style>…</style> blocks.
    for captures in style_block_re().captures_iter(html) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        let Some(content) = captures.get(1) else {
            continue;
        };
        let base_line = line_of_byte(html, content.start());
        let lexed = lex_css(content.as_str());

        for mut decl in lexed.declarations {
            decl.context = StyleContext::StyleBlock;
            offset_decl(&mut decl, base_line, content.start());
            out.declarations.push(decl);
        }
        for mut comment in lexed.standalone_comments {
            offset_comment(&mut comment, base_line, content.start());
            out.standalone_comments.push(comment);
        }
        for mut condition in lexed.conditions {
            offset_condition(&mut condition, base_line, content.start());
            out.conditions.push(condition);
        }

        out.css_regions.push(CssRegion {
            text: content.as_str().to_string(),
            line: base_line,
            byte_start: content.start(),
        });
        style_block_ranges.push((whole.start(), whole.end()));
    }

    // 2. Inline style="…" attributes (outside style blocks).
    for captures in style_attr_re().captures_iter(html) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if inside_ranges(whole.start(), &style_block_ranges) {
            continue;
        }
        let Some(body) = captures.get(1).or_else(|| captures.get(2)) else {
            continue;
        };
        let base_line = line_of_byte(html, body.start());
        let lexed = lex_declaration_body(body.as_str());

        for mut decl in lexed.declarations {
            decl.context = StyleContext::StyleAttribute;
            offset_decl(&mut decl, base_line, body.start());
            out.declarations.push(decl);
        }

        out.css_regions.push(CssRegion {
            text: body.as_str().to_string(),
            line: base_line,
            byte_start: body.start(),
        });
    }

    // 3. SVG presentation attributes (checked anywhere, like the reference).
    for captures in svg_attr_re().captures_iter(html) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if inside_ranges(whole.start(), &style_block_ranges) {
            continue;
        }
        let Some(prop) = captures.get(1) else {
            continue;
        };
        let Some(body) = captures.get(2).or_else(|| captures.get(3)) else {
            continue;
        };
        let prop = prop.as_str().to_ascii_lowercase();
        out.declarations.push(CssDeclaration {
            prop: prop.clone(),
            value: body.as_str().to_string(),
            line: line_of_byte(html, body.start()),
            byte_start: body.start(),
            byte_end: body.end(),
            leading_comment: None,
            inline_comment: None,
            is_custom_prop: prop.starts_with("--"),
            context: StyleContext::SvgAttribute,
        });
    }

    out.legend_text = legend_text(html);
    out
}

/// Visible text: everything outside `<style>`, `<script>`, HTML comments and
/// tags. Entities are decoded so `&#39;` can never look like a hex color.
pub fn legend_text(html: &str) -> String {
    let mut removed: Vec<(usize, usize)> = Vec::new();
    for regex in [style_block_re(), script_block_re(), html_comment_re()] {
        for found in regex.find_iter(html) {
            removed.push((found.start(), found.end()));
        }
    }
    removed.sort_unstable();

    // Remove the outer constructs, replacing each with a space so words on
    // either side do not glue together and accidentally form a color name.
    let mut clean = String::with_capacity(html.len());
    let mut cursor = 0usize;
    for (start, end) in removed {
        if start > cursor {
            clean.push_str(&html[cursor..start]);
        }
        clean.push(' ');
        cursor = cursor.max(end);
    }
    if cursor < html.len() {
        clean.push_str(&html[cursor..]);
    }

    // Strip tags (replacing each with a space, like the reference).
    let mut visible = String::with_capacity(clean.len());
    let mut i = 0usize;
    while i < clean.len() {
        if clean.as_bytes()[i] == b'<' {
            if let Some(rel) = clean[i..].find('>') {
                visible.push(' ');
                i += rel + 1;
                continue;
            }
            break;
        }
        let Some(ch) = clean[i..].chars().next() else {
            break;
        };
        visible.push(ch);
        i += ch.len_utf8();
    }

    unescape_html(&visible)
}

fn decode_entity(entity: &str) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let value = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(value);
    }
    if let Some(decimal) = entity.strip_prefix('#') {
        let value = decimal.parse::<u32>().ok()?;
        return char::from_u32(value);
    }
    let lower = entity.to_ascii_lowercase();
    let decoded = match lower.as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "middot" => '\u{00b7}',
        "bull" => '\u{2022}',
        "copy" => '\u{00a9}',
        "reg" => '\u{00ae}',
        "trade" => '\u{2122}',
        "times" => '\u{00d7}',
        "divide" => '\u{00f7}',
        "plusmn" => '\u{00b1}',
        "deg" => '\u{00b0}',
        "para" => '\u{00b6}',
        "sect" => '\u{00a7}',
        "euro" => '\u{20ac}',
        "pound" => '\u{00a3}',
        "yen" => '\u{00a5}',
        "cent" => '\u{00a2}',
        "laquo" => '\u{00ab}',
        "raquo" => '\u{00bb}',
        _ => return None,
    };
    Some(decoded)
}

fn unescape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        if let Some(semi) = after.find(';') {
            let entity = &after[1..semi];
            if let Some(ch) = decode_entity(entity) {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(lexed: &LexedCss) -> Vec<(String, String)> {
        lexed
            .declarations
            .iter()
            .map(|d| (d.prop.clone(), d.value.clone()))
            .collect()
    }

    #[test]
    fn parses_basic_declarations_with_lines_and_spans() {
        let css = ":root {\n  --color-text: #35333a;\n  --space-1: 5px;\n}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.declarations.len(), 2);

        let first = &lexed.declarations[0];
        assert_eq!(first.prop, "--color-text");
        assert_eq!(first.value, "#35333a");
        assert_eq!(first.line, 2);
        assert!(first.is_custom_prop);
        assert_eq!(
            css[first.byte_start..first.byte_end].trim(),
            "--color-text: #35333a"
        );

        let second = &lexed.declarations[1];
        assert_eq!(second.prop, "--space-1");
        assert_eq!(second.value, "5px");
        assert_eq!(second.line, 3);
    }

    #[test]
    fn comments_are_preserved_and_do_not_split_declarations() {
        let css = ".a {\n  /* leading note */\n  margin: 7px; /* gap: invented */\n}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.declarations.len(), 1);
        let decl = &lexed.declarations[0];
        assert_eq!(decl.prop, "margin");
        assert_eq!(decl.value, "7px");
        // The comment-only note is attached to the declaration (Python treats
        // leading and inline comments as one attached list).
        assert!(decl
            .attached_comments()
            .any(|comment| comment.contains("leading note")));
        // The trailing comment is inline on the declaration.
        assert!(decl
            .inline_comment
            .as_deref()
            .unwrap_or("")
            .contains("gap: invented"));
        assert!(decl.has_gap_comment());
    }

    #[test]
    fn comment_between_rules_is_standalone_not_attached() {
        let css = ".a{margin:7px}\n/* gap: invented */\n.b{padding:9px}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.declarations.len(), 2);
        assert_eq!(lexed.standalone_comments.len(), 1);
        assert!(lexed.standalone_comments[0].text.contains("invented"));
        for decl in &lexed.declarations {
            assert!(
                !decl.has_gap_comment(),
                "comment between rules must not attach to {}",
                decl.prop
            );
        }
    }

    #[test]
    fn strings_and_urls_hide_delimiters() {
        let css = r#".a {
  content: "; } /* not a comment";
  background: url(data:image/svg+xml;base64,abc);
  color: #fff;
}"#;
        let lexed = lex_css(css);
        let props = props(&lexed);
        assert_eq!(
            props,
            vec![
                (
                    "content".to_string(),
                    r#""; } /* not a comment""#.to_string()
                ),
                (
                    "background".to_string(),
                    "url(data:image/svg+xml;base64,abc)".to_string()
                ),
                ("color".to_string(), "#fff".to_string()),
            ]
        );
    }

    #[test]
    fn brace_inside_top_level_string_does_not_swallow_later_rules() {
        let css = r#"[data-x="a{b"] { color: red }
@media (max-width: 613px) { .a { color: red } }"#;
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.condition, "(max-width: 613px)");
        assert_eq!(condition.line, 2);
        let declarations: Vec<(&str, &str)> = lexed
            .declarations
            .iter()
            .map(|decl| (decl.prop.as_str(), decl.value.as_str()))
            .collect();
        assert_eq!(declarations, vec![("color", "red"), ("color", "red")]);
    }

    #[test]
    fn escaped_quote_in_selector_does_not_swallow_later_rules() {
        let css = ".don\\'t-care { color: red }\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.declarations.len(), 2);
    }

    #[test]
    fn unterminated_quote_between_rules_does_not_swallow_later_rules() {
        let css = "[data-x=\"a] { color: red }\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.conditions[0].line, 2);
    }

    #[test]
    fn brace_inside_supports_string_does_not_swallow_later_rules() {
        let css = "@supports (content: \"{\") { .b { color: red } }\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.condition, "(max-width: 613px)");
        assert_eq!(condition.line, 2);
        let declarations: Vec<(&str, &str)> = lexed
            .declarations
            .iter()
            .map(|decl| (decl.prop.as_str(), decl.value.as_str()))
            .collect();
        assert_eq!(declarations, vec![("color", "red"), ("color", "red")]);
    }

    #[test]
    fn nested_blocks_are_walked() {
        let css = r#"@media (max-width: 600px) {
  .a { margin: 7px; }
  @supports (display: grid) {
    .b { padding: 9px; }
  }
}
.c { color: #fff; }"#;
        let lexed = lex_css(css);
        let props: Vec<String> = lexed.declarations.iter().map(|d| d.prop.clone()).collect();
        assert_eq!(props, vec!["margin", "padding", "color"]);
    }

    #[test]
    fn multi_line_declaration_keeps_start_line() {
        let css = ".a{\n  border-radius:\n    99px\n}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.declarations.len(), 1);
        assert_eq!(lexed.declarations[0].prop, "border-radius");
        assert_eq!(lexed.declarations[0].value, "99px");
        assert_eq!(lexed.declarations[0].line, 2);
    }

    #[test]
    fn html_style_block_offsets_lines() {
        let html = "<!doctype html>\n<style>\n.a { color: #123456; }\n</style>\n";
        let lexed = lex_html(html);
        assert_eq!(lexed.declarations.len(), 1);
        assert_eq!(lexed.declarations[0].line, 3);
        assert_eq!(lexed.declarations[0].context, StyleContext::StyleBlock);
    }

    #[test]
    fn html_style_attribute_is_parsed() {
        let html = "<div style=\"color: #123456; padding: 7px\">x</div>";
        let lexed = lex_html(html);
        assert_eq!(lexed.declarations.len(), 2);
        assert!(lexed
            .declarations
            .iter()
            .all(|d| d.context == StyleContext::StyleAttribute));
        assert_eq!(lexed.declarations[0].prop, "color");
        assert_eq!(lexed.declarations[1].prop, "padding");
    }

    #[test]
    fn svg_presentation_attributes_are_parsed() {
        let html = r##"<svg><rect fill="#654321" stroke='#abcdef' stop-color="#111111" flood-color="#222222" lighting-color="#333333" font-size="12px" stroke-width="2px" /></svg>"##;
        let lexed = lex_html(html);
        let props: Vec<&str> = lexed.declarations.iter().map(|d| d.prop.as_str()).collect();
        assert_eq!(
            props,
            vec![
                "fill",
                "stroke",
                "stop-color",
                "flood-color",
                "lighting-color",
                "font-size",
                "stroke-width"
            ]
        );
        assert!(lexed
            .declarations
            .iter()
            .all(|d| d.context == StyleContext::SvgAttribute));
    }

    #[test]
    fn legend_text_skips_styles_scripts_comments_and_tags() {
        let html = r##"<!doctype html>
<style>.a { color: #fff; }</style>
<script>const x = "#123456";</script>
<!-- hidden #abcdef -->
<body><p>gaps: #abc123, 7px</p><a href="#feed">feed</a> &#8212; done</body>"##;
        let text = legend_text(html);
        assert!(text.contains("#abc123"), "{text}");
        assert!(text.contains("7px"), "{text}");
        assert!(!text.contains("#fff"), "{text}");
        assert!(!text.contains("#123456"), "{text}");
        assert!(!text.contains("#abcdef"), "{text}");
        assert!(text.contains('\u{2014}'), "entity should decode: {text}");
    }

    #[test]
    fn records_top_level_media_condition() {
        let css = "@media (max-width: 613px) {\n  .a { color: red }\n}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.at_rule, ConditionAtRule::Media);
        assert_eq!(condition.at_rule.as_str(), "@media");
        assert_eq!(condition.condition, "(max-width: 613px)");
        assert_eq!(condition.line, 1);
        assert_eq!(
            &css[condition.byte_start..condition.byte_end],
            "@media (max-width: 613px)"
        );
    }

    #[test]
    fn records_container_condition() {
        let css = "@container sidebar (min-width: 30em) { .a { margin: 7px } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.at_rule, ConditionAtRule::Container);
        assert_eq!(condition.at_rule.as_str(), "@container");
        assert_eq!(condition.condition, "sidebar (min-width: 30em)");
        assert_eq!(condition.line, 1);
    }

    #[test]
    fn records_uppercase_at_rule() {
        let css = "@MEDIA (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].at_rule, ConditionAtRule::Media);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
    }

    #[test]
    fn condition_after_import_is_not_glued() {
        let css = "@import url(x);\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.conditions[0].line, 2);
    }

    #[test]
    fn leading_bom_does_not_hide_condition() {
        let css = "\u{feff}@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.condition, "(max-width: 613px)");
        assert_eq!(condition.line, 1);
        assert_eq!(condition.byte_start, '\u{feff}'.len_utf8());
        assert_eq!(
            &css[condition.byte_start..condition.byte_end],
            "@media (max-width: 613px)"
        );
    }

    #[test]
    fn leading_bom_before_import_still_records_condition() {
        let css = "\u{feff}@import url(x);\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.conditions[0].line, 2);
    }

    #[test]
    fn condition_after_standalone_comment_is_clean() {
        let css = "/* note */\n@media (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.standalone_comments.len(), 1);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.conditions[0].line, 2);
    }

    #[test]
    fn comment_inside_prelude_is_stripped() {
        let css = "@media /* narrow */ (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
    }

    #[test]
    fn nested_media_inside_supports_is_recorded() {
        let css = "@supports (display: grid) {\n  @media (max-width: 613px) {\n    .a { color: red }\n  }\n}\n";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(max-width: 613px)");
        assert_eq!(lexed.conditions[0].line, 2);
        let props: Vec<&str> = lexed.declarations.iter().map(|d| d.prop.as_str()).collect();
        assert_eq!(props, vec!["color"]);
    }

    #[test]
    fn nested_conditions_keep_source_order() {
        let css = "@media (min-width: 1px) {\n  .a {\n    @media (max-width: 2px) {\n      color: red;\n    }\n  }\n}\n@container c (min-width: 3px) { .b { margin: 1px } }";
        let lexed = lex_css(css);
        let conditions: Vec<&str> = lexed
            .conditions
            .iter()
            .map(|condition| condition.condition.as_str())
            .collect();
        assert_eq!(
            conditions,
            vec!["(min-width: 1px)", "(max-width: 2px)", "c (min-width: 3px)"]
        );
    }

    #[test]
    fn condition_without_space_after_keyword_is_recorded() {
        let css = "@media(min-width:1px){ .a { color: red } }";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        assert_eq!(lexed.conditions[0].condition, "(min-width:1px)");
    }

    #[test]
    fn longer_at_rule_name_is_not_recorded() {
        let css = "@mediafoo (max-width: 613px) { .a { color: red } }";
        let lexed = lex_css(css);
        assert!(lexed.conditions.is_empty());
    }

    #[test]
    fn plain_rules_and_keyframes_record_no_condition() {
        let css = ".a { color: red }\n@keyframes x { from { opacity: 0 } to { opacity: 1 } }";
        let lexed = lex_css(css);
        assert!(lexed.conditions.is_empty());
    }

    #[test]
    fn multi_line_prelude_keeps_start_line() {
        let css =
            "@media\n  (max-width: 613px)\n  and (min-width: 300px) {\n  .a { color: red }\n}";
        let lexed = lex_css(css);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.line, 1);
        assert!(condition.condition.contains("max-width: 613px"));
        assert!(condition.condition.contains("and"));
        assert!(condition.condition.contains("min-width: 300px"));
    }

    #[test]
    fn html_style_block_offsets_condition_lines() {
        let html = "<!doctype html>\n<style>\n@media (max-width: 613px) {\n  .a { color: #123456; }\n}\n</style>\n";
        let lexed = lex_html(html);
        assert_eq!(lexed.conditions.len(), 1);
        let condition = &lexed.conditions[0];
        assert_eq!(condition.line, 3);
        assert_eq!(condition.byte_start, html.find("@media").unwrap_or(0));
        assert_eq!(
            &html[condition.byte_start..condition.byte_end],
            "@media (max-width: 613px)"
        );
    }
}
