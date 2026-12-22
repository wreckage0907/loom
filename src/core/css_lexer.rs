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
    /// A color or length written by an inline `<script>`.
    Script,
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
    /// Bare `:root` selectors in source order, excluding surrounding trivia.
    pub root_selectors: Vec<Span>,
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

fn record_prelude(src: &Source, lo: usize, hi: usize, out: &mut LexedCss) {
    let Some(first) = first_prelude_content(src, lo, hi) else {
        return;
    };
    if !matches!(src.chars[first], '@' | ':') {
        return;
    }
    let Some((at, end, stripped)) = condition_text(src, lo, hi) else {
        return;
    };
    let text = stripped.trim_matches(is_prelude_filler);
    if text.eq_ignore_ascii_case(":root") {
        out.root_selectors.push(Span {
            start: src.byte(at),
            end: src.byte(end),
            line: src.line(at),
        });
        return;
    }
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
            record_prelude(src, seg_start, i, out);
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
                record_prelude(src, seg_start, i, out);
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
    static_regex!(r"(?is)<script\b([^>]*)>(.*?)(?:</script\s*>|$)")
}

/// Closed scripts only, used to tell `<!--` inside script text from a real
/// HTML comment.
fn closed_script_re() -> &'static Regex {
    static_regex!(r"(?is)<script\b[^>]*>.*?</script\s*>")
}

fn script_src_re() -> &'static Regex {
    static_regex!(r"(?i)(?:^|\s)src\s*=")
}

fn script_type_re() -> &'static Regex {
    static_regex!(r#"(?i)(?:^|\s)type\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#)
}

