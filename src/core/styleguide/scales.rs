//! Sorts a system's tokens into the scales that the guide shows.

use std::collections::{BTreeMap, BTreeSet};

use super::palette::{is_color, single_call, Tokens};
use super::Themes;
use crate::core::conformance::is_breakpoint_name;
use crate::core::normalize::PX_PER_EM;
use crate::core::tokens::{CssToken, TokenDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::core) enum Kind {
    Family,
    Weight,
    Size,
    LineHeight,
    Spacing,
    Radius,
    Shadow,
    Breakpoint,
    Motion,
}

/// Why a value that points at other tokens has no value of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Broken<'a> {
    Missing(&'a str),
    Loop(&'a str),
}

/// A token as one theme sees it.
#[derive(Clone, Copy)]
pub(super) struct View<'a> {
    /// Set when the token looks different in the other theme.
    pub label: Option<&'static str>,
    /// The theme a sample needs, or `None` to follow the page.
    pub dark: Option<bool>,
    pub token: &'a CssToken,
    pub value: Result<&'a str, Broken<'a>>,
}

impl View<'_> {
    pub fn px(&self) -> Option<f64> {
        match length(parts(self.value.ok()?).first()?) {
            Some(Length::Px(px)) => Some(px),
            _ => None,
        }
    }
}

pub(super) struct Entry<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub views: Vec<View<'a>>,
}

