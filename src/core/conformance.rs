//! Strict conformance gate.
//!
//! It started as a port of an earlier Python checker and closes that version's
//! holes:
//!
//! * **Prefix-agnostic pools** — any `--*` custom property whose value parses
//!   as a color enters the color pool (`--ink-*`, `--surface-*`, `--bg-*`, …),
//!   and any `--*` value that parses as a length is classified with name
//!   segment hints (unknown prefixes join the `any` union pool).
//! * **Local custom-property validation** — `--mine: 7px` is checked, and
//!   undefined `var(--missing)` fails. `var(...)` calls are stripped but the
//!   remaining literal parts of the declaration are still checked.
//! * **Legend cross-check** — every gap-declared value must appear in the
//!   visible legend text.
//! * **Zero semantics** — strict mode matches Python (a structural zero must
//!   come from `tokens.css`); `--lenient` always passes `0` / `0px`.
//! * **`COLOR_SKIP_PROPS`** — font families, animation names, content strings,
//!   counters, quotes and grid areas never produce phantom color violations.
//! * **YAML deterministic rules** — all seven `EnforceRule` kinds plus the
//!   guidance checklist.
//!
//! Everything here is pure: no filesystem, clock or environment access.

use std::collections::{HashMap, HashSet};

use regex::Regex;
use serde::Serialize;

use crate::config::{CheckMode, EnforceRule, MergedRule, PatternScope, RulePolarity};
use crate::core::css_lexer::{lex_css, lex_html, CssDeclaration, CssRegion, LexedStyles};
use crate::core::normalize::{extract_colors, extract_lengths, format_px, normalize_px, Rgba};

/// A single check failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Violation {
    /// Stable rule id (`off-system-color`, `undefined-var`, a YAML rule id, …).
    pub rule: String,
    /// 1-based line in the artifact.
    pub line: usize,
    /// Declaration property (empty for file-level rules).
    pub prop: String,
    /// Offending token / value.
    pub value: String,
    /// Human-readable explanation (kept close to the Python messages).
    pub message: String,
    /// A concrete suggestion for fixing the violation.
    pub fix: String,
}

/// Gap values that were actually exempted during the check.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GapSummary {
    pub colors: Vec<String>,
    pub lengths: Vec<String>,
}

/// Counters for the report / `--json` payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CheckStats {
    pub declarations_checked: usize,
    pub colors_checked: usize,
    pub lengths_checked: usize,
    pub rules_evaluated: usize,
}

/// A guidance rule surfaced to critics / `loom context`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuidanceItem {
    pub id: String,
    pub text: String,
    pub polarity: RulePolarity,
}

/// The complete check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub mode: CheckMode,
    pub violations: Vec<Violation>,
    pub gaps_used: GapSummary,
    pub stats: CheckStats,
    #[serde(rename = "guidanceChecklist")]
    pub guidance_checklist: Vec<GuidanceItem>,
}

/// Options for a check run.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOptions {
    pub mode: CheckMode,
    pub root_em_px: f64,
    pub rules: Vec<MergedRule>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            mode: CheckMode::Strict,
            root_em_px: 16.0,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LengthKind {
    Type,
    Spacing,
    Radius,
    Border,
    Shadow,
    /// Unknown custom-property prefix: match the union of every pool.
    Any,
}

impl LengthKind {
    fn pool_name(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Spacing => "spacing",
            Self::Radius => "radius",
            Self::Border => "border",
            Self::Shadow => "shadow",
            Self::Any => "any",
        }
    }
}

/// Where a checked length appeared, which selects the repair hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LengthSite {
    /// A declaration value, where `var()` is a valid replacement.
    Declaration,
    /// An `@media` / `@container` condition, where `var()` is not allowed.
    Condition,
}

/// Pixels rounded to two decimals, stored as integer hundredths so the pool
/// can live in a `HashSet`.
type PxKey = i64;

fn px_key(px: f64) -> PxKey {
    (normalize_px(px) * 100.0).round() as PxKey
}

fn px_from_key(key: PxKey) -> f64 {
    key as f64 / 100.0
}

/// Value pools harvested from `tokens.css`.
#[derive(Debug, Clone, Default)]
pub struct TokenPools {
    color_exact: HashSet<String>,
    color_rgb: HashSet<(u8, u8, u8)>,
    type_lengths: HashSet<PxKey>,
    space_lengths: HashSet<PxKey>,
    radius_lengths: HashSet<PxKey>,
    border_lengths: HashSet<PxKey>,
    shadow_lengths: HashSet<PxKey>,
    any_lengths: HashSet<PxKey>,
    /// Custom-property definitions, used to resolve `var(...)`.
    vars: HashMap<String, String>,
    /// Tokens whose prefix gave no length hint (informational).
    unclassified: Vec<String>,
    /// Custom properties holding exactly one literal length, in source order.
    /// Fix hints name these, so a suggestion is always a token the system has.
    length_tokens: Vec<LengthToken>,
    /// Custom properties declared more than once with different values, such
    /// as a dark-theme override.
    redefined: HashSet<String>,
}

#[derive(Debug, Clone)]
struct LengthToken {
    name: String,
    kind: LengthKind,
    key: PxKey,
}

impl TokenPools {
    /// Parse every declaration in `tokens.css` and build the value pools.
    ///
    /// Both the light `:root` block and the `[data-theme="dark"]` block are
    /// covered by the lexer, so colors from either theme are accepted.
    pub fn from_tokens_css(tokens_css: &str, root_em_px: f64) -> Self {
        let mut pools = Self::default();
        let mut shapes: HashMap<String, Option<PxKey>> = HashMap::new();

        for decl in &lex_css(tokens_css).declarations {
            for (_, rgba) in extract_colors(&decl.value, true) {
                pools.color_exact.insert(rgba.rgba_key());
                pools.color_rgb.insert(rgba.rgb_tuple());
            }

            let found = extract_lengths(&decl.value, root_em_px);
            let lens: HashSet<PxKey> = found.iter().map(|(_, px)| px_key(*px)).collect();

            if decl.is_custom_prop {
                pools.vars.insert(decl.prop.clone(), decl.value.clone());

                let single = match found.as_slice() {
                    [(literal, px)] if decl.value.trim() == literal => Some(px_key(*px)),
                    _ => None,
                };
                if shapes
                    .insert(decl.prop.clone(), single)
                    .is_some_and(|prev| prev != single)
                {
                    pools.redefined.insert(decl.prop.clone());
                }

                // Reference parity: `--color-*` tokens contribute colors (above)
                // but never lengths.
                if !decl.prop.to_ascii_lowercase().starts_with("--color") {
                    let kind = classify_custom_prop(&decl.prop);
                    if kind == LengthKind::Any {
                        pools.unclassified.push(decl.prop.clone());
                    }
                    pools.add_lengths(kind, &lens);
                    if let Some(key) = single {
                        pools.length_tokens.push(LengthToken {
                            name: decl.prop.clone(),
                            kind,
                            key,
                        });
                    }
                }
            } else if let Some(kind) = length_kind(&decl.prop) {
                pools.add_lengths(kind, &lens);
            }
        }

        pools.recompute_any_lengths();
        pools
    }

    fn add_lengths(&mut self, kind: LengthKind, lens: &HashSet<PxKey>) {
        match kind {
            LengthKind::Type => self.type_lengths.extend(lens.iter().copied()),
            LengthKind::Spacing => self.space_lengths.extend(lens.iter().copied()),
            LengthKind::Radius => self.radius_lengths.extend(lens.iter().copied()),
            LengthKind::Border => self.border_lengths.extend(lens.iter().copied()),
            LengthKind::Shadow => self.shadow_lengths.extend(lens.iter().copied()),
            LengthKind::Any => {
                self.type_lengths.extend(lens.iter().copied());
                self.space_lengths.extend(lens.iter().copied());
                self.radius_lengths.extend(lens.iter().copied());
                self.border_lengths.extend(lens.iter().copied());
                self.shadow_lengths.extend(lens.iter().copied());
            }
        }
    }

    fn recompute_any_lengths(&mut self) {
        let mut union = HashSet::new();
        union.extend(self.type_lengths.iter().copied());
        union.extend(self.space_lengths.iter().copied());
        union.extend(self.radius_lengths.iter().copied());
        union.extend(self.border_lengths.iter().copied());
        union.extend(self.shadow_lengths.iter().copied());
        self.any_lengths = union;
    }

    fn length_pool(&self, kind: LengthKind) -> &HashSet<PxKey> {
        match kind {
            LengthKind::Type => &self.type_lengths,
            LengthKind::Spacing => &self.space_lengths,
            LengthKind::Radius => &self.radius_lengths,
            LengthKind::Border => &self.border_lengths,
            LengthKind::Shadow => &self.shadow_lengths,
            LengthKind::Any => &self.any_lengths,
        }
    }

    /// Up to two tokens from the pool for `kind` whose value is closest to
    /// `key`, as `(name, key)`. A token redefined with another value (a theme
    /// override) is skipped, since no single value would be true for it. A
    /// value appears once, under the first name that declares it; ties go to
    /// the smaller value.
    fn nearest_tokens(&self, kind: LengthKind, key: PxKey) -> Vec<(&str, PxKey)> {
        let mut seen = HashSet::new();
        let mut candidates: Vec<(&str, PxKey)> = self
            .length_tokens
            .iter()
            .filter(|t| kind == LengthKind::Any || t.kind == kind || t.kind == LengthKind::Any)
            .filter(|t| !self.redefined.contains(&t.name))
            .filter(|t| seen.insert(t.key))
            .map(|t| (t.name.as_str(), t.key))
            .collect();
        candidates.sort_by_key(|(_, k)| ((k - key).abs(), *k));
        candidates.truncate(2);
        candidates
    }