/// `<script>` bodies are executable JavaScript unless a `type` attribute says
/// otherwise; template, JSON and import-map bodies are data.
fn is_javascript_script_type(attrs: &str) -> bool {
    let Some(captures) = script_type_re().captures(attrs) else {
        return true;
    };
    let value = captures
        .get(1)
        .or_else(|| captures.get(2))
        .or_else(|| captures.get(3))
        .map(|found| found.as_str())
        .unwrap_or("");
    // A MIME type may carry parameters (`text/javascript;charset=utf-8`); only
    // the essence before the first `;` decides whether the body is script.
    let essence = value.split(';').next().unwrap_or("").trim();
    matches!(
        essence.to_ascii_lowercase().as_str(),
        "" | "module"
            | "text/javascript"
            | "application/javascript"
            | "text/ecmascript"
            | "application/ecmascript"
            | "text/jscript"
    )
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

/// Replace every character inside `ranges` with a space (newlines kept), so
/// byte offsets and line numbers are preserved while the ranges' text can no
/// longer match anything.
fn blank_comment_ranges(text: &str, ranges: &[(usize, usize)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for &(start, end) in ranges {
        let start = start.max(cursor);
        let end = end.max(start).min(text.len());
        if start > cursor {
            out.push_str(&text[cursor..start]);
        }
        for ch in text[start..end].chars() {
            if ch == '\n' {
                out.push('\n');
            } else {
                for _ in 0..ch.len_utf8() {
                    out.push(' ');
                }
            }
        }
        cursor = end;
    }
    out.push_str(&text[cursor..]);
    out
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

/// A plain JavaScript string literal (`'…'` or `"…"`): the byte range of its
/// content and the index just past its closing quote.
struct JsLiteral {
    content_start: usize,
    content_end: usize,
    end: usize,
}

/// Read a closed quoted literal at `i`, or `None` when the text there is not a
/// plain single-line string literal.
fn read_js_literal(text: &str, i: usize) -> Option<JsLiteral> {
    let quote = match text.as_bytes().get(i)? {
        b'\'' => b'\'',
        b'"' => b'"',
        _ => return None,
    };
    let mut j = i + 1;
    while j < text.len() {
        match text.as_bytes()[j] {
            b'\\' => {
                j += 1;
                let escaped = text[j..].chars().next()?;
                j += escaped.len_utf8();
            }
            b'\n' => return None,
            byte if byte == quote => {
                return Some(JsLiteral {
                    content_start: i + 1,
                    content_end: j,
                    end: j + 1,
                });
            }
            _ => j += 1,
        }
    }
    None
}

/// Index just past a quoted string, tolerating escapes and an unterminated
/// quote (which runs to the end of the body).
fn skip_js_string(text: &str, i: usize) -> usize {
    let quote = text.as_bytes()[i];
    let mut j = i + 1;
    while j < text.len() {
        match text.as_bytes()[j] {
            b'\\' => {
                j += 1;
                if let Some(escaped) = text[j..].chars().next() {
                    j += escaped.len_utf8();
                }
            }
            byte if byte == quote => return j + 1,
            _ => j += 1,
        }
    }
    text.len()
}

/// Index just past a template literal (unterminated runs to the body end).
fn skip_js_template(text: &str, i: usize) -> usize {
    let mut j = i + 1;
    while j < text.len() {
        match text.as_bytes()[j] {
            b'\\' => {
                j += 1;
                if let Some(escaped) = text[j..].chars().next() {
                    j += escaped.len_utf8();
                }
            }
            b'`' => return j + 1,
            _ => j += 1,
        }
    }
    text.len()
}

fn skip_js_line_comment(text: &str, i: usize) -> usize {
    text[i..]
        .find('\n')
        .map_or(text.len(), |offset| i + offset + 1)
}

fn skip_js_block_comment(text: &str, i: usize) -> usize {
    text[i + 2..]
        .find("*/")
        .map_or(text.len(), |offset| i + 2 + offset + 2)
}

fn skip_js_whitespace(text: &str, mut i: usize) -> usize {
    while i < text.len() {
        match text.as_bytes()[i] {
            b' ' | b'\t' | b'\r' | b'\n' => i += 1,
            _ => break,
        }
    }
    i
}

/// Skip whitespace and JavaScript comments between tokens.
fn skip_js_trivia(text: &str, mut i: usize) -> usize {
    loop {
        i = skip_js_whitespace(text, i);
        if text[i..].starts_with("//") {
            i = skip_js_line_comment(text, i);
            continue;
        }
        if text[i..].starts_with("/*") {
            i = skip_js_block_comment(text, i);
            continue;
        }
        return i;
    }
}

/// Index just past a regex literal at `i`, or `None` when no unescaped `/`
/// closes it before a newline (the slash is then division). A `/` inside a
/// `[...]` character class never ends the literal.
fn skip_js_regex(text: &str, i: usize) -> Option<usize> {
    let mut j = i + 1;
    let mut in_class = false;
    while j < text.len() {
        let ch = text[j..].chars().next()?;
        match ch {
            '\n' => return None,
            '\\' => {
                j += 1;
                let escaped = text[j..].chars().next()?;
                if escaped == '\n' {
                    return None;
                }
                j += escaped.len_utf8();
            }
            '[' => {
                in_class = true;
                j += 1;
            }
            ']' => {
                in_class = false;
                j += 1;
            }
            '/' if !in_class => return Some(j + 1),
            _ => j += ch.len_utf8(),
        }
    }
    None
}

fn js_ident_end(text: &str, start: usize) -> usize {
    let mut i = start;
    while i < text.len() {
        let byte = text.as_bytes()[i];
        if byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Index just past `=` or `+=` at `i`, rejecting comparisons and arrows.
fn js_assignment_end(text: &str, i: usize) -> Option<usize> {
    let rest = text.get(i..)?;
    if rest.starts_with("+=") {
        return Some(i + 2);
    }
    if rest.starts_with('=') {
        let after = text.get(i + 1..)?;
        if after.starts_with('=') || after.starts_with('>') {
            return None;
        }
        return Some(i + 1);
    }
    None
}

/// True when a script literal is the whole assigned value: only spaces,
/// comments, a delimiter or a line break may follow it. A concatenation or
/// method call is runtime-built and stays untraced, including a value that
/// continues on the next line with an operator.
fn js_literal_is_whole_value(text: &str, end: usize) -> bool {
    let mut i = end;
    loop {
        while i < text.len() {
            match text.as_bytes()[i] {
                b' ' | b'\t' | b'\r' => i += 1,
                _ => break,
            }
        }
        if text[i..].starts_with("//") {
            // A line comment runs to a newline, which is a value boundary.
            return true;
        }
        if text[i..].starts_with("/*") {
            i = skip_js_block_comment(text, i);
            continue;
        }
        break;
    }
    if i >= text.len() {
        return true;
    }
    match text.as_bytes()[i] {
        b'\n' => !js_next_line_continues(text, i + 1),
        b';' | b')' | b'}' | b',' => true,
        _ => false,
    }
}

/// True when the next line starts with a token that continues the value
/// expression, such as a binary operator or a method call on the literal.
fn js_next_line_continues(text: &str, mut i: usize) -> bool {
    loop {
        while i < text.len() {
            match text.as_bytes()[i] {
                b' ' | b'\t' | b'\r' => i += 1,
                _ => break,
            }
        }
        if text[i..].starts_with("//") {
            i = skip_js_line_comment(text, i);
            continue;
        }
        if text[i..].starts_with("/*") {
            i = skip_js_block_comment(text, i);
            continue;
        }
        break;
    }
    text[i..].chars().next().is_some_and(|ch| {
        matches!(
            ch,
            '+' | '-'
                | '*'
                | '/'
                | '%'
                | '.'
                | '?'
                | ':'
                | '('
                | '['
                | '<'
                | '>'
                | '='
                | '!'
                | '&'
                | '|'
                | '^'
        )
    })
}

/// The previous significant JavaScript token, used to tell a regex literal
/// from division.
#[derive(Debug, Clone, PartialEq, Eq)]
enum JsPrevToken {
    Char(char),
    Word(String),
    Value,
    Postfix,
}

fn js_expression_position(prev: &Option<JsPrevToken>) -> bool {
    match prev {
        None => true,
        Some(JsPrevToken::Word(word)) => matches!(
            word.as_str(),
            "return" | "typeof" | "case" | "in" | "of" | "void" | "delete" | "throw"
        ),
        Some(JsPrevToken::Char(ch)) => matches!(
            ch,
            '=' | '('
                | ','
                | ':'
                | ';'
                | '['
                | '{'
                | '}'
                | '!'
                | '?'
                | '&'
                | '|'
                | '+'
                | '-'
                | '*'
                | '%'
                | '<'
                | '>'
                | '~'
                | '^'
        ),
        Some(JsPrevToken::Value) => false,
        Some(JsPrevToken::Postfix) => false,
    }
}

/// `backgroundColor` -> `background-color`.
fn camel_to_kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

/// Line bookkeeping for one inline `<script>` body. The document is scanned for
/// line breaks once per body; each declaration then answers its absolute line
/// with a binary search instead of rescanning the document.
struct ScriptScan {
    body_start: usize,
    base_line: usize,
    newlines: Vec<usize>,
}

impl ScriptScan {
    fn new(html: &str, body: &str, body_start: usize) -> Self {
        let newlines = body
            .bytes()
            .enumerate()
            .filter(|(_, byte)| *byte == b'\n')
            .map(|(offset, _)| offset)
            .collect();
        Self {
            body_start,
            base_line: line_of_byte(html, body_start),
            newlines,
        }
    }

    /// Absolute 1-based line of a body-relative byte offset.
    fn line_at(&self, body_offset: usize) -> usize {
        self.base_line + self.newlines.partition_point(|&nl| nl < body_offset)
    }
}

/// Push a declaration written by a script. `value_start`/`value_end` are
/// absolute byte offsets of the string literal content in the HTML document.
fn push_script_decl(
    out: &mut LexedStyles,
    prop: &str,
    value: &str,
    value_start: usize,
    value_end: usize,
    scan: &ScriptScan,
) {
    out.declarations.push(CssDeclaration {
        prop: prop.to_string(),
        value: value.to_string(),
        line: scan.line_at(value_start - scan.body_start),
        byte_start: value_start,
        byte_end: value_end,
        leading_comment: None,
        inline_comment: None,
        is_custom_prop: prop.starts_with("--"),
        context: StyleContext::Script,
    });
}

/// Parse a CSS declaration body written as a script literal (`cssText`,
/// `setAttribute('style', …)`). `base_byte` is where the literal content
/// starts in the HTML document.
fn emit_script_css(body: &str, base_byte: usize, scan: &ScriptScan, out: &mut LexedStyles) {
    let base_line = scan.line_at(base_byte - scan.body_start);
    for mut decl in lex_declaration_body(body).declarations {
        decl.context = StyleContext::Script;
        decl.leading_comment = None;
        decl.inline_comment = None;
        offset_decl(&mut decl, base_line, base_byte);
        out.declarations.push(decl);
    }
}

/// `<expr>.style.cssText = '<css>'` / `+=`.
fn scan_css_text(body: &str, after: usize, scan: &ScriptScan, out: &mut LexedStyles) -> usize {
    let op = skip_js_trivia(body, after);
    let Some(assign_end) = js_assignment_end(body, op) else {
        return op;
    };
    let value_start = skip_js_trivia(body, assign_end);
    let Some(literal) = read_js_literal(body, value_start) else {
        return assign_end;
    };
    if !js_literal_is_whole_value(body, literal.end) {
        return literal.end;
    }
    emit_script_css(
        &body[literal.content_start..literal.content_end],
        scan.body_start + literal.content_start,
        scan,
        out,
    );
    literal.end
}

/// `<expr>.style.setProperty('<prop>', '<value>'[, '<priority>'])`.
fn scan_set_property(body: &str, after: usize, scan: &ScriptScan, out: &mut LexedStyles) -> usize {
    let open = skip_js_trivia(body, after);
    if body.as_bytes().get(open) != Some(&b'(') {
        return open;
    }
    let prop_start = skip_js_trivia(body, open + 1);
    let Some(prop) = read_js_literal(body, prop_start) else {
        return prop_start;
    };
    let comma = skip_js_trivia(body, prop.end);
    if body.as_bytes().get(comma) != Some(&b',') {
        return comma;
    }
    let value_start = skip_js_trivia(body, comma + 1);
    let Some(value) = read_js_literal(body, value_start) else {
        return value_start;
    };
    if !js_literal_is_whole_value(body, value.end) {
        return value.end;
    }
    let prop_text = &body[prop.content_start..prop.content_end];
    let value_text = &body[value.content_start..value.content_end];
    push_script_decl(
        out,
        prop_text,
        value_text,
        scan.body_start + value.content_start,
        scan.body_start + value.content_end,
        scan,
    );
    value.end
}

/// `<expr>.style.<camelProp> = '<value>'` / `+=`.
fn scan_style_property(
    body: &str,
    after: usize,
    scan: &ScriptScan,
    out: &mut LexedStyles,
) -> Option<usize> {
    if body.as_bytes().get(after) != Some(&b'.') {
        return None;
    }
    let name_start = after + 1;
    let name_end = js_ident_end(body, name_start);
    if name_end == name_start {
        return None;
    }
    let after_name = skip_js_trivia(body, name_end);
    let assign_end = js_assignment_end(body, after_name)?;
    let value_start = skip_js_trivia(body, assign_end);
    let Some(literal) = read_js_literal(body, value_start) else {
        return Some(assign_end);
    };
    if !js_literal_is_whole_value(body, literal.end) {
        return Some(literal.end);
    }
    let prop = camel_to_kebab(&body[name_start..name_end]);
    push_script_decl(
        out,
        &prop,
        &body[literal.content_start..literal.content_end],
        scan.body_start + literal.content_start,
        scan.body_start + literal.content_end,
        scan,
    );
    Some(literal.end)
}

/// Follow a `.style` access at `dot`, recognising `setProperty`, `cssText` and
/// a camelCase property assignment. Returns where to resume scanning.
fn scan_style_member(
    body: &str,
    dot: usize,
    scan: &ScriptScan,
    out: &mut LexedStyles,
) -> Option<usize> {
    let after = skip_js_trivia(body, dot + ".style".len());
    let rest = &body[after..];
    if rest.starts_with(".setProperty") {
        let open = after + ".setProperty".len();
        return Some(scan_set_property(body, open, scan, out));
    }
    if rest.starts_with(".cssText") {
        let op = after + ".cssText".len();
        return Some(scan_css_text(body, op, scan, out));
    }
    scan_style_property(body, after, scan, out)
}

/// `<expr>.setAttribute('style', '<css>')`.
fn scan_set_attribute(
    body: &str,
    dot: usize,
    scan: &ScriptScan,
    out: &mut LexedStyles,
) -> Option<usize> {
    let open = dot + ".setAttribute".len();
    let paren = skip_js_trivia(body, open);
    if body.as_bytes().get(paren) != Some(&b'(') {
        return None;
    }
    let name_start = skip_js_trivia(body, paren + 1);
    let name = read_js_literal(body, name_start)?;
    if !body[name.content_start..name.content_end].eq_ignore_ascii_case("style") {
        return Some(name.end);
    }
    let comma = skip_js_trivia(body, name.end);
    if body.as_bytes().get(comma) != Some(&b',') {
        return Some(comma);
    }
    let value_start = skip_js_trivia(body, comma + 1);
    let Some(value) = read_js_literal(body, value_start) else {
        return Some(value_start);
    };
    if !js_literal_is_whole_value(body, value.end) {
        return Some(value.end);
    }
    emit_script_css(
        &body[value.content_start..value.content_end],
        scan.body_start + value.content_start,
        scan,
        out,
    );
    Some(value.end)
}

/// Scan one inline `<script>` body for style writes, skipping JavaScript
/// comments, regex literals and unrelated string / template literals so text
/// that merely mentions `.style` cannot produce a declaration.
fn scan_script_styles(body: &str, scan: &ScriptScan, out: &mut LexedStyles) {
    let mut i = 0usize;
    let mut prev: Option<JsPrevToken> = None;
    while i < body.len() {
        let rest = &body[i..];
        if rest.starts_with("//") {
            i = skip_js_line_comment(body, i);
            continue;
        }
        if rest.starts_with("/*") {
            i = skip_js_block_comment(body, i);
            continue;
        }
        let Some(ch) = rest.chars().next() else {
            break;
        };
        match ch {
            '\'' | '"' => {
                i = skip_js_string(body, i);
                prev = Some(JsPrevToken::Value);
                continue;
            }
            '`' => {
                i = skip_js_template(body, i);
                prev = Some(JsPrevToken::Value);
                continue;
            }
            '/' => {
                if js_expression_position(&prev) {
                    if let Some(end) = skip_js_regex(body, i) {
                        i = end;
                        prev = Some(JsPrevToken::Value);
                        continue;
                    }
                }
                i += 1;
                prev = Some(JsPrevToken::Char('/'));
                continue;
            }
            _ => {}
        }
        if rest.starts_with(".style") {
            i = match scan_style_member(body, i, scan, out) {
                Some(end) => {
                    prev = Some(JsPrevToken::Value);
                    end
                }
                None => {
                    prev = Some(JsPrevToken::Word("style".to_string()));
                    i + ".style".len()
                }
            };
            continue;
        }
        if rest.starts_with(".setAttribute") {
            i = match scan_set_attribute(body, i, scan, out) {
                Some(end) => {
                    prev = Some(JsPrevToken::Value);
                    end
                }
                None => {
                    prev = Some(JsPrevToken::Word("setAttribute".to_string()));
                    i + ".setAttribute".len()
                }
            };
            continue;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '$' {
            let end = js_ident_end(body, i);
            prev = Some(JsPrevToken::Word(body[i..end].to_string()));
            i = end;
            continue;
        }
        if !ch.is_whitespace() {
            // `x++ / 2` is division: a doubled sign leaves a value behind, so
            // the slash that follows can never start a regex literal.
            prev = if matches!(ch, '+' | '-') && prev.as_ref() == Some(&JsPrevToken::Char(ch)) {
                Some(JsPrevToken::Postfix)
            } else {
                Some(JsPrevToken::Char(ch))
            };
        }
        i += ch.len_utf8();
    }
}

/// Lex an HTML artifact into declarations, standalone comments, CSS regions and
/// visible legend text.
pub fn lex_html(html: &str) -> LexedStyles {
    let mut out = LexedStyles::default();
    let mut style_block_ranges: Vec<(usize, usize)> = Vec::new();
    let comment_ranges: Vec<(usize, usize)> = html_comment_re()
        .find_iter(html)
        .map(|found| (found.start(), found.end()))
        .collect();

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

    // 4. Inline `<script>` style writes. A `src=` script loads external code,
    // and a script inside a comment or `<style>` block never runs. Comments are
    // blanked (offsets preserved) before matching, so an unclosed `<script>`
    // inside a comment cannot swallow every later script; discarding its
    // match afterwards would hide them all. Comments starting inside a closed
    // script or style block are script/CSS text, not HTML comments, and stay.
    let closed_script_ranges: Vec<(usize, usize)> = closed_script_re()
        .find_iter(html)
        .map(|found| (found.start(), found.end()))
        .collect();
    let blank_ranges: Vec<(usize, usize)> = comment_ranges
        .iter()
        .copied()
        .filter(|(start, _)| {
            !inside_ranges(*start, &closed_script_ranges)
                && !inside_ranges(*start, &style_block_ranges)
        })
        .collect();
    let script_text = blank_comment_ranges(html, &blank_ranges);
    for captures in script_block_re().captures_iter(&script_text) {
        let Some(whole) = captures.get(0) else {
            continue;
        };
        if inside_ranges(whole.start(), &style_block_ranges)
            || inside_ranges(whole.start(), &comment_ranges)
        {
            continue;
        }
        if captures
            .get(1)
            .is_some_and(|attrs| script_src_re().is_match(attrs.as_str()))
        {
            continue;
        }
        let attrs = captures.get(1).map(|attrs| attrs.as_str()).unwrap_or("");
        if !is_javascript_script_type(attrs) {
            continue;
        }
        let Some(body) = captures.get(2) else {
            continue;
        };
        let body_text = body.as_str();
        let scan = ScriptScan::new(html, body_text, body.start());
        scan_script_styles(body_text, &scan, &mut out);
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

    fn html_props(lexed: &LexedStyles) -> Vec<(String, String)> {
        lexed
            .declarations
            .iter()
            .map(|d| (d.prop.clone(), d.value.clone()))
            .collect()
    }

    #[test]
    fn only_bare_root_rules_have_root_selector_spans() {
        let css = r#"/* :root {} */ :root /* base */ { --label: ":root {"; }
            @media print { :ROOT { --ink: var(--text); } }
            :root .child, [title=":root"] { color: var(--ink); }"#;
        let selectors: Vec<_> = lex_css(css)
            .root_selectors
            .iter()
            .map(|span| &css[span.start..span.end])
            .collect();
        assert_eq!(selectors, [":root", ":ROOT"]);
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

    #[test]
    fn script_style_property_writes_are_declarations() {
        let html = "<!doctype html>\n<div></div>\n<script>\nconst el = document.body;\nel.style.backgroundColor = '#f00';\n</script>";
        let lexed = lex_html(html);
        assert_eq!(lexed.declarations.len(), 1);
        let decl = &lexed.declarations[0];
        assert_eq!(decl.prop, "background-color");
        assert_eq!(decl.value, "#f00");
        assert_eq!(decl.line, 5);
        assert_eq!(decl.context, StyleContext::Script);
        assert_eq!(&html[decl.byte_start..decl.byte_end], "#f00");
        assert!(!decl.is_custom_prop);
        assert_eq!(decl.leading_comment, None);
        assert_eq!(decl.inline_comment, None);
    }

    #[test]
    fn script_style_writes_accept_plus_equals_and_double_quotes() {
        let html = r##"<script>el.style.padding += '13px'; el.style.color = "#123456";</script>"##;
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![
                ("padding".to_string(), "13px".to_string()),
                ("color".to_string(), "#123456".to_string()),
            ]
        );
        assert!(lexed
            .declarations
            .iter()
            .all(|decl| decl.context == StyleContext::Script));
    }

    #[test]
    fn script_set_property_forms_are_parsed() {
        let html = "<script>\nel.style.setProperty('--x', '#123456', 'important');\nel.style.setProperty(\"padding\", '13px');\n</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![
                ("--x".to_string(), "#123456".to_string()),
                ("padding".to_string(), "13px".to_string()),
            ]
        );
        assert!(lexed.declarations[0].is_custom_prop);
        assert!(!lexed.declarations[1].is_custom_prop);
        assert_eq!(lexed.declarations[0].line, 2);
        assert_eq!(lexed.declarations[1].line, 3);
    }

    #[test]
    fn script_css_text_and_set_attribute_are_parsed_as_declaration_bodies() {
        let html = r#"<script>el.style.cssText = 'color:#f00; padding:13px'; el.setAttribute('style', "margin:7px")</script>"#;
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![
                ("color".to_string(), "#f00".to_string()),
                ("padding".to_string(), "13px".to_string()),
                ("margin".to_string(), "7px".to_string()),
            ]
        );
        assert!(lexed
            .declarations
            .iter()
            .all(|decl| decl.context == StyleContext::Script));
        assert_eq!(
            &html[lexed.declarations[0].byte_start..lexed.declarations[0].byte_end],
            "color:#f00"
        );
        assert_eq!(
            &html[lexed.declarations[2].byte_start..lexed.declarations[2].byte_end],
            "margin:7px"
        );
    }

    #[test]
    fn script_comments_and_unrelated_strings_do_not_produce_declarations() {
        let html = "<script>\n// el.style.color = '#f00'\n/* el.style.padding = '13px' */\nconst note = \"el.style.margin = '7px'\";\nel.style.color = '#123456';\n</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#123456".to_string())]
        );
        assert_eq!(lexed.declarations[0].line, 5);
    }

    #[test]
    fn script_with_src_is_ignored() {
        let html = r#"<script src="theme.js">el.style.color = '#f00'</script><script>el.style.padding = '13px'</script>"#;
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("padding".to_string(), "13px".to_string())]
        );
    }

    #[test]
    fn script_inside_html_comment_is_ignored() {
        let html = "<!-- <script>el.style.color = '#f00'</script> --><script>el.style.color = '#123456'</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#123456".to_string())]
        );
    }

    #[test]
    fn script_after_unclosed_script_in_html_comment_is_scanned() {
        let html = "<!-- <script> analytics -->\n<script>el.style.color = '#f00'</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
        assert_eq!(lexed.declarations[0].line, 2);
    }

    #[test]
    fn comment_markers_inside_script_text_do_not_hide_writes() {
        let html = "<script>\n<!--\nel.style.color = '#f00';\n//-->\n</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );

        let html = "<script>const a = '<!--'; el.style.color = '#f00'; const b = '-->';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn script_write_before_next_line_comment_is_a_declaration() {
        let html = "<script>el.style.color = '#f00'\n// note\n</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );

        let html = "<script>el.style.color = '#f00'\n/* note */\n</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn unclosed_script_at_eof_is_scanned() {
        let html = "<!doctype html>\n<p>before</p>\n<script>el.style.color = '#f00'";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
        let decl = &lexed.declarations[0];
        assert_eq!(decl.line, 3);
        assert_eq!(&html[decl.byte_start..decl.byte_end], "#f00");
        let visible = legend_text(html);
        assert!(visible.contains("before"), "{visible:?}");
        assert!(!visible.contains("el.style"), "{visible:?}");
    }

    #[test]
    fn closed_script_followed_by_markup_is_unchanged() {
        let html = "<script>el.style.color = '#f00'</script>\n<p>after</p>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
        assert_eq!(lexed.declarations[0].line, 1);
        let visible = legend_text(html);
        assert!(visible.contains("after"), "{visible:?}");
        assert!(!visible.contains("el.style"), "{visible:?}");
    }

    #[test]
    fn script_template_literals_are_ignored() {
        let html = "<script>el.style.color = `#f00`; el.style.padding = `${size}px`; el.style.margin = `${'7'}px`</script>";
        let lexed = lex_html(html);
        assert!(lexed.declarations.is_empty(), "{:?}", html_props(&lexed));
    }

    #[test]
    fn script_regex_literals_do_not_produce_or_hide_declarations() {
        let html = "<script>const re = /el.style.color = '#f00'/;</script>";
        let lexed = lex_html(html);
        assert!(
            lexed.declarations.is_empty(),
            "a regex body must not become a declaration: {:?}",
            html_props(&lexed)
        );

        let html = "<script>const re = /don't/; el.style.color = '#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn script_write_lines_follow_a_multi_line_body() {
        let html = "<!doctype html>\n<div></div>\n<script>\nconst el = document.querySelector('#x');\n\n\nel.style.color = '#f00';\n\nel.style.padding = '13px';\nel.style.cssText =\n  'margin:7px; border-color:#123456';\n</script>\n";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![
                ("color".to_string(), "#f00".to_string()),
                ("padding".to_string(), "13px".to_string()),
                ("margin".to_string(), "7px".to_string()),
                ("border-color".to_string(), "#123456".to_string()),
            ]
        );
        let lines: Vec<usize> = lexed.declarations.iter().map(|decl| decl.line).collect();
        assert_eq!(lines, vec![7, 9, 11, 11]);
        for decl in &lexed.declarations {
            assert_eq!(
                &html[decl.byte_start..decl.byte_end],
                match decl.prop.as_str() {
                    "color" => "#f00",
                    "padding" => "13px",
                    "margin" => "margin:7px",
                    other => {
                        assert_eq!(other, "border-color");
                        "border-color:#123456"
                    }
                }
            );
        }
    }

    #[test]
    fn script_postfix_increment_before_division_does_not_hide_writes() {
        for (body, prop) in [
            (
                "let i = 0; i++ / 2; el.style.color = '#f00';",
                ("color", "#f00"),
            ),
            (
                "let i = 0; i-- / 2; el.style.padding = '13px'; // done",
                ("padding", "13px"),
            ),
        ] {
            let html = format!("<script>{body}</script>");
            let lexed = lex_html(&html);
            assert_eq!(
                html_props(&lexed),
                vec![(prop.0.to_string(), prop.1.to_string())],
                "{body}"
            );
        }
    }

    #[test]
    fn script_division_does_not_hide_later_writes() {
        let html = "<script>const a = 10; const b = a / 2; el.style.color = '#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );

        let html = "<script>x = y / 2; el.style.color = '#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn script_regex_with_character_class_is_skipped() {
        let html = "<script>const re = /[/']+/; el.style.color = '#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn script_concatenated_values_are_not_declarations() {
        for expression in [
            "'#f00' + x",
            "'#f00' || x",
            "'#f00'.trim()",
            "'#f00' ? a : b",
        ] {
            let html = format!("<script>el.style.color = {expression};</script>");
            let lexed = lex_html(&html);
            assert!(
                lexed.declarations.is_empty(),
                "{expression} must not be traced: {:?}",
                html_props(&lexed)
            );
        }

        let html = "<script>el.style.setProperty('color', '#f00' + x); \
                    el.setAttribute('style', 'padding:13px' + x); \
                    el.style.cssText = 'color:#f00' + x;</script>";
        let lexed = lex_html(html);
        assert!(
            lexed.declarations.is_empty(),
            "concatenated call arguments must not be traced: {:?}",
            html_props(&lexed)
        );
    }

    #[test]
    fn script_newline_continued_values_are_not_declarations() {
        for expression in ["'#f00'\n+ x", "'#f00'\n.trim()", "'#f00'\n(function(){})()"] {
            let html = format!("<script>el.style.color = {expression};</script>");
            let lexed = lex_html(&html);
            assert!(
                lexed.declarations.is_empty(),
                "{expression} is continued on the next line: {:?}",
                html_props(&lexed)
            );
        }

        let html = "<script>el.style.color = '#f00'\n;</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }

    #[test]
    fn script_whole_literal_values_are_declarations() {
        let cases = [
            "<script>el.style.color = '#f00';</script>",
            "<script>el.style.color = '#f00'\n</script>",
            "<script>el.style.color = '#f00' // note\nconst x = 1;</script>",
            "<script>if (ok) { el.style.color = '#f00' }</script>",
            "<script>fn(el.style.color = '#f00')</script>",
        ];
        for html in cases {
            let lexed = lex_html(html);
            assert_eq!(
                html_props(&lexed),
                vec![("color".to_string(), "#f00".to_string())],
                "{html}"
            );
        }

        let html = "<script>el.style.setProperty('color', '#f00'); \
                    el.setAttribute('style', 'padding:13px'); \
                    el.style.cssText = 'color:#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(lexed.declarations.len(), 3, "{:?}", html_props(&lexed));
    }

    #[test]
    fn script_type_mime_parameters_are_stripped() {
        for kind in [
            "text/javascript;charset=utf-8",
            "text/javascript; charset=utf-8",
            "application/javascript;",
            "TEXT/JAVASCRIPT;CHARSET=UTF-8",
        ] {
            let html = format!(r#"<script type="{kind}">el.style.color = '#f00'</script>"#);
            let lexed = lex_html(&html);
            assert_eq!(
                html_props(&lexed),
                vec![("color".to_string(), "#f00".to_string())],
                "{kind} is a JavaScript MIME essence"
            );
        }
    }

    #[test]
    fn script_trivia_between_style_and_member_is_allowed() {
        for body in ["el.style /*x*/ .color = '#f00'", "el.style .color = '#f00'"] {
            let html = format!("<script>{body};</script>");
            let lexed = lex_html(&html);
            assert_eq!(
                html_props(&lexed),
                vec![("color".to_string(), "#f00".to_string())],
                "{body}"
            );
        }

        for body in [
            "el.stylesheet.color = '#f00'",
            "el.styleSheet.color = '#f00'",
        ] {
            let html = format!("<script>{body};</script>");
            let lexed = lex_html(&html);
            assert!(
                lexed.declarations.is_empty(),
                "{body} is not a style write: {:?}",
                html_props(&lexed)
            );
        }
    }

    #[test]
    fn non_javascript_script_types_are_ignored() {
        for kind in [
            "application/json",
            "text/template",
            "application/ld+json",
            "importmap",
            "text/x-handlebars",
            "application/json;charset=utf-8",
            "text/template;charset=x",
        ] {
            let html = format!(r#"<script type="{kind}">el.style.color = '#f00'</script>"#);
            let lexed = lex_html(&html);
            assert!(
                lexed.declarations.is_empty(),
                "{kind} bodies are data, not script: {:?}",
                html_props(&lexed)
            );
        }

        for html in [
            r#"<script type="module">el.style.color = '#f00'</script>"#,
            r#"<script TYPE="Text/JavaScript">el.style.color = '#f00'</script>"#,
            "<script>el.style.color = '#f00'</script>",
        ] {
            let lexed = lex_html(html);
            assert_eq!(
                html_props(&lexed),
                vec![("color".to_string(), "#f00".to_string())],
                "{html}"
            );
        }
    }

    #[test]
    fn script_comments_between_tokens_are_skipped() {
        let html = "<script>el.style.color = /* note */ '#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );

        let html = "<script>el.style.setProperty(/* n */ 'color', 'red');</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "red".to_string())]
        );

        let html = "<script>el.style.color =\n// note\n'#f00';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );

        let html = "<script>el.style.setProperty('color', // n\n 'red');</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "red".to_string())]
        );
    }

    #[test]
    fn non_dom_style_writes_are_matched_by_shape() {
        let html = "<script>obj.style.color = 'red';</script>";
        let lexed = lex_html(html);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "red".to_string())]
        );
    }

    #[test]
    fn script_scanner_is_total_on_unicode_and_unterminated_input() {
        let cases = [
            "<p>é 😀</p><script>const café = '😀'; el.style.color = '#f00';</script>",
            "<script>const café = '😀'; el.style.color = '#f00'</script>",
            "<script>const é = 1; el.style</script>",
            "<script>el.style.color = 'x",
            "<script>el.style.color = '#f00'; const s = 'x",
            "<script>/* unterminated",
            "<script>const s = `unterminated",
            "<script>// unterminated",
            "<script>el.style.color = '#f00'; /*",
            "<script>el.style.color = '#f00'; `",
            "<script>el.style.color = '#f00'; /unterminated",
        ];
        for html in cases {
            let lexed = lex_html(html);
            for decl in &lexed.declarations {
                assert!(
                    decl.byte_start <= decl.byte_end && decl.byte_end <= html.len(),
                    "{html}: bad span"
                );
                assert!(
                    html.is_char_boundary(decl.byte_start) && html.is_char_boundary(decl.byte_end),
                    "{html}: span is not a char boundary"
                );
                assert!(decl.line >= 1, "{html}: bad line");
            }
        }

        let lexed = lex_html(cases[0]);
        assert_eq!(
            html_props(&lexed),
            vec![("color".to_string(), "#f00".to_string())]
        );
    }
}