impl<'a> Entry<'a> {
    /// The first usable value, for sorting and pairing.
    pub fn value(&self) -> Option<&'a str> {
        self.views.iter().find_map(|view| view.value.ok())
    }

    pub fn px(&self) -> Option<f64> {
        self.views.iter().find(|view| view.value.is_ok())?.px()
    }

    /// The value in the theme that a view of another token shows.
    pub fn value_beside(&self, other: &View<'_>) -> Option<&'a str> {
        let same_theme = |view: &&View| view.dark.is_none() || view.dark == other.dark;
        self.views.iter().find(same_theme)?.value.ok()
    }

    /// One view per theme. A token that never changes is the same in both.
    pub fn in_each_theme(&self) -> Vec<View<'a>> {
        match self.views[..] {
            [view] if view.dark.is_none() => [("Light", false), ("Dark", true)]
                .map(|(label, dark)| View {
                    label: Some(label),
                    dark: Some(dark),
                    ..view
                })
                .to_vec(),
            _ => self.views.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Length {
    Px(f64),
    /// A length only a browser can work out, such as `5vw` or `calc(…)`.
    Live,
}

pub(super) fn length(value: &str) -> Option<Length> {
    if let Some((function, _)) = single_call(value) {
        return ["calc", "min", "max", "clamp"]
            .iter()
            .any(|math| function.eq_ignore_ascii_case(math))
            .then_some(Length::Live);
    }
    let captures =
        static_regex!(r"(?i)^([+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:e[+-]?[0-9]+)?)(%|[a-z]+)?$")
            .captures(value)?;
    let number: f64 = captures[1].parse().ok()?;
    let unit = captures.get(2).map_or("", |unit| unit.as_str());
    // A browser clamps a length that is too big to count here.
    let px = |px: f64| {
        if px.is_finite() {
            Length::Px(px)
        } else {
            Length::Live
        }
    };
    match unit.to_ascii_lowercase().as_str() {
        "px" => Some(px(number)),
        "rem" | "em" => Some(px(number * PX_PER_EM)),
        "" if number == 0.0 => Some(Length::Px(0.0)),
        "%" | "ch" | "ex" | "cap" | "ic" | "lh" | "rlh" | "pt" | "pc" | "in" | "cm" | "mm"
        | "q" => Some(Length::Live),
        unit if static_regex!(r"^(?:[sdl]?v|cq)(?:w|h|i|b|min|max)$").is_match(unit) => {
            Some(Length::Live)
        }
        _ => None,
    }
}

/// Split a value on the spaces, commas and slashes outside its brackets.
pub(super) fn parts(value: &str) -> Vec<&str> {
    let mut depth = 0usize;
    value
        .split(|c: char| {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth == 0 && (c.is_ascii_whitespace() || c == ',' || c == '/')
        })
        .filter(|part| !part.is_empty())
        .collect()
}

/// Matches a `var(` with its target and comma, or a whole quoted string, so
/// that text inside quotes is never read as a reference.
fn references(text: &str) -> impl Iterator<Item = regex::Captures<'_>> {
    static_regex!(r#"(?is)"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|\bvar\(\s*(--[^\s,()]+)\s*(,)?"#)
        .captures_iter(text)
        .filter(|found| found.get(1).is_some())
}

/// The targets a value names outside any fallback, each with its fallback.
fn outer_references(text: &str) -> Vec<(&str, Option<&str>)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(captures) = references(&text[from..]).next() {
        let (Some(whole), Some(target)) = (captures.get(0), captures.get(1)) else {
            break;
        };
        let start = from + whole.end();
        let mut depth = 0usize;
        let mut close = text.len();
        let marks = static_regex!(r#"(?s)"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|[()]"#)
            .find_iter(&text[start..]);
        for mark in marks {
            match mark.as_str() {
                "(" => depth += 1,
                ")" if depth == 0 => {
                    close = start + mark.start();
                    break;
                }
                ")" => depth -= 1,
                _ => {}
            }
        }
        let fallback = captures.get(2).map(|_| text[start..close].trim_ascii());
        found.push((target.as_str(), fallback));
        from = close;
    }
    found
}

type Value<'a> = Result<&'a str, Broken<'a>>;

/// What is known about the target of a reference.
enum Found<'a> {
    Value(Value<'a>),
    /// It has to be worked out first.
    Later,
    /// It needs the token that is being read, so the two are in a loop.
    Loops,
}

/// Works out what a value stands for. As in CSS, a fallback applies when its
/// target is missing or is itself broken, and is not looked at otherwise.
struct Reader<'a> {
    value: &'a str,
    /// Whether the value is one `var(…)` and nothing else.
    alias: bool,
    /// The references still to look up, the next one last.
    open: Vec<(&'a str, Option<&'a str>)>,
    /// The first reference that has no value and no fallback.
    broken: Option<Broken<'a>>,
    /// Whether the token is in a loop, which no fallback can mend.
    loops: bool,
}

impl<'a> Reader<'a> {
    fn new(value: &'a str) -> Self {
        let mut open = outer_references(value);
        open.reverse();
        Self {
            value,
            alias: single_call(value).is_some_and(|(name, _)| name.eq_ignore_ascii_case("var")),
            open,
            broken: None,
            loops: false,
        }
    }

    /// Stops at a target that is not known yet, gives its name, and goes on from
    /// the same reference the next time. A broken reference does not end the
    /// reading, because a later one can still close a loop.
    fn read(
        &mut self,
        mut look_up: impl FnMut(&'a str) -> Found<'a>,
    ) -> Result<Value<'a>, &'a str> {
        while let Some(&(target, fallback)) = self.open.last() {
            let found = match look_up(target) {
                Found::Later => return Err(target),
                Found::Loops => {
                    self.loops = true;
                    Err(Broken::Loop(target))
                }
                Found::Value(value) => value,
            };
            self.open.pop();
            match (found, fallback.filter(|_| !self.loops)) {
                (Err(_), Some(fallback)) if self.alias => *self = Self::new(fallback),
                (Err(_), Some(fallback)) => self.open.extend(Self::new(fallback).open),
                (Err(broken), None) => {
                    self.broken.get_or_insert(broken);
                }
                (Ok(value), _) if self.alias => return Ok(Ok(value)),
                (Ok(_), _) => {}
            }
        }
        Ok(self.broken.map_or(Ok(self.value), Err))
    }
}

/// A token that waits for the ones after it on the path.
struct Step<'a> {
    name: &'a str,
    reader: Reader<'a>,
    /// The earliest place on the path that a loop through this token reaches.
    loops_to: Option<usize>,
    /// How many tokens were in an open loop when this one was reached.
    looped: usize,
}

/// One theme's tokens, their values, and which tokens use each of them.
struct Theme<'a> {
    tokens: Tokens<'a>,
    values: BTreeMap<&'a str, Value<'a>>,
    users: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

impl<'a> Theme<'a> {
    /// Work out each token after the ones it turns out to need, and find loops
    /// the way Tarjan's algorithm does. This never recurses, because a generated
    /// file can chain thousands of aliases.
    fn new(tokens: Tokens<'a>) -> Self {
        let mut users: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut values: BTreeMap<&str, Value> = BTreeMap::new();
        // The place on the path of each token that is on it. A token that is
        // done but in a loop with one on the path has the place of that one.
        let mut places: BTreeMap<&str, usize> = BTreeMap::new();
        let mut looped: Vec<&str> = Vec::new();
        let mut path: Vec<Step> = Vec::new();
        for &first in tokens.keys() {
            let mut next = Some(first).filter(|name| !values.contains_key(name));
            loop {
                if let Some((name, token)) = next.and_then(|name| Some((name, tokens.get(name)?))) {
                    places.insert(name, path.len());
                    path.push(Step {
                        name,
                        reader: Reader::new(&token.value),
                        loops_to: None,
                        looped: looped.len(),
                    });
                }
                let place = path.len().saturating_sub(1);
                let Some(step) = path.last_mut() else { break };
                let name = step.name;
                let loops_to = &mut step.loops_to;
                let read = step.reader.read(|target| {
                    users.entry(target).or_default().insert(name);
                    if let Some(&place) = places.get(target) {
                        *loops_to = Some(loops_to.map_or(place, |back| back.min(place)));
                        Found::Loops
                    } else if let Some(value) = values.get(target) {
                        Found::Value(*value)
                    } else if tokens.contains_key(target) {
                        Found::Later
                    } else {
                        Found::Value(Err(Broken::Missing(target)))
                    }
                });
                next = read.err();
                let Ok(value) = read else { continue };
                let (back, before) = (step.loops_to, step.looped);
                path.pop();
                values.insert(name, back.map_or(value, |_| Err(Broken::Loop(name))));
                if let Some(back) = back.filter(|back| *back < place) {
                    places.insert(name, back);
                    looped.push(name);
                } else {
                    places.remove(name);
                    for name in looped.drain(before..) {
                        places.remove(name);
                    }
                }
            }
        }
        Self {
            tokens,
            values,
            users,
        }
    }
}

/// The tokens that change between the themes, themselves or through a token
/// that they use.
fn changing<'a>(light: &Theme<'a>, dark: &Theme<'a>) -> BTreeSet<&'a str> {
    let differs = |name: &str, token: &CssToken| {
        light
            .tokens
            .get(name)
            .is_none_or(|t| t.value != token.value)
            || token.value.to_ascii_lowercase().contains("light-dark(")
    };
    let mut open: Vec<&str> = dark
        .tokens
        .iter()
        .filter(|(name, token)| differs(name, token))
        .map(|(name, _)| *name)
        .collect();
    let mut changing = BTreeSet::new();
    while let Some(name) = open.pop() {
        if changing.insert(name) {
            open.extend(dark.users.get(name).into_iter().flatten());
        }
    }
    changing
}

/// Offsets can come from other tokens, so one `var(…)` may hold several.
pub(super) fn is_shadow(value: &str) -> bool {
    let parts = parts(value);
    let lengths = parts.iter().filter(|part| length(part).is_some()).count();
    let composed = parts
        .iter()
        .any(|part| part.to_ascii_lowercase().starts_with("var("));
    lengths >= 2 || (composed && parts.len() >= 2) || value.eq_ignore_ascii_case("none")
}

pub(super) fn is_font_shorthand(value: &str) -> bool {
    static_regex!(r#"(?i)(?:^|\s)[0-9.]+(?:px|rem|em)(?:\s*/\s*[0-9.]+[a-z%]*)?\s+["'a-z]"#)
        .is_match(value)
}

pub(super) fn is_weight(value: &str) -> bool {
    value
        .parse::<u16>()
        .is_ok_and(|weight| (1..=1000).contains(&weight))
        || value.eq_ignore_ascii_case("normal")
        || value.eq_ignore_ascii_case("bold")
}

/// `--fontSizeBody` and `--font_size_body` read as `--font-size-body`.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut after_word = false;
    for c in name.chars() {
        if after_word && c.is_ascii_uppercase() {
            out.push('-');
        }
        after_word = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(if c == '_' {
            '-'
        } else {
            c.to_ascii_lowercase()
        });
    }
    out
}

/// The scale a token belongs to. Its value is `None` when it is broken, which
/// leaves the name to decide. Colors have a section of their own.
pub(in crate::core) fn classify(raw_name: &str, value: Option<&str>) -> Option<Kind> {
    let name = kebab(raw_name);
    // `elevation1` is the word `elevation`.
    let segments: Vec<&str> = name
        .split('-')
        .map(|segment| segment.trim_end_matches(|c: char| c.is_ascii_digit()))
        .filter(|segment| !segment.is_empty())
        .collect();
    let has = |words: &[&str]| segments.iter().any(|segment| words.contains(segment));
    let starts = |word: &str| segments.iter().any(|segment| segment.starts_with(word));
    let fits = |test: &dyn Fn(&str) -> bool| value.is_none_or(test);
    let measured = |value: &str| parts(value).into_iter().any(|part| length(part).is_some());

    let shadow = name.contains("shadow") || has(&["elevation"]);
    if shadow && value.is_some_and(is_shadow) {
        return Some(Kind::Shadow);
    }
    if is_color(raw_name, value) {
        return None;
    }
    if name.contains("line-height") || name.contains("lineheight") || has(&["leading", "lh"]) {
        return Some(Kind::LineHeight);
    }
    if name.contains("letter-spacing") || name.contains("word-spacing") || has(&["tracking"]) {
        return None;
    }
    let numeric_font = has(&["font"]) && value.is_some_and(|v| v.parse::<u16>().is_ok());
    if (name.contains("weight") || numeric_font) && fits(&is_weight) {
        return Some(Kind::Weight);
    }
    let sized = static_regex!(
        r"^--type(?:-|$)|(?:font|text|type)-?size|size-text|-(?:text|typescale)-.*-size$"
    )
    .is_match(&name)
        && !name.contains("family");
    let step = value.is_some()
        && static_regex!(
            r"-(?:text|font)(?:-(?:[0-9]*x*[sl]|sm|md|lg|base|body|caption|title|heading|display|small|large|lead|label|code|mono|h[1-6]|[0-9]+))+$"
        )
        .is_match(&name);
    if (sized || step) && fits(&|v| length(v).is_some() || is_font_shorthand(v)) {
        return Some(Kind::Size);
    }
    let setting = has(&[
        "style",
        "feature",
        "features",
        "variation",
        "variant",
        "settings",
        "smoothing",
        "stretch",
        "size",
        "kerning",
        "synthesis",
        "weight",
    ]);
    if (has(&["font", "fonts", "family", "typeface"]) || name.contains("fontfamily"))
        && !setting
        && fits(&|v| !v.is_empty() && v.parse::<f64>().is_err() && !measured(v))
    {
        return Some(Kind::Family);
    }
    if shadow {
        return Some(Kind::Shadow);
    }
    if name.contains("radius") || has(&["radii", "rounded"]) {
        return Some(Kind::Radius);
    }
    if has(&[
        "space", "spaces", "spacing", "spacer", "gap", "gaps", "inset",
    ]) && fits(&measured)
    {
        return Some(Kind::Spacing);
    }
    if name.contains("duration")
        || name.contains("motion")
        || starts("ease")
        || starts("easing")
        || starts("transition")
    {
        return Some(Kind::Motion);
    }
    let role = has(&[
        "bg",
        "background",
        "fg",
        "foreground",
        "surface",
        "border",
        "ink",
        "text",
    ]);
    let single = value.is_some_and(|value| length(value).is_some());
    (is_breakpoint_name(raw_name) && (single || !role)).then_some(Kind::Breakpoint)
}

/// The light tokens, and the dark ones on top of them.
fn themes(doc: &TokenDocument) -> (Theme<'_>, Theme<'_>) {
    let light: Tokens = doc.light.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut dark = light.clone();
    dark.extend(doc.dark.iter().map(|t| (t.name.as_str(), t)));
    (Theme::new(light), Theme::new(dark))
}

/// Every token name once, in the order the file has them.
fn names(doc: &TokenDocument) -> impl Iterator<Item = &str> {
    let mut seen = BTreeSet::new();
    doc.all_tokens()
        .map(|token| token.name.as_str())
        .filter(move |name| seen.insert(*name))
}

/// Every token once, with what its value stands for in the first theme that has
/// a usable one.
pub(in crate::core) fn resolved(doc: &TokenDocument) -> Vec<(&str, Option<&str>)> {
    let (light, dark) = themes(doc);
    names(doc)
        .map(|name| {
            let mut values = [&light, &dark]
                .into_iter()
                .filter_map(|theme| theme.values.get(name));
            (name, values.find_map(|value| value.ok()))
        })
        .collect()
}

/// Every token that belongs to a scale, once, in the order the file has them.
pub(super) fn entries<'a>(doc: &'a TokenDocument) -> Vec<Entry<'a>> {
    let (light, dark) = themes(doc);
    let changing = changing(&light, &dark);
    let has_light = Themes::of(doc).light;

    names(doc)
        .filter_map(|name| {
            let view = |label, needs, theme: &Theme<'a>| {
                Some(View {
                    label,
                    dark: needs,
                    token: theme.tokens.get(name)?,
                    value: *theme.values.get(name)?,
                })
            };
            let views: Vec<View> = if !has_light {
                view(None, Some(true), &dark).into_iter().collect()
            } else if !changing.contains(name) {
                view(None, None, &light).into_iter().collect()
            } else {
                let both = [
                    view(Some("Light"), Some(false), &light),
                    view(Some("Dark"), Some(true), &dark),
                ];
                both.into_iter().flatten().collect()
            };
            let value = views.iter().find_map(|view| view.value.ok());
            let kind = classify(name, value)?;
            Some(Entry { name, kind, views })
        })
        .collect()
}

