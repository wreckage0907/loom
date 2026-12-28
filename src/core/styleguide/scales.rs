//! Sorts a system's tokens into the scales that the guide shows.

use std::collections::BTreeSet;

use super::palette::{is_color, single_call, Tokens};
use super::Themes;
use crate::core::conformance::is_breakpoint_name;
use crate::core::normalize::PX_PER_EM;
use crate::core::tokens::{CssToken, TokenDocument};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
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
pub(super) struct View<'a> {
    /// Set when the token looks different in the other theme.
    pub label: Option<&'static str>,
    /// The theme a sample needs, or `None` to follow the page.
    pub dark: Option<bool>,
    pub token: &'a CssToken,
    pub value: Result<&'a str, Broken<'a>>,
}

pub(super) struct Entry<'a> {
    pub name: &'a str,
    pub kind: Kind,
    pub views: Vec<View<'a>>,
}

impl Entry<'_> {
    /// The first usable value, for sorting and pairing.
    pub fn value(&self) -> Option<&str> {
        self.views.iter().find_map(|view| view.value.ok())
    }

    pub fn px(&self) -> Option<f64> {
        parts(self.value()?)
            .first()
            .and_then(|part| match length(part) {
                Some(Length::Px(px)) => Some(px),
                _ => None,
            })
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
    match unit.to_ascii_lowercase().as_str() {
        "px" => Some(Length::Px(number)),
        "rem" | "em" => Some(Length::Px(number * PX_PER_EM)),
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

/// Follow a value that is only `var(…)` to what it stands for in one theme. A
/// fallback applies when its target is undefined.
pub(super) fn follow<'a>(mut value: &'a str, theme: &Tokens<'a>) -> Result<&'a str, Broken<'a>> {
    let mut seen = BTreeSet::new();
    while let Some((_, args)) =
        single_call(value).filter(|(name, _)| name.eq_ignore_ascii_case("var"))
    {
        let (target, fallback) = args
            .split_once(',')
            .map_or((args, None), |(target, rest)| (target, Some(rest)));
        let target = target.trim_ascii();
        value = match (theme.get(target), fallback) {
            (Some(next), _) if seen.insert(target) => &next.value,
            (Some(_), _) => return Err(Broken::Loop(target)),
            (None, Some(fallback)) => fallback.trim_ascii(),
            (None, None) => return Err(Broken::Missing(target)),
        };
    }
    Ok(value)
}

/// The tokens a value mentions, and whether each has a fallback.
fn references(value: &str) -> impl Iterator<Item = (&str, bool)> {
    static_regex!(r"(?i)\bvar\(\s*(--[^\s,()]+)\s*(,)?")
        .captures_iter(value)
        .filter_map(|found| Some((found.get(1)?.as_str(), found.get(2).is_some())))
}

/// The first reference inside a value, at any depth, that a browser could not
/// resolve. It would drop the whole declaration.
fn broken_part<'a>(
    value: &'a str,
    theme: &Tokens<'a>,
    open: &mut Vec<&'a str>,
    sound: &mut BTreeSet<&'a str>,
) -> Option<Broken<'a>> {
    references(value).find_map(|(target, fallback)| {
        let Some(next) = theme.get(target) else {
            return (!fallback).then_some(Broken::Missing(target));
        };
        if sound.contains(target) {
            return None;
        }
        if open.contains(&target) {
            return Some(Broken::Loop(target));
        }
        open.push(target);
        let broken = broken_part(&next.value, theme, open, sound);
        open.pop();
        if broken.is_none() {
            sound.insert(target);
        }
        broken
    })
}

fn resolve<'a>(token: &'a CssToken, theme: &Tokens<'a>) -> Result<&'a str, Broken<'a>> {
    let value = follow(&token.value, theme)?;
    match broken_part(value, theme, &mut vec![&token.name], &mut BTreeSet::new()) {
        Some(broken) => Err(broken),
        None => Ok(value),
    }
}

/// Whether a token, or one it refers to, changes between the themes.
fn varies<'a>(
    name: &'a str,
    light: &Tokens<'a>,
    dark: &Tokens<'a>,
    seen: &mut BTreeSet<&'a str>,
) -> bool {
    if !seen.insert(name) {
        return false;
    }
    match (light.get(name), dark.get(name)) {
        (Some(a), Some(b)) => {
            a.value != b.value
                || a.value.to_ascii_lowercase().contains("light-dark(")
                || references(&a.value).any(|(target, _)| varies(target, light, dark, seen))
        }
        (a, b) => a.is_some() != b.is_some(),
    }
}