    /// Up to [`BREAKPOINT_SCALE_CAP`] breakpoint tokens, sorted ascending by
    /// value for display, as `(name, key)`. The tokens kept are the ones
    /// closest to `key`, so a far-off value still lists a nearby scale. A
    /// breakpoint token is a single-literal-length custom property whose name
    /// has a `screen`, `screens`, `breakpoint`, `breakpoints` or `bp` segment
    /// when split on `-` / `_`. Redefined tokens are skipped, a value appears
    /// once under the first name, and ties go to the smaller value.
    fn closest_breakpoint_tokens(&self, key: PxKey) -> Vec<(&str, PxKey)> {
        let mut seen = HashSet::new();
        let mut candidates: Vec<(&str, PxKey)> = self
            .length_tokens
            .iter()
            .filter(|t| !self.redefined.contains(&t.name))
            .filter(|t| is_breakpoint_name(&t.name))
            .filter(|t| seen.insert(t.key))
            .map(|t| (t.name.as_str(), t.key))
            .collect();
        candidates.sort_by_key(|(_, k)| ((k - key).abs(), *k));
        candidates.truncate(BREAKPOINT_SCALE_CAP);
        candidates.sort_by_key(|(_, k)| *k);
        candidates
    }

    /// Number of exact colors in the pool (useful for diagnostics/tests).
    pub fn color_pool_size(&self) -> usize {
        self.color_exact.len()
    }

    /// Number of lengths in a named pool (`type`, `spacing`, `radius`,
    /// `border`, `shadow`, or `any`).
    pub fn length_pool_size(&self, kind: &str) -> usize {
        match kind {
            "type" => self.type_lengths.len(),
            "spacing" => self.space_lengths.len(),
            "radius" => self.radius_lengths.len(),
            "border" => self.border_lengths.len(),
            "shadow" => self.shadow_lengths.len(),
            "any" => self.any_lengths.len(),
            _ => 0,
        }
    }

    /// Custom properties defined in `tokens.css`.
    pub fn custom_property_count(&self) -> usize {
        self.vars.len()
    }

    /// Tokens whose prefix produced no length hint.
    pub fn unclassified(&self) -> &[String] {
        &self.unclassified
    }
}

/// Classify a custom property by name segments.
///
/// `--border-radius` prefers `radius`; `--border-hairline` is `border`;
/// `--ink-primary` / `--surface-subtle` / `--bg-card` have no length hint and
/// therefore use the `any` union pool, exactly like Python's unknown prefix.
fn classify_custom_prop(prop: &str) -> LengthKind {
    let segments: Vec<String> = prop
        .trim_start_matches('-')
        .split(['-', '_'])
        .map(|segment| segment.to_ascii_lowercase())
        .collect();

    let has = |needles: &[&str]| {
        segments
            .iter()
            .any(|segment| needles.contains(&segment.as_str()))
    };

    if has(&["radius", "round", "corner", "corners"]) {
        LengthKind::Radius
    } else if has(&["border", "stroke", "outline"]) {
        LengthKind::Border
    } else if has(&["shadow", "elevation"]) {
        LengthKind::Shadow
    } else if has(&[
        "space", "spacing", "gap", "pad", "padding", "margin", "inset",
    ]) {
        LengthKind::Spacing
    } else if has(&["type", "font", "text", "typography"]) {
        LengthKind::Type
    } else {
        LengthKind::Any
    }
}

/// Property → length pool for a normal (non-custom) declaration.
///
/// This mirrors the reference `length_kind()` exactly so that
/// `font-size` never accepts a border token and `padding` never accepts a
/// radius token.
fn length_kind(prop: &str) -> Option<LengthKind> {
    let p = prop.trim().to_ascii_lowercase();
    if p.is_empty() || p.starts_with('@') {
        return None;
    }
    if p.contains("radius") {
        return Some(LengthKind::Radius);
    }
    if p == "border"
        || p.starts_with("border-")
        || matches!(p.as_str(), "outline" | "outline-width" | "column-rule")
    {
        return Some(LengthKind::Border);
    }
    if matches!(
        p.as_str(),
        "box-shadow" | "text-shadow" | "filter" | "drop-shadow"
    ) {
        return Some(LengthKind::Shadow);
    }
    if matches!(
        p.as_str(),
        "font-size" | "font" | "line-height" | "letter-spacing" | "word-spacing"
    ) {
        return Some(LengthKind::Type);
    }
    if matches!(
        p.as_str(),
        "top" | "right" | "bottom" | "left" | "inset" | "gap" | "flex-basis"
    ) || p.starts_with("padding")
        || p.starts_with("margin")
        || p.starts_with("gap")
        || p.starts_with("row-gap")
        || p.starts_with("column-gap")
        || p.starts_with("inset")
        || p.starts_with("scroll-margin")
        || p.starts_with("scroll-padding")
        || p.starts_with("place-")
        || p.ends_with("width")
        || p.ends_with("height")
    {
        return Some(LengthKind::Spacing);
    }
    None
}

/// Pool for a declaration's lengths, including local custom properties.
fn decl_length_kind(prop: &str) -> Option<LengthKind> {
    let p = prop.trim().to_ascii_lowercase();
    if p.starts_with("--") {
        Some(classify_custom_prop(&p))
    } else {
        length_kind(&p)
    }
}

/// Properties whose values may contain words that look like color names but
/// are not colors. Mirrors Python's set and adds the counter/grid/quote
/// properties called out in the plan.
fn is_color_skip_prop(prop: &str) -> bool {
    let p = prop.trim().to_ascii_lowercase();
    matches!(
        p.as_str(),
        "font"
            | "font-family"
            | "content"
            | "animation"
            | "animation-name"
            | "transition"
            | "transition-property"
            | "grid-template-areas"
            | "grid-area"
            | "container-name"
            | "view-transition-name"
            | "will-change"
            | "d"
            | "font-variant"
            | "font-variant-numeric"
            | "scroll-behavior"
            | "font-feature-settings"
            | "-webkit-font-smoothing"
            | "counter-reset"
            | "counter-increment"
            | "quotes"
    )
}

fn var_re() -> &'static Regex {
    static_regex!(r"var\(\s*(--[A-Za-z0-9_-]+)\s*(,[^()]*(?:\([^()]*\)[^()]*)*)?\)")
}

fn contains_var_call(value: &str) -> bool {
    value.contains("var(") || value.contains("VAR(") || value.contains("Var(")
}

/// Remove `var(--defined)` calls (trusted) and return the fallback of an
/// undefined one so its literal values can still be checked.
///
/// Defined-variable fallbacks are intentionally ignored, matching Python.
fn strip_vars(value: &str, vmap: &HashMap<String, String>) -> (String, Vec<String>) {
    let re = var_re();
    let mut undefined = Vec::new();
    let mut current = value.to_string();

    for _ in 0..64 {
        let mut replaced_any = false;
        let next = re
            .replace_all(&current, |captures: &regex::Captures<'_>| {
                let name = captures.get(1).map(|m| m.as_str()).unwrap_or("");
                replaced_any = true;
                if vmap.contains_key(name) {
                    " ".to_string()
                } else {
                    undefined.push(name.to_string());
                    match captures.get(2) {
                        Some(fallback) => fallback.as_str()[1..].to_string(),
                        None => " ".to_string(),
                    }
                }
            })
            .into_owned();

        if !replaced_any || next == current {
            break;
        }
        current = next;
    }

    (current, undefined)
}