/// The token that a type size is meant to be used with. Either it extends the
/// size's own name (`--text-sm` and `--text-sm--line-height`), or both name the
/// same step (`--font-size-title` and `--line-height-title`). Bare numbers in
/// separate scales, such as `--type-1` and `--font-weight-1`, are not a pair.
pub(super) fn partner<'e, 'a>(
    size: &str,
    kind: Kind,
    all: &'e [Entry<'a>],
) -> Option<&'e Entry<'a>> {
    let size = kebab(size);
    let stem = static_regex!(r"-+size$").replace(&size, "");
    let step =
        static_regex!(r"^--(?:font-size|text-size|size-text|type|text|font)-+").replace(&stem, "");
    let property = match kind {
        Kind::LineHeight => static_regex!(r"^(?:line-height|leading|lh)$"),
        Kind::Weight => static_regex!(r"^(?:font-)?weight$"),
        _ => static_regex!(r"^(?:font-family|family|font)$"),
    };
    let prefix = match kind {
        Kind::LineHeight => static_regex!(r"^--(?:line-height|leading|lh)-+"),
        Kind::Weight => static_regex!(r"^--(?:font-)?weight-+"),
        _ => static_regex!(r"^--(?:font-family|family|font)-+"),
    };
    let named = step.contains(|c: char| c.is_ascii_alphabetic())
        || (kind == Kind::LineHeight && size.starts_with("--font-size"));
    let candidates: Vec<(String, &Entry)> = all
        .iter()
        .filter(|entry| entry.kind == kind && entry.value().is_some())
        .map(|entry| (kebab(entry.name), entry))
        .collect();
    let extends = |name: &str| {
        name.strip_prefix(&*stem)
            .is_some_and(|rest| property.is_match(rest.trim_start_matches('-')))
    };
    let same_step = |name: &str| named && prefix.is_match(name) && prefix.replace(name, "") == step;
    candidates
        .iter()
        .find(|(name, _)| extends(name))
        .or_else(|| candidates.iter().find(|(name, _)| same_step(name)))
        .map(|(_, entry)| *entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tokens::parse_tokens_css;

    #[test]
    fn sorts_common_naming_schemes_into_scales() {
        use Kind::*;
        for (name, value, kind) in [
            ("--type-1", "13px", Some(Size)),
            ("--text-2xl-size", "18px", Some(Size)),
            ("--text-sm", "0.875rem", Some(Size)),
            ("--acme-font-size-lg", "clamp(1rem, 4vw, 3rem)", Some(Size)),
            ("--type-body", "400 16px/1.5 Inter, sans-serif", Some(Size)),
            ("--text-sm--line-height", "1.4", Some(LineHeight)),
            ("--leading-tight", "1.1", Some(LineHeight)),
            ("--font-weight-regular", "420", Some(Weight)),
            ("--font-1", "Inter, sans-serif", Some(Family)),
            ("--type-family-body", "Georgia", Some(Family)),
            ("--gap-lg", "24px", Some(Spacing)),
            ("--space-192", "768px", Some(Spacing)),
            ("--radius-pill", "999px", Some(Radius)),
            ("--inset-shadow-sm", "inset 0 1px 2px #000", Some(Shadow)),
            ("--color-shadow-sm", "0 1px 2px #000", Some(Shadow)),
            ("--elevation-0", "none", Some(Shadow)),
            ("--bp_wide", "90rem", Some(Breakpoint)),
            ("--breakpoints-lg", "(min-width: 900px)", Some(Breakpoint)),
            ("--ease-out", "cubic-bezier(0, 0, 0, 1)", Some(Motion)),
            ("--fade-duration", "120ms", Some(Motion)),
            ("--shadow-color", "rgba(0, 0, 0, 0.2)", None),
            ("--screen-bg", "linear-gradient(#000, #fff)", None),
            ("--text-muted", "#777", None),
            ("--text-indent", "16px", None),
            ("--text-sm-tracking", "0.02em", None),
            ("--font-style", "italic", None),
            ("--type-scale", "1.25", None),
            ("--md-sys-typescale-body-large-size", "16px", Some(Size)),
            ("--fontSizeBody", "16px", Some(Size)),
            ("--fontStack-sansSerif", "Georgia, serif", Some(Family)),
            ("--spaceUnit", "4px", Some(Spacing)),
            ("--elevation1", "0 1px 2px #000", Some(Shadow)),
            (
                "--shadow-composed",
                "inset var(--offset) #000",
                Some(Shadow),
            ),
            ("--transitions-button", "all 120ms", Some(Motion)),
            ("--bp-text", "900px", Some(Breakpoint)),
            ("--max-width-xl", "768px", None),
            ("--release-width", "300px", None),
            ("--space-ratio", "2", None),
        ] {
            assert_eq!(classify(name, Some(value)), kind, "{name}: {value}");
        }
    }

    #[test]
    fn a_broken_alias_is_sorted_by_its_name() {
        for (name, kind) in [
            ("--space-lost", Some(Kind::Spacing)),
            ("--font-size-lost", Some(Kind::Size)),
            ("--font-lost", Some(Kind::Family)),
            ("--screen-lost", Some(Kind::Breakpoint)),
            ("--text-link", None),
            ("--color-shadow", None),
            ("--screen-bg", None),
        ] {
            assert_eq!(classify(name, None), kind, "{name}");
        }
    }

    #[test]
    fn measures_only_values_that_are_one_length() {
        for (value, expected) in [
            ("40rem", Some(Length::Px(640.0))),
            (".5em", Some(Length::Px(8.0))),
            ("-4PX", Some(Length::Px(-4.0))),
            ("0", Some(Length::Px(0.0))),
            ("5vw", Some(Length::Live)),
            ("50%", Some(Length::Live)),
            ("calc(1px + 2vw)", Some(Length::Live)),
            ("768", None),
            ("120ms", None),
            ("1e999px", Some(Length::Live)),
            ("1e308em", Some(Length::Live)),
            ("12px 16px", None),
            ("(min-width: 900px)", None),
        ] {
            assert_eq!(length(value), expected, "{value}");
        }
        assert_eq!(
            parts("0 1px rgb(0 0 0 / 1), 2px"),
            ["0", "1px", "rgb(0 0 0 / 1)", "2px"]
        );
    }

    #[test]
    fn reports_what_breaks_an_alias_at_any_depth() {
        let doc = parse_tokens_css(
            ":root { --space-a: var(--space-b); --space-b: calc(var(--gone) * 2);
              --space-c: var(--space-d); --space-d: var(--space-c);
              --space-e: calc(var(--gone, 4px) * 2); --space-f: calc(var(--space-f) + 1px); }",
        );
        let broken: Vec<_> = entries(&doc)
            .into_iter()
            .map(|entry| entry.views[0].value.err())
            .collect();
        assert_eq!(broken[0], Some(Broken::Missing("--gone")));
        assert_eq!(broken[1], Some(Broken::Missing("--gone")));
        assert!(matches!(broken[2], Some(Broken::Loop(_))));
        assert!(matches!(broken[3], Some(Broken::Loop(_))));
        assert_eq!(broken[4], None);
        assert_eq!(broken[5], Some(Broken::Loop("--space-f")));
    }

    #[test]
    fn values_follow_the_css_rules_for_fallbacks_strings_and_loops() {
        let doc = parse_tokens_css(
            r#":root { --lost: var(--gone); --space-a: var(--lost, 12px);
              --space-b: calc(var(--lost, var(--gone, 2px)) * 2);
              --space-c: var(--space-c, 4px); --space-d: var(--space-c, 4px);
              --space-e: var(--space-c); --font-odd: "var(--gone)", monospace; }"#,
        );
        let all = entries(&doc);
        let value = |name: &str| {
            let entry = all.iter().find(|entry| entry.name == name).unwrap();
            entry.views[0].value
        };
        assert_eq!(value("--space-a"), Ok("12px"));
        assert!(value("--space-b").is_ok());
        assert_eq!(value("--space-c"), Err(Broken::Loop("--space-c")));
        assert_eq!(value("--space-d"), Ok("4px"));
        assert_eq!(value("--space-e"), Err(Broken::Loop("--space-c")));
        assert!(value("--font-odd").is_ok());
    }

    #[test]
    fn a_fallback_that_is_not_used_changes_nothing() {
        let doc = parse_tokens_css(
            r#":root { --color-bg: #fff; --space-real: 8px; --space-a: var(--space-real, var(--space-a));
              --space-b: var(--space-a, 4px); --space-c: var(--space-d, 2px); --space-d: var(--space-c);
              --space-e: var(--space-real, var(--night)); --night: 1px;
              --font-odd: var(--gone, "a)b", var(--lost)); }
              .dark { --color-bg: #111; --night: 2px; }"#,
        );
        let all = entries(&doc);
        let views = |name: &str| {
            let entry = all.iter().find(|entry| entry.name == name).unwrap();
            &entry.views
        };
        assert_eq!(views("--space-a")[0].value, Ok("8px"));
        assert_eq!(views("--space-b")[0].value, Ok("8px"));
        for name in ["--space-c", "--space-d"] {
            assert!(matches!(views(name)[0].value, Err(Broken::Loop(_))));
        }
        assert_eq!(views("--space-e").len(), 1, "the same in both themes");
        assert_eq!(
            views("--font-odd")[0].value,
            Err(Broken::Missing("--lost")),
            "a bracket in quotes does not end the fallback"
        );
    }

    #[test]
    fn long_alias_chains_neither_overflow_the_stack_nor_stall() {
        let mut css = String::from(":root { --color-bg: #fff;");
        for i in 0..20_000 {
            css.push_str(&format!("--space-{i}: var(--space-{});", i + 1));
            css.push_str(&format!("--gap-{i}: calc(var(--gap-{}) * 1);", i + 1));
        }
        css.push_str("--space-20000: 4px; --gap-20000: 1px; } .dark { --gap-20000: 2px; }");
        let doc = parse_tokens_css(&css);
        let all = entries(&doc);
        assert_eq!(all.len(), 40_002);
        assert_eq!(all[0].value(), Some("4px"));
        assert_eq!(
            all[1].views.len(),
            2,
            "a change at the end of a chain shows"
        );
    }

    #[test]
    fn a_loop_is_the_tokens_that_need_each_other() {
        // What Chromium computes for the same tokens. `None` is no value.
        for (css, expected) in [
            (
                "--space-b: calc(var(--gone, var(--lost)) + var(--space-d)); --space-d: var(--space-b, 1px);",
                [("--space-b", None), ("--space-d", None)].as_slice(),
            ),
            (
                "--space-a: var(--space-b, var(--space-c)); --space-b: var(--space-a, var(--space-c)); --space-c: var(--space-b, 5px);",
                &[("--space-a", None), ("--space-b", None), ("--space-c", Some("5px"))],
            ),
            (
                "--space-a: calc(var(--space-c) + var(--space-d)); --space-c: var(--space-a); --space-d: var(--space-c, 5px); --space-e: var(--space-d, 2px);",
                &[("--space-a", None), ("--space-c", None), ("--space-d", None), ("--space-e", Some("2px"))],
            ),
            (
                "--space-a: calc(var(--space-a) + var(--gone, var(--space-b))); --space-b: var(--space-a, 5px);",
                &[("--space-a", None), ("--space-b", Some("5px"))],
            ),
        ] {
            let doc = parse_tokens_css(&format!(":root {{ {css} }}"));
            let all = entries(&doc);
            for (name, value) in expected {
                let entry = all.iter().find(|entry| entry.name == *name).unwrap();
                let found = entry.views[0].value;
                assert_eq!(found.ok(), *value, "{name} in {css}");
                if value.is_none() {
                    assert_eq!(found, Err(Broken::Loop(name)));
                }
            }
        }
    }

    #[test]
    fn a_value_with_many_references_is_read_once() {
        let mut css = String::from(":root { --color-bg: #fff; --space-a: calc(0px");
        let mut targets = String::new();
        for i in 0..5_000 {
            css.push_str(&format!(" + var(--zz-{i})"));
            targets.push_str(&format!("--zz-{i}: 1px;"));
        }
        let doc = parse_tokens_css(&format!("{css}); {targets} }}"));
        assert!(entries(&doc)[0].views[0].value.is_ok());
    }

    #[test]
    fn shows_both_themes_only_when_the_token_looks_different() {
        let doc = parse_tokens_css(
            ":root { --ink: #111; --tint: #0003; --shadow-a: 0 1px 2px var(--tint);
              --shadow-b: 0 1px 2px #000; --space-1: 4px; }
             .dark { --ink: #eee; --tint: #000c; --space-1: 4px; --radius-night: 8px; }",
        );
        let labels = |name: &str| -> Vec<Option<&str>> {
            let all = entries(&doc);
            let entry = all.iter().find(|entry| entry.name == name).unwrap();
            entry.views.iter().map(|view| view.label).collect()
        };
        assert_eq!(labels("--shadow-a"), [Some("Light"), Some("Dark")]);
        assert_eq!(labels("--shadow-b"), [None]);
        assert_eq!(labels("--space-1"), [None]);
        assert_eq!(labels("--radius-night"), [Some("Dark")]);
    }

    #[test]
    fn pairs_sizes_by_name_but_not_by_number_across_scales() {
        let doc = parse_tokens_css(
            ":root { --type-1: 13px; --font-1: Inter; --font-weight-1: 400; --leading-1: 2;
              --text-sm: 14px; --text-sm--line-height: 1.4; --text-sm-weight: 500;
              --text-p-sm-size: 14px; --text-p-sm-line-height: 1.5;
              --font-size-title: 30px; --line-height-title: 1.1; --font-title: Georgia;
              --font-size-2: 12px; --line-height-2: 1.3; }",
        );
        let all = entries(&doc);
        let pair = |size, kind| partner(size, kind, &all).map(|entry| entry.name);
        for kind in [Kind::Family, Kind::Weight, Kind::LineHeight] {
            assert_eq!(pair("--type-1", kind), None);
        }
        assert_eq!(
            pair("--text-sm", Kind::LineHeight),
            Some("--text-sm--line-height")
        );
        assert_eq!(pair("--text-sm", Kind::Weight), Some("--text-sm-weight"));
        assert_eq!(
            pair("--text-p-sm-size", Kind::LineHeight),
            Some("--text-p-sm-line-height")
        );
        assert_eq!(
            pair("--font-size-title", Kind::LineHeight),
            Some("--line-height-title")
        );
        assert_eq!(
            pair("--font-size-title", Kind::Family),
            Some("--font-title")
        );
        assert_eq!(
            pair("--font-size-2", Kind::LineHeight),
            Some("--line-height-2")
        );

        let doc = parse_tokens_css(
            ":root { --fontSizeBody: 16px; --fontWeightBody: 600; --lineHeightBody: 1.4; }",
        );
        let all = entries(&doc);
        let pair = |kind| partner("--fontSizeBody", kind, &all).map(|entry| entry.name);
        assert_eq!(pair(Kind::Weight), Some("--fontWeightBody"));
        assert_eq!(pair(Kind::LineHeight), Some("--lineHeightBody"));
    }
}