pub(super) fn is_shadow(value: &str) -> bool {
    let offsets = parts(value)
        .into_iter()
        .filter(|part| length(part).is_some() || part.to_ascii_lowercase().starts_with("var("))
        .count();
    offsets >= 2 || value.eq_ignore_ascii_case("none")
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

/// The scale a token belongs to. Its value is `None` when it is broken, which
/// leaves the name to decide. Colors have a section of their own.
pub(super) fn classify(name: &str, value: Option<&str>) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let segments: Vec<&str> = name.split(['-', '_']).filter(|s| !s.is_empty()).collect();
    let has = |words: &[&str]| segments.iter().any(|segment| words.contains(segment));
    let fits = |test: &dyn Fn(&str) -> bool| value.is_none_or(test);
    let measured = |value: &str| parts(value).into_iter().any(|part| length(part).is_some());

    let shadow = name.contains("shadow") || has(&["elevation"]);
    if shadow && value.is_some_and(is_shadow) {
        return Some(Kind::Shadow);
    }
    if is_color(&name, value) {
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
        r"^--type(?:[-_]|$)|(?:font|text|type)[-_]?size|size-text|(?:^|[-_])text[-_].*[-_]size$"
    )
    .is_match(&name)
        && !name.contains("family");
    let step = value.is_some()
        && static_regex!(
            r"(?:^|[-_])(?:text|font)(?:[-_](?:[0-9]*x*[sl]|sm|md|lg|base|body|caption|title|heading|display|small|large|lead|label|code|mono|h[1-6]|[0-9]+))+$"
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
        || segments
            .iter()
            .any(|s| s.starts_with("ease") || s.starts_with("easing") || *s == "transition")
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
    (is_breakpoint_name(&name) && !role).then_some(Kind::Breakpoint)
}

/// Every token that belongs to a scale, once, in the order the file has them.
pub(super) fn entries(doc: &TokenDocument) -> Vec<Entry<'_>> {
    let light: Tokens = doc.light.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut dark = light.clone();
    dark.extend(doc.dark.iter().map(|t| (t.name.as_str(), t)));
    let themes = Themes::of(doc);

    let view = |label, needs, token, theme| View {
        label,
        dark: needs,
        token,
        value: resolve(token, theme),
    };
    let mut seen = BTreeSet::new();
    doc.all_tokens()
        .map(|token| token.name.as_str())
        .filter(|name| seen.insert(*name))
        .filter_map(|name| {
            let mut views = Vec::new();
            if !themes.light {
                views.push(view(None, Some(true), *dark.get(name)?, &dark));
            } else if !varies(name, &light, &dark, &mut BTreeSet::new()) {
                views.push(view(None, None, *light.get(name)?, &light));
            } else {
                if let Some(token) = light.get(name) {
                    views.push(view(Some("Light"), Some(false), token, &light));
                }
                views.push(view(Some("Dark"), Some(true), *dark.get(name)?, &dark));
            }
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
    let size = size.to_ascii_lowercase();
    let stem = static_regex!(r"[-_]+size$").replace(&size, "");
    let step = static_regex!(r"^--(?:font-size|text-size|size-text|type|text|font)[-_]+")
        .replace(&stem, "");
    let property = match kind {
        Kind::LineHeight => static_regex!(r"^(?:line-height|leading|lh)$"),
        Kind::Weight => static_regex!(r"^(?:font-)?weight$"),
        _ => static_regex!(r"^(?:font-family|family|font)$"),
    };
    let prefix = match kind {
        Kind::LineHeight => static_regex!(r"^--(?:line-height|leading|lh)[-_]+"),
        Kind::Weight => static_regex!(r"^--(?:font-)?weight[-_]+"),
        _ => static_regex!(r"^--(?:font-family|family|font)[-_]+"),
    };
    let named = step.contains(|c: char| c.is_ascii_alphabetic())
        || (kind == Kind::LineHeight && size.starts_with("--font-size"));
    let candidates = || {
        all.iter()
            .filter(|entry| entry.kind == kind && entry.value().is_some())
    };
    let extends = |entry: &&Entry| {
        entry
            .name
            .to_ascii_lowercase()
            .strip_prefix(&*stem)
            .is_some_and(|rest| property.is_match(rest.trim_start_matches(['-', '_'])))
    };
    let same_step = |entry: &&Entry| {
        let name = entry.name.to_ascii_lowercase();
        named && prefix.is_match(&name) && prefix.replace(&name, "") == step
    };
    candidates()
        .find(extends)
        .or_else(|| candidates().find(same_step))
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
    }
}