/// Check an HTML artifact or a standalone CSS document against `tokens_css`.
pub fn check_artifact(html_or_css: &str, tokens_css: &str, opts: &CheckOptions) -> CheckReport {
    let pools = TokenPools::from_tokens_css(tokens_css, opts.root_em_px);
    let lexed = lex_input(html_or_css);

    let mut legend_required = opts.mode == CheckMode::Strict;
    let mut guidance_checklist = Vec::new();
    for rule in &opts.rules {
        match &rule.enforce {
            Some(EnforceRule::RequireLegendSync) => legend_required = true,
            Some(_) => {}
            None => guidance_checklist.push(GuidanceItem {
                id: rule.id.clone(),
                text: rule.text.clone(),
                polarity: rule.polarity,
            }),
        }
    }

    let mut gap_colors: HashMap<(u8, u8, u8), String> = HashMap::new();
    let mut gap_lengths: HashMap<PxKey, String> = HashMap::new();

    for comment in &lexed.standalone_comments {
        if !comment.text.to_ascii_lowercase().contains("gap") {
            continue;
        }
        for (token, rgba) in extract_colors(&comment.text, false) {
            gap_colors
                .entry(rgba.rgb_tuple())
                .or_insert_with(|| format!("manifest line {} ({})", comment.line, token));
        }
        for (token, px) in extract_lengths(&comment.text, opts.root_em_px) {
            gap_lengths
                .entry(px_key(px))
                .or_insert_with(|| format!("manifest line {} ({})", comment.line, token));
        }
    }

    for decl in &lexed.declarations {
        if !decl.has_gap_comment() {
            continue;
        }
        for (token, rgba) in extract_colors(&decl.value, true) {
            gap_colors
                .entry(rgba.rgb_tuple())
                .or_insert_with(|| format!("gap comment line {} ({})", decl.line, token));
        }
        for (token, px) in extract_lengths(&decl.value, opts.root_em_px) {
            gap_lengths
                .entry(px_key(px))
                .or_insert_with(|| format!("gap comment line {} ({})", decl.line, token));
        }
    }

    let legend_colors: HashSet<(u8, u8, u8)> = extract_colors(&lexed.legend_text, true)
        .into_iter()
        .map(|(_, rgba)| rgba.rgb_tuple())
        .collect();
    let legend_lengths: HashSet<PxKey> = extract_lengths(&lexed.legend_text, opts.root_em_px)
        .into_iter()
        .map(|(_, px)| px_key(px))
        .collect();

    let mut vmap = pools.vars.clone();
    for decl in &lexed.declarations {
        if decl.is_custom_prop {
            vmap.insert(decl.prop.clone(), decl.value.clone());
        }
    }

    let mut checker = Checker {
        pools: &pools,
        gap_colors: &gap_colors,
        gap_lengths: &gap_lengths,
        legend_colors: &legend_colors,
        legend_lengths: &legend_lengths,
        legend_required,
        lenient: opts.mode == CheckMode::Lenient,
        violations: Vec::new(),
        used_gap_colors: HashSet::new(),
        used_gap_lengths: HashSet::new(),
        seen_undefined: HashSet::new(),
    };

    let mut stats = CheckStats::default();
    for decl in &lexed.declarations {
        stats.declarations_checked += 1;

        // Lenient mode preserves v0.1: local definitions and any declaration
        // using var() are trusted (including partial literals).
        if checker.lenient && (decl.is_custom_prop || contains_var_call(&decl.value)) {
            continue;
        }

        let (value, undefined) = strip_vars(&decl.value, &vmap);
        for name in undefined {
            let key = (name.clone(), decl.line);
            if checker.seen_undefined.insert(key) {
                checker.violations.push(Violation {
                    rule: "undefined-var".to_string(),
                    line: decl.line,
                    prop: decl.prop.clone(),
                    value: name.clone(),
                    message: format!(
                        "UNDEFINED VAR     {} (line {}, {}) — not in tokens.css or the artifact",
                        name, decl.line, decl.prop
                    ),
                    fix: format!(
                        "Define `{}` in tokens.css or the artifact, or replace it with an existing token.",
                        name
                    ),
                });
            }
        }

        if !is_color_skip_prop(&decl.prop) {
            for (token, rgba) in extract_colors(&value, true) {
                stats.colors_checked += 1;
                checker.check_color(decl, &token, rgba);
            }
        }

        if let Some(kind) = decl_length_kind(&decl.prop) {
            for (token, px) in extract_lengths(&value, opts.root_em_px) {
                stats.lengths_checked += 1;
                checker.check_length(
                    decl.line,
                    &decl.prop,
                    &token,
                    px,
                    kind,
                    LengthSite::Declaration,
                );
            }
        }
    }

    // Media and container conditions cannot use `var()`, so a breakpoint is
    // written as a literal and must trace back to a system length. Lenient
    // mode preserves v0.1 and skips this gate entirely.
    if opts.mode != CheckMode::Lenient {
        for condition in &lexed.conditions {
            for (token, px) in extract_lengths(&condition.condition, opts.root_em_px) {
                stats.lengths_checked += 1;
                checker.check_length(
                    condition.line,
                    condition.at_rule.as_str(),
                    &token,
                    px,
                    LengthKind::Any,
                    LengthSite::Condition,
                );
            }
        }
    }

    let mut violations = std::mem::take(&mut checker.violations);
    order_by_line(&mut violations);
    let used_gap_colors = std::mem::take(&mut checker.used_gap_colors);
    let used_gap_lengths = std::mem::take(&mut checker.used_gap_lengths);

    stats.rules_evaluated = evaluate_rules(
        &opts.rules,
        html_or_css,
        &lexed,
        &used_gap_colors,
        &used_gap_lengths,
        &mut violations,
    );

    let gaps_used = summarize_gaps(&used_gap_colors, &used_gap_lengths);

    CheckReport {
        ok: violations.is_empty(),
        mode: opts.mode,
        violations,
        gaps_used,
        stats,
        guidance_checklist,
    }
}

/// Stable-sort violations by source line, ascending.
///
/// The checker discovers declarations by context (style blocks, then
/// attributes), then conditions in a second pass, so its output is not in
/// source order. Same-line violations keep discovery order, and file-level
/// rule violations appended by `evaluate_rules` afterwards never move.
pub fn order_by_line(violations: &mut [Violation]) {
    violations.sort_by_key(|violation| violation.line);
}

/// Strict-mode convenience wrapper.
pub fn check_artifact_strict(html_or_css: &str, tokens_css: &str) -> CheckReport {
    check_artifact(html_or_css, tokens_css, &CheckOptions::default())
}

struct Checker<'a> {
    pools: &'a TokenPools,
    gap_colors: &'a HashMap<(u8, u8, u8), String>,
    gap_lengths: &'a HashMap<PxKey, String>,
    legend_colors: &'a HashSet<(u8, u8, u8)>,
    legend_lengths: &'a HashSet<PxKey>,
    legend_required: bool,
    lenient: bool,
    violations: Vec<Violation>,
    used_gap_colors: HashSet<(u8, u8, u8)>,
    used_gap_lengths: HashSet<PxKey>,
    seen_undefined: HashSet<(String, usize)>,
}

impl Checker<'_> {
    fn check_color(&mut self, decl: &CssDeclaration, token: &str, rgba: Rgba) {
        if self.pools.color_exact.contains(&rgba.rgba_key()) {
            return;
        }

        let rgb = rgba.rgb_tuple();
        if self.pools.color_rgb.contains(&rgb) {
            // Alpha blend of a system color: allowed and reported as derived.
            return;
        }

        let where_text = format!("line {}, {} — {}", decl.line, decl.prop, token);
        if self.gap_colors.contains_key(&rgb) {
            if self.legend_required && !self.legend_colors.contains(&rgb) {
                self.violations.push(Violation {
                    rule: "gap-not-in-legend".to_string(),
                    line: decl.line,
                    prop: decl.prop.clone(),
                    value: token.to_string(),
                    message: format!(
                        "GAP NOT IN LEGEND  color {} ({}) — declared as a gap but not listed in the legend",
                        fmt_color(rgba),
                        where_text
                    ),
                    fix: "Add the declared gap color to the visible legend text (outside <style>), or remove it from the gap comment.".to_string(),
                });
            } else {
                self.used_gap_colors.insert(rgb);
            }
            return;
        }

        self.violations.push(Violation {
            rule: "off-system-color".to_string(),
            line: decl.line,
            prop: decl.prop.clone(),
            value: token.to_string(),
            message: format!(
                "OFF-SYSTEM color  {} ({})",
                fmt_color(rgba),
                where_text
            ),
            fix: "Use a color from tokens.css, express it as an alpha blend of an existing color, or declare a gap with a matching legend entry.".to_string(),
        });
    }

    fn check_length(
        &mut self,
        line: usize,
        prop: &str,
        token: &str,
        px: f64,
        kind: LengthKind,
        site: LengthSite,
    ) {
        let key = px_key(px);

        // A zero length is structural rather than a design value:
        // `@media (min-width: 0px)` always passes, in both modes.
        if site == LengthSite::Condition && key == 0 {
            return;
        }

        if self.pools.length_pool(kind).contains(&key) {
            return;
        }

        // Lenient mode preserves v0.1: structural zeros always pass.
        if self.lenient && key == 0 {
            return;
        }

        let where_text = format!("line {}, {} — {}", line, prop, token);
        if self.gap_lengths.contains_key(&key) {
            if self.legend_required && !self.legend_lengths.contains(&key) {
                self.violations.push(Violation {
                    rule: "gap-not-in-legend".to_string(),
                    line,
                    prop: prop.to_string(),
                    value: format_px(px),
                    message: format!(
                        "GAP NOT IN LEGEND  length {} ({}, {}) — declared as a gap but not listed in the legend",
                        format_px(px),
                        where_text,
                        kind.pool_name()
                    ),
                    fix: "Add the declared gap length to the visible legend text (outside <style>), or remove it from the gap comment.".to_string(),
                });
            } else {
                self.used_gap_lengths.insert(key);
            }
            return;
        }

        let fix = match site {
            LengthSite::Declaration => length_fix(&self.pools.nearest_tokens(kind, key)),
            LengthSite::Condition => {
                condition_length_fix(&self.pools.closest_breakpoint_tokens(key))
            }
        };

        self.violations.push(Violation {
            rule: "off-system-length".to_string(),
            line,
            prop: prop.to_string(),
            value: format_px(px),
            message: format!(
                "OFF-SYSTEM length {} ({}, pool: {})",
                format_px(px),
                where_text,
                kind.pool_name()
            ),
            fix,
        });
    }
}

fn length_fix(nearest: &[(&str, PxKey)]) -> String {
    let tail = "or declare a gap with a matching legend entry.";
    if nearest.is_empty() {
        return format!("Use a length token from tokens.css, {tail}");
    }
    let named = nearest
        .iter()
        .map(|(name, key)| format!("var({name}) ({})", format_px(px_from_key(*key))))
        .collect::<Vec<_>>()
        .join(" or ");
    format!("Use {named} from tokens.css, {tail}")
}

/// How many breakpoint tokens a condition fix hint lists at most.
const BREAKPOINT_SCALE_CAP: usize = 6;

fn condition_length_fix(closest: &[(&str, PxKey)]) -> String {
    if closest.is_empty() {
        return "Add a breakpoint token such as --screen-md to tokens.css and write its literal value, since a CSS variable cannot be used in a media or container condition, or declare a gap with a matching legend entry.".to_string();
    }
    let scale = closest
        .iter()
        .map(|(name, key)| format!("{} ({name})", format_px(px_from_key(*key))))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "The system's closest breakpoints are {scale}. Write the literal value of one of them, add a breakpoint token for the value you need, or declare a gap with a matching legend entry. A CSS variable cannot be used in a media or container condition."
    )
}

/// Whether a custom-property name reads as a breakpoint, such as
/// `--screen-md`, `--breakpoints-lg` or `--bp-2`.
pub(crate) fn is_breakpoint_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.split(['-', '_']).any(|segment| {
        matches!(
            segment,
            "screen" | "screens" | "breakpoint" | "breakpoints" | "bp"
        )
    })
}

fn fmt_color(color: Rgba) -> String {
    if color.a >= 1.0 {
        color.hex_of()
    } else {
        format!("{} alpha={:.2}", color.hex_of(), color.a)
    }
}

fn summarize_gaps(colors: &HashSet<(u8, u8, u8)>, lengths: &HashSet<PxKey>) -> GapSummary {
    let mut color_keys: Vec<(u8, u8, u8)> = colors.iter().copied().collect();
    color_keys.sort_unstable();
    let colors = color_keys
        .into_iter()
        .map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
        .collect();

    let mut length_keys: Vec<PxKey> = lengths.iter().copied().collect();
    length_keys.sort_unstable();
    let lengths = length_keys
        .into_iter()
        .map(|key| format_px(px_from_key(key)))
        .collect();

    GapSummary { colors, lengths }
}

fn html_tag_re() -> &'static Regex {
    static_regex!(r"(?i)<[a-z][a-z0-9-]*(\s|/?>)")
}

fn looks_like_html(input: &str) -> bool {
    let lower = input.to_ascii_lowercase();
    lower.contains("<style")
        || lower.contains("<!doctype")
        || lower.contains("<html")
        || lower.contains("<body")
        || lower.contains("<svg")
        || lower.contains("<script")
        || html_tag_re().is_match(input)
}

fn lex_input(input: &str) -> LexedStyles {
    if looks_like_html(input) {
        let lexed = lex_html(input);
        // A CSS document may contain tag-like text inside a quoted value
        // (`content: "<div>"`). If HTML lexing found no style contexts at all
        // and the input still looks like a rule list, fall through to CSS.
        if !lexed.declarations.is_empty() || !lexed.css_regions.is_empty() || !input.contains('{') {
            return lexed;
        }
    }

    let lexed = lex_css(input);
    LexedStyles {
        declarations: lexed.declarations,
        standalone_comments: lexed.standalone_comments,
        conditions: lexed.conditions,
        legend_text: String::new(),
        css_regions: vec![CssRegion {
            text: input.to_string(),
            line: 1,
            byte_start: 0,
        }],
    }
}

fn evaluate_rules(
    rules: &[MergedRule],
    input: &str,
    lexed: &LexedStyles,
    used_gap_colors: &HashSet<(u8, u8, u8)>,
    used_gap_lengths: &HashSet<PxKey>,
    violations: &mut Vec<Violation>,
) -> usize {
    let mut evaluated = 0usize;

    for rule in rules {
        let Some(enforce) = &rule.enforce else {
            continue;
        };
        evaluated += 1;

        match enforce {
            EnforceRule::ForbidPattern { scope, pattern } => {
                if let Some((matched, line)) = find_pattern(input, lexed, *scope, pattern) {
                    violations.push(Violation {
                        rule: rule.id.clone(),
                        line,
                        prop: String::new(),
                        value: matched,
                        message: format!(
                            "forbidden pattern `{}` found (rule: {})",
                            pattern, rule.id
                        ),
                        fix: format!(
                            "Remove the `{}` usage flagged by rule `{}`.",
                            pattern, rule.id
                        ),
                    });
                }
            }
            EnforceRule::RequirePattern { scope, pattern } => {
                if find_pattern(input, lexed, *scope, pattern).is_none() {
                    violations.push(Violation {
                        rule: rule.id.clone(),
                        line: 1,
                        prop: String::new(),
                        value: pattern.clone(),
                        message: format!(
                            "required pattern `{}` not found (rule: {})",
                            pattern, rule.id
                        ),
                        fix: format!(
                            "Add the `{}` pattern expected by rule `{}`.",
                            pattern, rule.id
                        ),
                    });
                }
            }
            EnforceRule::RequireCssProp { prop } => {
                let wanted = prop.trim();
                if !lexed
                    .declarations
                    .iter()
                    .any(|decl| decl.prop.eq_ignore_ascii_case(wanted))
                {
                    violations.push(Violation {
                        rule: rule.id.clone(),
                        line: 1,
                        prop: wanted.to_string(),
                        value: String::new(),
                        message: format!(
                            "required CSS property `{}` not found (rule: {})",
                            wanted, rule.id
                        ),
                        fix: format!(
                            "Add a `{}` declaration required by rule `{}`.",
                            wanted, rule.id
                        ),
                    });
                }
            }
            EnforceRule::RequireCssValue { prop, pattern } => {
                let wanted = prop.trim();
                let regex = Regex::new(pattern).ok();
                let mut found = false;
                let mut first_line = 1usize;

                for decl in &lexed.declarations {
                    if !decl.prop.eq_ignore_ascii_case(wanted) {
                        continue;
                    }
                    if first_line == 1 {
                        first_line = decl.line;
                    }
                    if regex
                        .as_ref()
                        .is_some_and(|regex| regex.is_match(&decl.value))
                    {
                        found = true;
                        break;
                    }
                }

                if !found {
                    violations.push(Violation {
                        rule: rule.id.clone(),
                        line: first_line,
                        prop: wanted.to_string(),
                        value: pattern.clone(),
                        message: format!(
                            "required value `{}` for `{}` not found (rule: {})",
                            pattern, wanted, rule.id
                        ),
                        fix: format!(
                            "Set `{}` to a value matching `{}` as required by rule `{}`.",
                            wanted, pattern, rule.id
                        ),
                    });
                }
            }
            EnforceRule::ForbidCssProp { prop } => {
                let wanted = prop.trim();
                for decl in &lexed.declarations {
                    if decl.prop.eq_ignore_ascii_case(wanted) {
                        violations.push(Violation {
                            rule: rule.id.clone(),
                            line: decl.line,
                            prop: decl.prop.clone(),
                            value: decl.value.clone(),
                            message: format!(
                                "forbidden CSS property `{}` found (rule: {})",
                                wanted, rule.id
                            ),
                            fix: format!(
                                "Remove the `{}` declaration flagged by rule `{}`.",
                                wanted, rule.id
                            ),
                        });
                    }
                }
            }
            EnforceRule::MaxGaps { colors, lengths } => {
                if let Some(max_colors) = colors {
                    let used = used_gap_colors.len();
                    if used > *max_colors {
                        violations.push(Violation {
                            rule: rule.id.clone(),
                            line: 1,
                            prop: String::new(),
                            value: used.to_string(),
                            message: format!(
                                "gap budget exceeded: {} gap colors used, maximum {} (rule: {})",
                                used, max_colors, rule.id
                            ),
                            fix: "Replace the extra gap colors with system tokens, or raise the `max_gaps` limit.".to_string(),
                        });
                    }
                }
                if let Some(max_lengths) = lengths {
                    let used = used_gap_lengths.len();
                    if used > *max_lengths {
                        violations.push(Violation {
                            rule: rule.id.clone(),
                            line: 1,
                            prop: String::new(),
                            value: used.to_string(),
                            message: format!(
                                "gap budget exceeded: {} gap lengths used, maximum {} (rule: {})",
                                used, max_lengths, rule.id
                            ),
                            fix: "Replace the extra gap lengths with system tokens, or raise the `max_gaps` limit.".to_string(),
                        });
                    }
                }
            }
            EnforceRule::RequireLegendSync => {
                // The legend requirement is applied while checking gap values;
                // the rule's presence is what turns it on in lenient mode.
            }
        }
    }

    evaluated
}

fn find_pattern(
    input: &str,
    lexed: &LexedStyles,
    scope: Option<PatternScope>,
    pattern: &str,
) -> Option<(String, usize)> {
    let regex = Regex::new(pattern).ok()?;
    match PatternScope::resolved(scope) {
        PatternScope::Html => find_in_text(input, 1, &regex),
        PatternScope::Css => find_in_regions(&lexed.css_regions, &regex),
        PatternScope::All => {
            find_in_text(input, 1, &regex).or_else(|| find_in_regions(&lexed.css_regions, &regex))
        }
    }
}

fn find_in_text(text: &str, base_line: usize, regex: &Regex) -> Option<(String, usize)> {
    let found = regex.find(text)?;
    let line = base_line
        + text[..found.start()]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
    Some((found.as_str().to_string(), line))
}

fn find_in_regions(regions: &[CssRegion], regex: &Regex) -> Option<(String, usize)> {
    for region in regions {
        if let Some(found) = regex.find(&region.text) {
            let line = region.line
                + region.text[..found.start()]
                    .bytes()
                    .filter(|byte| *byte == b'\n')
                    .count();
            return Some((found.as_str().to_string(), line));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RuleLayer;
    use serde_json::Value;

    // The exact fixture from skills/design/scripts/test_conformance.py.
    const TOKENS: &str = r#"
:root {
  --color-text: #35333a;
  --color-bg: #f9f5f2;
  --color-white: #ffffff;
  --color-black: #000000;
  --color-overlay: rgba(0, 0, 0, 0.38);
  --type-body: 16px;
  --type-h3: 20px;
  --space-1: 5px;
  --space-2: 8px;
  --space-3: 16px;
  --radius-card: 20px;
  --border-hairline: 1px;
  --border-thin: 2px;
  --elevation-1dp: 0 1px 2px rgba(53, 51, 58, 0.08);
}
"#;

    const HTML_TEMPLATE: &str = "<!doctype html>\n<style>{body}</style>\n<body><footer id=\"legend\">{legend}</footer>{extra}\n<a href=\"#feed\">feed</a> <a href=\"#add\">add</a> &#8212; done\n</body>";

    fn artifact(body: &str, legend: &str, extra: &str) -> String {
        HTML_TEMPLATE
            .replace("{body}", body)
            .replace("{legend}", legend)
            .replace("{extra}", extra)
    }

    struct Case {
        name: &'static str,
        body: &'static str,
        legend: &'static str,
        extra: &'static str,
        expect: &'static [&'static str],
        forbid: &'static [&'static str],
    }

    fn run_case(case: &Case) -> Result<(), String> {
        let html = artifact(case.body, case.legend, case.extra);
        let report = check_artifact_strict(&html, TOKENS);
        let text = report
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let mut problems = Vec::new();
        for expected in case.expect {
            if !text.contains(expected) {
                problems.push(format!("expected {expected:?}"));
            }
        }
        for forbidden in case.forbid {
            if text.contains(forbidden) {
                problems.push(format!("forbidden {forbidden:?}"));
            }
        }
        if case.expect.is_empty() && case.forbid.is_empty() && !report.violations.is_empty() {
            problems.push("expected no violations".to_string());
        }

        if problems.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{}: {} (violations: {text})",
                case.name,
                problems.join("; ")
            ))
        }
    }

    #[test]
    fn python_parity_all_34_cases() {
        let cases = [
            // --- the audit's "passes silently" table: all must be caught ---
            Case {
                name: "rgba() off-system",
                body: ".a{color:rgba(200,10,10,.2)}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM color"],
                forbid: &["rgba(53,51,58"],
            },
            Case {
                name: "hsl() off-system",
                body: ".a{color:hsl(4,50%,46%)}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM color"],
                forbid: &[],
            },
            Case {
                name: "8-digit hex",
                body: ".a{border:1px solid #B03A3AFF}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM color  #b03a3a (line 2, border — #B03A3AFF)"],
                forbid: &[],
            },
            Case {
                name: "font shorthand px",
                body: ".a{font:13px/1.2 sans-serif}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 13px"],
                forbid: &[],
            },
            Case {
                name: "rem size",
                body: ".a{font-size:2rem}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 32px"],
                forbid: &[],
            },
            Case {
                name: "em size",
                body: ".a{font-size:.75em}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 12px"],
                forbid: &[],
            },
            Case {
                name: "width/height",
                body: ".a{width:77px;height:2px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 77px", "OFF-SYSTEM length 2px"],
                forbid: &[],
            },
            Case {
                name: "line-height px",
                body: ".a{line-height:19px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 19px"],
                forbid: &[],
            },
            Case {
                name: "letter-spacing",
                body: ".a{letter-spacing:.13em}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 2.08px"],
                forbid: &[],
            },
            Case {
                name: "box-shadow",
                body: ".a{box-shadow:0 20px 9px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 20px", "OFF-SYSTEM length 9px"],
                forbid: &[],
            },
            Case {
                name: "border width",
                body: ".a{border:3px solid}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 3px"],
                forbid: &[],
            },
            Case {
                name: "local custom property definition",
                body: ":root{--mine:7px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 7px"],
                forbid: &[],
            },
            Case {
                name: "declaration split across lines",
                body: ".a{\n  border-radius:\n    99px\n}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 99px"],
                forbid: &[],
            },
            Case {
                name: "named color",
                body: ".a{color:moccasin}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM color  #ffe4b5"],
                forbid: &[],
            },
            Case {
                name: "style attribute",
                body: "",
                legend: "",
                extra: r#"<div style="color:#123456">x</div>"#,
                expect: &["OFF-SYSTEM color  #123456"],
                forbid: &[],
            },
            Case {
                name: "svg fill attribute",
                body: "",
                legend: "",
                extra: r##"<rect fill="#654321"></rect>"##,
                expect: &["OFF-SYSTEM color  #654321"],
                forbid: &[],
            },
            Case {
                name: "font-size does not accept border-width token",
                body: ".a{font-size:2px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 2px"],
                forbid: &[],
            },
            Case {
                name: "padding does not accept radius token",
                body: ".a{padding:20px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 20px"],
                forbid: &[],
            },
            Case {
                name: "3-digit hex vs 6-digit token",
                body: ".a{color:#fff}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "html entity is not a color",
                body: "",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "anchors are not colors",
                body: ".a{color:#35333a}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "var() from tokens passes",
                body: ".a{color:var(--color-text)}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "var() from a passing local def passes",
                body: ":root{--ink:16px}.a{padding:var(--ink)}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "undefined var flagged",
                body: ".a{color:var(--nope)}",
                legend: "",
                extra: "",
                expect: &["UNDEFINED VAR     --nope"],
                forbid: &[],
            },
            Case {
                name: "alpha blend of a system color allowed",
                body: ".a{color:rgba(53,51,58,.09)}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "attached gap + legend passes",
                body: ".a{margin:7px; /* gap: invented */}",
                legend: "invented: 7px",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM", "GAP NOT IN LEGEND"],
            },
            Case {
                name: "attached gap without legend fails",
                body: ".a{margin:7px; /* gap: invented */}",
                legend: "",
                extra: "",
                expect: &["GAP NOT IN LEGEND"],
                forbid: &[],
            },
            Case {
                name: "gap comment before declaration passes",
                body: ".a{ /* gap: chip */ padding:9px }",
                legend: "chip 9px",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "manifest comment + legend passes",
                body: "/* gap: v2 extensions — colors #abc123 · px 7px 30px */\
                       .a{color:#abc123;padding:30px}",
                legend: "declared: #abc123, 7px, 30px",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "manifest without legend entry fails",
                body: "/* gap: v2 extensions — colors #abc123 */\
                       .a{color:#abc123}",
                legend: "",
                extra: "",
                expect: &["GAP NOT IN LEGEND"],
                forbid: &[],
            },
            Case {
                name: "prose gap comment approves nothing",
                body: "/* gap: row gap between cards */.a{margin:9px}",
                legend: "",
                extra: "",
                expect: &["OFF-SYSTEM length 9px"],
                forbid: &[],
            },
            Case {
                name: "manifest covers whole file",
                body: "/* gap: #abc123 */.a{color:#abc123}.b{border-color:#abc123}",
                legend: "declared #abc123",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "url() reference is not a color",
                body: ".a{fill:url(#face)}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM"],
            },
            Case {
                name: "fully on-system",
                body: ".a{color:#35333a;font-size:16px;padding:8px;\
                       border-radius:20px;border:1px solid var(--color-text);\
                       box-shadow:var(--elevation-1dp)}",
                legend: "",
                extra: "",
                expect: &[],
                forbid: &["OFF-SYSTEM", "UNDEFINED"],
            },
        ];

        assert_eq!(cases.len(), 34, "the Python parity table has 34 cases");

        let mut failures = Vec::new();
        for case in &cases {
            if let Err(problem) = run_case(case) {
                failures.push(problem);
            }
        }
        assert!(
            failures.is_empty(),
            "{} of 34 parity cases failed:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    const PREFIX_TOKENS: &str = r#"
:root {
  --ink-primary: #112233;
  --surface-subtle: #f0f0f0;
  --bg-card: #ffffff;
  --accent-warm: #ff8800;
  --brand-gap: 12px;
  --mystery: 24px;
  --type-body: 16px;
  --radius-chip: 6px;
  --stroke-hairline: 1px;
}
"#;

    #[test]
    fn prefix_agnostic_color_and_length_pools() {
        let html = "<style>.a{color:#112233;background-color:#f0f0f0;\
                    border-color:#ffffff;outline-color:#ff8800;\
                    font-size:16px;padding:12px;margin:24px;\
                    border-radius:6px;border:1px solid #112233}</style>";
        let report = check_artifact_strict(html, PREFIX_TOKENS);
        assert!(
            report.ok,
            "prefix-agnostic pools should accept system values: {:?}",
            report.violations
        );

        let bad = "<style>.a{color:#999999}</style>";
        let report = check_artifact_strict(bad, PREFIX_TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].rule, "off-system-color");
    }

    fn length_fix_for(tokens: &str, css: &str) -> String {
        let html = format!("<style>{css}</style>");
        let report = check_artifact_strict(&html, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        report.violations[0].fix.clone()
    }

    #[test]
    fn length_fix_names_the_nearest_real_tokens() {
        let tokens = ":root{--space-1:4px;--space-2:8px;--space-3:12px;--space-4:16px}";
        let fix = length_fix_for(tokens, ".a{gap:11px}");
        assert!(
            fix.starts_with("Use var(--space-3) (12px) or var(--space-2) (8px) from tokens.css, "),
            "{fix}"
        );
        assert!(!fix.contains("--spacing-"), "{fix}");
    }

    #[test]
    fn length_fix_follows_the_systems_own_prefix() {
        let tokens =
            ":root{--sp-a:4px;--sp-b:10px;--size-wide:40px;--rounded-pill:999px;--type-body:16px}";
        let fix = length_fix_for(tokens, ".a{padding:9px}");
        assert!(fix.contains("var(--sp-b) (10px)"), "{fix}");
        assert!(fix.contains("var(--sp-a) (4px)"), "{fix}");
        assert!(!fix.contains("--rounded-pill"), "{fix}");
        assert!(!fix.contains("--type-body"), "{fix}");
    }

    #[test]
    fn length_fix_stays_inside_the_pool_of_the_property() {
        let tokens = ":root{--space-2:8px;--radius-card:20px;--type-body:16px}";
        let fix = length_fix_for(tokens, ".a{border-radius:19px}");
        assert!(fix.contains("var(--radius-card) (20px)"), "{fix}");
        assert!(!fix.contains("--space-2"), "{fix}");
    }

    #[test]
    fn length_fix_skips_multi_value_tokens_and_lists_each_value_once() {
        let tokens =
            ":root{--elevation-1:0 1px 2px #000;--space-2:8px;--gap-md:8px;--space-3:12px}";
        let fix = length_fix_for(tokens, ".a{gap:9px}");
        assert!(!fix.contains("--elevation"), "{fix}");
        assert!(fix.contains("var(--space-2) (8px)"), "{fix}");
        assert!(!fix.contains("--gap-md"), "{fix}");
    }

    #[test]
    fn length_fix_skips_tokens_a_theme_redefines() {
        let tokens = ":root{--space-a:4px;--space-b:8px}\n[data-theme=\"dark\"]{--space-a:12px}";
        let fix = length_fix_for(tokens, ".a{gap:11px}");
        assert!(!fix.contains("--space-a"), "{fix}");
        assert!(fix.contains("var(--space-b) (8px)"), "{fix}");

        let same = ":root{--space-a:12px}\n[data-theme=\"dark\"]{--space-a:12px}";
        let fix = length_fix_for(same, ".a{gap:11px}");
        assert!(fix.contains("var(--space-a) (12px)"), "{fix}");
    }

    #[test]
    fn length_fix_ignores_unit_spelling_when_comparing_redefinitions() {
        let tokens = ":root{--space-a:1rem}\n[data-theme=\"dark\"]{--space-a:16px}";
        let fix = length_fix_for(tokens, ".a{gap:15px}");
        assert!(fix.contains("var(--space-a) (16px)"), "{fix}");
    }

    #[test]
    fn length_fix_without_length_tokens_does_not_invent_a_prefix() {
        let fix = length_fix_for(":root{--color-text:#35333a}", ".a{gap:11px}");
        assert!(
            fix.starts_with("Use a length token from tokens.css"),
            "{fix}"
        );
        assert!(!fix.contains("var("), "{fix}");
    }

    #[test]
    fn partial_var_declaration_still_checks_literals() {
        let tokens = ":root{--color-border:#123456}";
        let html = "<style>.a{border:7px solid var(--color-border)}</style>";
        let report = check_artifact_strict(html, tokens);
        let text = report
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("OFF-SYSTEM length 7px"), "{text}");
        // The defined var itself must not create a phantom color violation.
        assert!(!text.contains("OFF-SYSTEM color"), "{text}");
    }

    #[test]
    fn color_skip_props_do_not_flag_named_colors() {
        let tokens = ":root{--color-text:#35333a;--type-body:16px}";
        let html = r#"<style>
.a {
  font-family: Crimson Pro, sans-serif;
  font: 16px/1.4 "Crimson Pro";
  content: "red";
  animation: red 2s;
  animation-name: crimson;
  transition: red 200ms;
  grid-area: crimson;
  counter-reset: red;
  counter-increment: red;
  quotes: "red" "crimson";
}
</style>"#;
        let report = check_artifact_strict(html, tokens);
        assert!(
            report.ok,
            "COLOR_SKIP_PROPS must hide named colors: {:?}",
            report.violations
        );

        // But a real color property still flags the named color.
        let bad = "<style>.a{color:crimson}</style>";
        let report = check_artifact_strict(bad, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert!(report.violations[0].message.contains("OFF-SYSTEM color"));
    }

    #[test]
    fn comment_between_rules_never_exempts_next_declaration() {
        let html = "<style>.a{margin:7px}\n/* gap: invented */\n.b{padding:9px}</style>\
                    <body>invented: 7px 9px</body>";
        let report = check_artifact_strict(html, TOKENS);
        let text = report
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("OFF-SYSTEM length 7px"), "{text}");
        assert!(text.contains("OFF-SYSTEM length 9px"), "{text}");
        assert!(!text.contains("GAP NOT IN LEGEND"), "{text}");
    }

    #[test]
    fn gap_manifest_keyword_is_supported() {
        let html = "<style>/* gap-manifest: #abcdef */\
                    .a{color:#abcdef}</style><body>gap #abcdef</body>";
        let report = check_artifact_strict(html, TOKENS);
        assert!(report.ok, "{:?}", report.violations);
    }

    #[test]
    fn lenient_mode_preserves_v01_behaviour() {
        let html = "<style>\
                    :root{--mine:13px}\
                    .a{padding:0px;color:var(--nope);margin:7px; /* gap: invented */}\
                    </style>";
        let report = check_artifact(
            html,
            TOKENS,
            &CheckOptions {
                mode: CheckMode::Lenient,
                ..CheckOptions::default()
            },
        );
        assert!(
            report.ok,
            "lenient mode should pass: {:?}",
            report.violations
        );
        assert_eq!(report.mode, CheckMode::Lenient);

        // Strict mode catches all of them.
        let strict = check_artifact_strict(html, TOKENS);
        assert!(!strict.ok);
        let text = strict
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("OFF-SYSTEM length 13px"), "{text}");
        assert!(text.contains("OFF-SYSTEM length 0px"), "{text}");
        assert!(text.contains("UNDEFINED VAR     --nope"), "{text}");
        assert!(text.contains("GAP NOT IN LEGEND"), "{text}");
    }

    #[test]
    fn zeros_follow_pool_in_strict_and_pass_in_lenient() {
        let tokens = ":root{--space-1:5px}";
        let html = "<style>.a{padding:0px;margin:0}</style>";

        let strict = check_artifact_strict(html, tokens);
        assert_eq!(strict.violations.len(), 1, "{:?}", strict.violations);
        assert!(strict.violations[0]
            .message
            .contains("OFF-SYSTEM length 0px"));

        let lenient = check_artifact(
            html,
            tokens,
            &CheckOptions {
                mode: CheckMode::Lenient,
                ..CheckOptions::default()
            },
        );
        assert!(lenient.ok, "{:?}", lenient.violations);
    }

    #[test]
    fn embedded_penny_tokens_fixture() {
        // Copied verbatim from ~/.design-studio/penny/design-system/tokens.css.
        const PENNY_TOKENS: &str = r#"
:root {
  --color-text: #35333a;
  --color-bg: #f9f5f2;
  --color-card: #e4c7c3;
  --color-primary: #a35555;
  --color-neutral-border: #e0e0e0;
  --type-body: 16px;
  --type-h3: 20px;
  --space-10: 16px;
  --space-11: 20px;
  --radius-control: 12px;
  --radius-card: 16px;
  --border-hairline: 1px;
  --border-thin: 2px;
  --elevation-1dp: 0 1px 2px rgba(53, 51, 58, 0.08);
  --elevation-3dp: 0 4px 8px rgba(53, 51, 58, 0.12);
}
"#;
        let html = "<style>.a{color:#35333a;background:#f9f5f2;\
                    font-size:16px;padding:20px;border-radius:16px;\
                    border:2px solid #e0e0e0;box-shadow:var(--elevation-3dp)}</style>";
        let report = check_artifact_strict(html, PENNY_TOKENS);
        assert!(report.ok, "{:?}", report.violations);

        let bad = "<style>.a{font-size:2px;padding:36px}</style>";
        let report = check_artifact_strict(bad, PENNY_TOKENS);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
    }

    fn merged_rule(id: &str, enforce: EnforceRule) -> MergedRule {
        MergedRule {
            id: id.to_string(),
            text: String::new(),
            enforce: Some(enforce),
            polarity: RulePolarity::Do,
            source_layer: RuleLayer::Global,
        }
    }

    fn with_rules(rules: Vec<MergedRule>) -> CheckOptions {
        CheckOptions {
            mode: CheckMode::Strict,
            root_em_px: 16.0,
            rules,
        }
    }

    fn violation_text(report: &CheckReport) -> String {
        report
            .violations
            .iter()
            .map(|violation| violation.message.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn rule_forbid_pattern_html_scope() {
        let opts = with_rules(vec![merged_rule(
            "no-cdn",
            EnforceRule::ForbidPattern {
                scope: Some(PatternScope::Html),
                pattern: "<script[^>]+src=|cdn\\.tailwindcss".to_string(),
            },
        )]);
        let html = r#"<html><body><script src="x.js"></script></body></html>"#;
        let report = check_artifact(html, TOKENS, &opts);
        assert!(report
            .violations
            .iter()
            .any(|violation| violation.rule == "no-cdn"));
        assert_eq!(report.stats.rules_evaluated, 1);

        let clean = check_artifact("<html><body>ok</body></html>", TOKENS, &opts);
        assert!(clean.ok, "{:?}", clean.violations);
    }

    #[test]
    fn rule_require_pattern_css_scope() {
        let opts = with_rules(vec![merged_rule(
            "tabular-required",
            EnforceRule::RequirePattern {
                scope: Some(PatternScope::Css),
                pattern: "tabular-nums".to_string(),
            },
        )]);
        let html = "<style>.a{font-variant-numeric:tabular-nums}</style>";
        let report = check_artifact(html, TOKENS, &opts);
        assert!(report.ok, "{:?}", report.violations);

        let missing = check_artifact("<style>.a{color:#35333a}</style>", TOKENS, &opts);
        assert!(missing
            .violations
            .iter()
            .any(|violation| violation.rule == "tabular-required"));
    }

    #[test]
    fn rule_require_css_prop_and_value() {
        let prop_opts = with_rules(vec![merged_rule(
            "needs-fvn",
            EnforceRule::RequireCssProp {
                prop: "font-variant-numeric".to_string(),
            },
        )]);
        let value_opts = with_rules(vec![merged_rule(
            "needs-tabular",
            EnforceRule::RequireCssValue {
                prop: "font-variant-numeric".to_string(),
                pattern: "tabular-nums".to_string(),
            },
        )]);

        let good = "<style>.a{font-variant-numeric:tabular-nums}</style>";
        assert!(check_artifact(good, TOKENS, &prop_opts).ok);
        assert!(check_artifact(good, TOKENS, &value_opts).ok);

        let bad = "<style>.a{font-variant-numeric:proportional-nums}</style>";
        let report = check_artifact(bad, TOKENS, &value_opts);
        assert!(report
            .violations
            .iter()
            .any(|violation| violation.rule == "needs-tabular"));

        let missing = check_artifact("<style>.a{color:#35333a}</style>", TOKENS, &prop_opts);
        assert!(missing
            .violations
            .iter()
            .any(|violation| violation.rule == "needs-fvn"));
    }

    #[test]
    fn rule_forbid_css_prop() {
        let opts = with_rules(vec![merged_rule(
            "no-center",
            EnforceRule::ForbidCssProp {
                prop: "text-align".to_string(),
            },
        )]);
        let bad = "<style>.a{text-align:center}</style>";
        let report = check_artifact(bad, TOKENS, &opts);
        assert!(report
            .violations
            .iter()
            .any(|violation| violation.rule == "no-center"));

        let good = check_artifact("<style>.a{color:#35333a}</style>", TOKENS, &opts);
        assert!(good.violations.is_empty(), "{:?}", good.violations);
    }

    #[test]
    fn rule_max_gaps_counts_distinct_used_values() {
        let opts = with_rules(vec![merged_rule(
            "gap-budget",
            EnforceRule::MaxGaps {
                colors: Some(2),
                lengths: Some(1),
            },
        )]);
        let html = "<style>\
                    /* gap: #111111 #222222 #333333 7px 9px */\
                    .a{color:#111111;background:#222222;border-color:#333333;\
                    margin:7px;padding:9px}\
                    </style>\
                    <body>legend #111111 #222222 #333333 7px 9px</body>";
        let report = check_artifact(html, TOKENS, &opts);
        let text = violation_text(&report);
        assert!(text.contains("3 gap colors used, maximum 2"), "{text}");
        assert!(text.contains("2 gap lengths used, maximum 1"), "{text}");
        assert_eq!(report.gaps_used.colors.len(), 3);
        assert_eq!(report.gaps_used.lengths.len(), 2);
    }

    #[test]
    fn rule_require_legend_sync_enables_check_in_lenient_mode() {
        let html = "<style>.a{margin:7px; /* gap: invented */}</style>";

        let lenient = check_artifact(
            html,
            TOKENS,
            &CheckOptions {
                mode: CheckMode::Lenient,
                ..CheckOptions::default()
            },
        );
        assert!(
            lenient.ok,
            "lenient without the rule skips legend: {:?}",
            lenient.violations
        );

        let opts = CheckOptions {
            mode: CheckMode::Lenient,
            root_em_px: 16.0,
            rules: vec![merged_rule("legend-sync", EnforceRule::RequireLegendSync)],
        };
        let report = check_artifact(html, TOKENS, &opts);
        assert!(report
            .violations
            .iter()
            .any(|violation| violation.rule == "gap-not-in-legend"));
        assert_eq!(report.stats.rules_evaluated, 1);
    }

    #[test]
    fn guidance_rules_populate_checklist_and_serialize() {
        let opts = CheckOptions {
            mode: CheckMode::Strict,
            root_em_px: 16.0,
            rules: vec![
                MergedRule {
                    id: "use-tokens".to_string(),
                    text: "Use the system tokens, never raw hex.".to_string(),
                    enforce: None,
                    polarity: RulePolarity::Do,
                    source_layer: RuleLayer::System,
                },
                MergedRule {
                    id: "no-rainbow".to_string(),
                    text: "Don't invent status colors.".to_string(),
                    enforce: None,
                    polarity: RulePolarity::Dont,
                    source_layer: RuleLayer::Global,
                },
            ],
        };
        let report = check_artifact("<style>.a{color:#35333a}</style>", TOKENS, &opts);
        assert_eq!(report.guidance_checklist.len(), 2);
        assert_eq!(report.guidance_checklist[0].id, "use-tokens");
        assert_eq!(report.guidance_checklist[1].polarity, RulePolarity::Dont);
        assert_eq!(report.stats.rules_evaluated, 0);

        let json: Value = serde_json::to_value(&report).expect("report serializes");
        assert_eq!(json["mode"], "strict");
        assert_eq!(json["guidanceChecklist"][0]["id"], "use-tokens");
        assert!(json.get("guidance_checklist").is_none());
        assert_eq!(json["gaps_used"]["colors"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn report_counts_and_ok_flag() {
        let html = "<style>.a{color:#35333a;font-size:16px;padding:8px}</style>";
        let report = check_artifact_strict(html, TOKENS);
        assert!(report.ok);
        assert_eq!(report.stats.declarations_checked, 3);
        assert_eq!(report.stats.colors_checked, 1);
        assert_eq!(report.stats.lengths_checked, 2);
        assert_eq!(report.stats.rules_evaluated, 0);

        let bad = check_artifact_strict("<style>.a{color:#999999}</style>", TOKENS);
        assert!(!bad.ok);
        assert_eq!(bad.violations.len(), 1);
        assert_eq!(bad.violations[0].rule, "off-system-color");
        assert_eq!(bad.violations[0].prop, "color");
        assert_eq!(bad.violations[0].value, "#999999");
    }

    #[test]
    fn bare_html_fragment_style_attribute_is_checked() {
        let report = check_artifact_strict(r#"<div style="color:#999999">x</div>"#, TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert!(report.violations[0]
            .message
            .contains("OFF-SYSTEM color  #999999"));
    }

    #[test]
    fn css_document_with_tag_like_content_is_still_css() {
        let tokens = ":root{--color-text:#35333a}";
        let css = r#".a{content:"<div>";color:#999999}"#;
        let report = check_artifact_strict(css, tokens);
        assert!(
            report
                .violations
                .iter()
                .any(|violation| violation.message.contains("OFF-SYSTEM color  #999999")),
            "{:?}",
            report.violations
        );
    }

    #[test]
    fn standalone_css_document_is_supported() {
        let css = ":root { --color-text: #35333a; }\n.btn { color: #35333a; padding: 8px; }\n";
        let tokens = ":root { --color-text: #35333a; --space-2: 8px; }";
        let report = check_artifact_strict(css, tokens);
        assert!(report.ok, "{:?}", report.violations);
    }

    const SCREEN_TOKENS: &str = ":root{--ink:#35333a;--screen-sm:640px;--screen-md:768px}";

    #[test]
    fn media_condition_on_scale_passes() {
        let html = "<style>\n@media (min-width: 768px) {\n  .a { color: var(--ink) }\n}\n</style>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.stats.lengths_checked, 1);
    }

    #[test]
    fn off_scale_media_condition_fails_with_a_scale_fix() {
        let html = "<style>\n@media (max-width: 613px) {\n  .a { color: var(--ink) }\n}\n</style>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        let violation = &report.violations[0];
        assert_eq!(violation.rule, "off-system-length");
        assert_eq!(violation.prop, "@media");
        assert_eq!(violation.value, "613px");
        assert_eq!(violation.line, 2);
        assert!(
            violation.message.contains("line 2, @media — 613px"),
            "{}",
            violation.message
        );
        assert!(
            violation.fix.starts_with(
                "The system's closest breakpoints are 640px (--screen-sm), 768px (--screen-md)."
            ),
            "{}",
            violation.fix
        );
        assert!(
            violation.fix.contains("add a breakpoint token"),
            "{}",
            violation.fix
        );
        assert!(
            violation
                .fix
                .contains("declare a gap with a matching legend entry"),
            "{}",
            violation.fix
        );
        assert!(!violation.fix.contains("var("), "{}", violation.fix);
        assert!(
            violation
                .fix
                .contains("cannot be used in a media or container condition"),
            "{}",
            violation.fix
        );
    }

    #[test]
    fn condition_fix_ignores_non_breakpoint_tokens() {
        let tokens = ":root{--ink:#35333a;--radius-pill:999px;--space-6:32px;\
                      --type-display:230px}";
        let html = "<style>@media (max-width: 613px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        let fix = &report.violations[0].fix;
        assert!(fix.contains("Add a breakpoint token"), "{fix}");
        assert!(!fix.contains("radius"), "{fix}");
        assert!(!fix.contains("space"), "{fix}");
        assert!(!fix.contains("type"), "{fix}");
        assert!(!fix.contains("var("), "{fix}");
    }

    #[test]
    fn condition_fix_names_only_breakpoint_tokens() {
        let tokens = ":root{--ink:#35333a;--max-width-xl:576px;--screen-sm:640px}";
        let html = "<style>@media (max-width: 613px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        let fix = &report.violations[0].fix;
        assert!(
            fix.contains("The system's closest breakpoints are 640px (--screen-sm)."),
            "{fix}"
        );
        assert!(!fix.contains("--max-width-xl"), "{fix}");
        assert!(!fix.contains("var("), "{fix}");
    }

    #[test]
    fn condition_fix_names_a_far_off_token_as_part_of_the_scale() {
        let tokens = ":root{--ink:#35333a;--screen-sm:320px}";
        let html = "<style>@media (max-width: 2000px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        let fix = &report.violations[0].fix;
        assert!(
            fix.contains("The system's closest breakpoints are 320px (--screen-sm)"),
            "{fix}"
        );
        assert!(fix.contains("add a breakpoint token"), "{fix}");
        assert!(!fix.contains("var("), "{fix}");
    }

    #[test]
    fn condition_fix_caps_the_scale_at_six_and_lists_it_ascending() {
        let tokens = ":root{--ink:#35333a;--screen-xs:320px;--screen-sm:480px;\
                      --screen-md:640px;--screen-lg:768px;--screen-xl:1024px;\
                      --screen-2xl:1280px;--screen-3xl:1536px;--screen-4xl:1920px}";
        let html = "<style>@media (max-width: 1000px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        let fix = &report.violations[0].fix;
        let ascending = ["480px", "640px", "768px", "1024px", "1280px", "1536px"];
        let positions: Vec<usize> = ascending
            .iter()
            .filter_map(|value| fix.find(value))
            .collect();
        assert_eq!(positions.len(), ascending.len(), "{fix}");
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{fix}");
        assert!(!fix.contains("320px"), "{fix}");
        assert!(!fix.contains("1920px"), "{fix}");
        assert!(!fix.contains("var("), "{fix}");
    }

    #[test]
    fn media_condition_zero_length_passes_and_is_counted() {
        let tokens = ":root{--ink:#35333a;--screen-sm:640px}";
        let html = "<style>@media (min-width: 0px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.stats.lengths_checked, 1);
    }

    #[test]
    fn container_condition_converts_em_with_root_em_px() {
        let tokens = ":root{--ink:#35333a;--screen-md:480px}";
        let html = "<style>@container (min-width: 30em) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert!(report.ok, "{:?}", report.violations);

        let report = check_artifact(
            html,
            tokens,
            &CheckOptions {
                root_em_px: 10.0,
                ..CheckOptions::default()
            },
        );
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].prop, "@container");
        assert_eq!(report.violations[0].value, "300px");
    }

    #[test]
    fn media_condition_range_syntax_checks_every_length() {
        let tokens = ":root{--ink:#35333a;--screen-sm:400px;--screen-md:700px}";
        let html = "<style>@media (400px <= width <= 700px) { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, tokens);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.stats.lengths_checked, 2);

        let partial = ":root{--ink:#35333a;--screen-sm:400px}";
        let report = check_artifact_strict(html, partial);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].value, "700px");
    }

    #[test]
    fn media_condition_ignores_non_length_units() {
        let html = "<style>@media (min-width: 50%) and (max-width: 40vw) \
                    and (min-resolution: 2dppx) and (aspect-ratio: 16/9) \
                    { .a { color: var(--ink) } }</style>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.stats.lengths_checked, 0);
    }

    #[test]
    fn gap_declared_breakpoint_passes_and_is_reported() {
        let html = "<style>\n/* gap: 613px mobile layout */\n\
                    @media (max-width: 613px) {\n  .a { color: var(--ink) }\n}\n\
                    </style>\n<body>Breakpoints: 613px</body>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.gaps_used.lengths, vec!["613px".to_string()]);

        let no_legend = "<style>\n/* gap: 613px mobile layout */\n\
                         @media (max-width: 613px) {\n  .a { color: var(--ink) }\n}\n\
                         </style>\n<body>Breakpoints</body>";
        let report = check_artifact_strict(no_legend, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].rule, "gap-not-in-legend");
        assert_eq!(report.violations[0].prop, "@media");
    }

    #[test]
    fn lenient_mode_skips_media_condition_gate() {
        let html = "<style>\n@media (max-width: 613px) {\n  .a { color: var(--ink) }\n}\n</style>";
        let report = check_artifact(
            html,
            SCREEN_TOKENS,
            &CheckOptions {
                mode: CheckMode::Lenient,
                ..CheckOptions::default()
            },
        );
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.stats.lengths_checked, 0);
        assert!(report
            .violations
            .iter()
            .all(|violation| violation.prop != "@media"));
    }

    #[test]
    fn nested_conditions_inside_supports_are_gated() {
        let html = "<style>\n@supports (display: grid) {\n  @media (max-width: 613px) {\n\
                    .a { display: grid; color: var(--ink) }\n  }\n}\n</style>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].prop, "@media");
        assert_eq!(report.violations[0].line, 3);
    }

    #[test]
    fn plain_css_media_condition_is_gated_through_fallback() {
        let css = "@media (max-width: 613px) {\n  .a { color: var(--ink) }\n}";
        let report = check_artifact_strict(css, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].prop, "@media");
        assert_eq!(report.violations[0].line, 1);
    }

    #[test]
    fn violations_sort_condition_before_a_later_declaration() {
        let html = "<style>\n.a { color: var(--ink) }\n\
                    @media (max-width: 613px) { .b { color: var(--ink) } }\n\
                    .c { color: var(--ink) }\n.d { padding: 7px }\n</style>";
        let report = check_artifact_strict(html, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
        assert_eq!(report.violations[0].line, 3);
        assert_eq!(report.violations[0].prop, "@media");
        assert_eq!(report.violations[1].line, 5);
        assert_eq!(report.violations[1].prop, "padding");
    }

    #[test]
    fn style_attribute_violation_sorts_before_a_later_style_block() {
        let mut html = String::from("<!doctype html>\n<div style=\"color:#999999\">x</div>\n");
        for _ in 0..7 {
            html.push('\n');
        }
        html.push_str("<style>.a{color:#abcdef}</style>");

        let report = check_artifact_strict(&html, SCREEN_TOKENS);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
        assert_eq!(report.violations[0].line, 2);
        assert_eq!(report.violations[0].value, "#999999");
        assert_eq!(report.violations[1].line, 10);
        assert_eq!(report.violations[1].value, "#abcdef");
    }

    #[test]
    fn same_line_violations_keep_discovery_order() {
        let html = "<style>.a{border:3px solid #999999}</style>";
        let report = check_artifact_strict(html, TOKENS);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
        assert_eq!(report.violations[0].line, 1);
        assert_eq!(report.violations[0].rule, "off-system-color");
        assert_eq!(report.violations[1].line, 1);
        assert_eq!(report.violations[1].rule, "off-system-length");
    }

    #[test]
    fn file_level_rule_violations_stay_last() {
        let opts = with_rules(vec![merged_rule(
            "no-important",
            EnforceRule::ForbidPattern {
                scope: Some(PatternScope::Css),
                pattern: "!important".to_string(),
            },
        )]);
        let html = "<style>\n.a { color: var(--ink) !important }\n\n\n\
                    .b { color: #999999 }\n</style>";
        let report = check_artifact(html, SCREEN_TOKENS, &opts);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
        assert_eq!(report.violations[0].line, 5);
        assert_eq!(report.violations[0].rule, "off-system-color");
        assert_eq!(report.violations[1].line, 2);
        assert_eq!(report.violations[1].rule, "no-important");
    }

    #[test]
    fn script_style_writes_are_gated_as_colors_and_lengths() {
        let html = "<script>el.style.color = '#f00'; el.style.padding = '13px'</script>";
        let report = check_artifact_strict(html, TOKENS);
        assert_eq!(report.violations.len(), 2, "{:?}", report.violations);

        let color = report
            .violations
            .iter()
            .find(|violation| violation.prop == "color")
            .expect("color violation");
        assert_eq!(color.rule, "off-system-color");
        assert_eq!(color.value, "#f00");
        assert_eq!(color.line, 1);

        let padding = report
            .violations
            .iter()
            .find(|violation| violation.prop == "padding")
            .expect("padding violation");
        assert_eq!(padding.rule, "off-system-length");
        assert_eq!(padding.value, "13px");
    }

    #[test]
    fn script_style_system_values_pass() {
        let html = "<script>el.style.color = 'var(--color-text)'; \
                    el.style.background = '#f9f5f2'; \
                    el.style.fontSize = '16px'; \
                    el.style.position = 'fixed'; \
                    el.style.opacity = '0'</script>";
        let report = check_artifact_strict(html, TOKENS);
        assert!(report.ok, "{:?}", report.violations);
    }

    #[test]
    fn script_css_text_and_set_attribute_are_gated() {
        let html = "<script>el.style.cssText = 'color:#f00; padding:13px'; \
                    el.setAttribute('style', 'margin:7px')</script>";
        let report = check_artifact_strict(html, TOKENS);
        let mut props: Vec<&str> = report
            .violations
            .iter()
            .map(|violation| violation.prop.as_str())
            .collect();
        props.sort_unstable();
        assert_eq!(
            props,
            vec!["color", "margin", "padding"],
            "{:?}",
            report.violations
        );
        assert!(report
            .violations
            .iter()
            .all(|violation| violation.rule.starts_with("off-system-")));
    }

    #[test]
    fn script_gap_manifest_with_legend_covers_a_script_value() {
        let html = "<!doctype html><style>/* gap: script accent #abc123 */</style>\
                    <script>el.style.color = '#abc123'</script>\
                    <body>script accent #abc123</body>";
        let report = check_artifact_strict(html, TOKENS);
        assert!(report.ok, "{:?}", report.violations);
        assert_eq!(report.gaps_used.colors, vec!["#abc123".to_string()]);

        let no_legend = "<!doctype html><style>/* gap: script accent #abc123 */</style>\
                         <script>el.style.color = '#abc123'</script>\
                         <body>script accent</body>";
        let report = check_artifact_strict(no_legend, TOKENS);
        assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
        assert_eq!(report.violations[0].rule, "gap-not-in-legend");
    }
}
