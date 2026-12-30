//! `tokens.css` and rules to DESIGN.md.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde_yaml_ng::{Mapping, Value};

use super::values::{css_value, yaml_value, Wants};
use super::{clean_name, Note, Prop, Section, MAX_REFERENCES, VERSION};
use crate::config::{MergedRule, RulePolarity};
use crate::core::components::ComponentSpec;
use crate::core::styleguide::palette::single_call;
use crate::core::styleguide::scales::{classify, Kind};
use crate::core::token_index::{one_line, TokenIndex};
use crate::core::tokens::parse_tokens_css;

/// The system to write.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub name: &'a str,
    pub description: Option<&'a str>,
    pub tokens_css: &'a str,
    pub rules: &'a [&'a MergedRule],
    pub recipes: &'a [&'a ComponentSpec],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub markdown: String,
    /// What the format has no place for.
    pub notes: Vec<Note>,
}

/// Write a DESIGN.md. A token that the YAML cannot hold is listed in the prose
/// instead, with a note.
pub fn write(source: &Source<'_>) -> Written {
    let index = TokenIndex::new(source.tokens_css);
    let mut notes = Vec::new();
    let tokens = Tokens::of(&index, source.tokens_css, &mut notes);
    let (placed, prose) = tokens.place(&mut notes);

    let mut front = Mapping::new();
    front.insert("version".into(), VERSION.into());
    front.insert("name".into(), one_line(source.name).into());
    let description = source.description.map(one_line).unwrap_or_default();
    if !description.is_empty() {
        front.insert("description".into(), description.as_str().into());
    }
    for section in Section::ALL {
        let values = tokens.section(section, &placed);
        if !values.is_empty() {
            front.insert(section.key().into(), values.into());
        }
    }
    let yaml = serde_yaml_ng::to_string(&front).unwrap_or_default();

    let mut out = format!("---\n{yaml}---\n");
    if !description.is_empty() {
        // Text that starts like a heading or a code fence would become one.
        let escape = description.starts_with(|c: char| c.is_ascii_punctuation());
        let escape = if escape { "\\" } else { "" };
        let _ = write!(out, "\n## Overview\n\n{escape}{description}\n");
    }
    let comments = |section| tokens.comments(section, &placed);
    let listed = |group: &str| -> Vec<String> {
        let tokens = prose.iter().filter(|token| match group {
            "other" => !["shadows", "breakpoints"].contains(&token.group.as_str()),
            group => token.group == group,
        });
        tokens.map(|token| token.in_prose()).collect()
    };
    let recipes = source.recipes.iter().map(|recipe| {
        let summary = one_line(&recipe.summary);
        format!(
            "**{}** (`{}`): {summary}",
            one_line(&recipe.title),
            recipe.name
        )
    });
    let layout = [comments(Section::Spacing), listed("breakpoints")].concat();
    for (heading, items) in [
        ("Colors", comments(Section::Colors)),
        ("Typography", comments(Section::Typography)),
        ("Layout", layout),
        ("Elevation & Depth", listed("shadows")),
        ("Shapes", comments(Section::Rounded)),
        ("Motion & Micro-interaction", comments(Section::Motion)),
        ("Components", recipes.collect()),
    ] {
        list(&mut out, "##", heading, &items);
    }

    let paths = tokens.paths(&placed);
    let rules = |polarity| rules(source.rules, polarity, &paths);
    let (dos, donts) = (rules(RulePolarity::Do), rules(RulePolarity::Dont));
    if !dos.is_empty() || !donts.is_empty() {
        out.push_str("\n## Do's and Don'ts\n");
        list(&mut out, "###", "Do", &dos);
        list(&mut out, "###", "Don't", &donts);
    }
    list(&mut out, "##", "Other Tokens", &listed("other"));

    for rule in source.rules {
        if one_line(&rule.text).is_empty() {
            notes.push(Note::new(&rule.id, "a rule with no text"));
        } else if rule.enforce.is_some() {
            notes.push(Note::new(
                &rule.id,
                "only the text of the rule is here, not the check that `loom check` runs",
            ));
        }
    }
    Written {
        markdown: out,
        notes,
    }
}

fn list(out: &mut String, level: &str, heading: &str, items: &[String]) {
    if items.is_empty() {
        return;
    }
    let _ = write!(out, "\n{level} {heading}\n\n");
    for item in items {
        let _ = writeln!(out, "- {item}");
    }
}

fn rules(
    rules: &[&MergedRule],
    polarity: RulePolarity,
    paths: &HashMap<String, String>,
) -> Vec<String> {
    rules
        .iter()
        .filter(|rule| rule.polarity == polarity)
        .map(|rule| one_line(&rule.text))
        .filter(|text| !text.is_empty())
        .map(|text| {
            static_regex!(r"--[A-Za-z0-9_-]+\*?")
                .replace_all(&text, |found: &regex::Captures| {
                    let path = paths.get(&found[0]);
                    path.map_or_else(|| found[0].to_owned(), |path| format!("{{{path}}}"))
                })
                .into_owned()
        })
        .collect()
}

struct Token<'a> {
    name: &'a str,
    group: String,
    /// The value as it is in the file.
    light: Option<&'a str>,
    /// The same for the dark theme, when that changes it.
    dark: Option<&'a str>,
    /// Whether the dark theme has no value for it at all.
    light_only: bool,
    comment: Option<String>,
}

impl<'a> Token<'a> {
    fn raw(&self, dark: bool) -> Option<&'a str> {
        match dark {
            true => self.dark.or(self.light.filter(|_| !self.light_only)),
            false => self.light,
        }
    }

    fn in_prose(&self) -> String {
        let mut text = format!("`{}`: ", self.name);
        match (self.light, self.dark) {
            (Some(light), Some(dark)) => {
                let _ = write!(text, "`{light}`, and `{dark}` in the dark theme");
            }
            (Some(light), None) => {
                let _ = write!(text, "`{light}`");
            }
            (None, dark) => {
                let _ = write!(text, "`{}` in the dark theme", dark.unwrap_or_default());
            }
        }
        if let Some(comment) = &self.comment {
            let _ = write!(text, " ({comment})");
        }
        text
    }
}

/// Where a token goes in the YAML.
struct Place {
    section: Section,
    key: String,
    prop: Option<&'static Prop>,
    /// The light and the dark value, without references.
    values: [Option<String>; 2],
    /// Whether the token is in the `light` and `dark` groups.
    themed: bool,
}

impl Place {
    fn path(&self, theme: Option<&str>) -> String {
        let prop = self.prop.map(|prop| prop.key);
        let parts = [Some(self.section.key()), theme, Some(&self.key), prop];
        parts.into_iter().flatten().collect::<Vec<_>>().join(".")
    }

    fn theme(&self, dark: bool) -> Option<&'static str> {
        self.themed.then_some(if dark { "dark" } else { "light" })
    }
}

/// The place of each token that has one, by name.
type Placed<'a> = HashMap<&'a str, Place>;

struct Tokens<'a> {
    /// In the order of the file.
    all: Vec<Token<'a>>,
    by_name: HashMap<&'a str, usize>,
}

impl<'a> Tokens<'a> {
    fn of(index: &'a TokenIndex, tokens_css: &str, notes: &mut Vec<Note>) -> Tokens<'a> {
        let mut order: HashMap<String, usize> = HashMap::new();
        for token in parse_tokens_css(tokens_css).all_tokens() {
            let next = order.len();
            order.entry(token.name.clone()).or_insert(next);
        }
        let mut all: Vec<Token> = Vec::new();
        for (name, group, values) in index.each() {
            for scope in values.scopes {
                notes.push(Note::new(
                    name,
                    format!("its value under `{scope}` has no place in a DESIGN.md"),
                ));
            }
            if values.light.is_none() && values.dark.is_none() {
                continue;
            }
            all.push(Token {
                name,
                group,
                light: values.light,
                dark: values.dark,
                light_only: values.light_only,
                comment: values.comment.map(one_line).filter(|text| says_more(text)),
            });
        }
        all.sort_by_key(|token| order.get(token.name));
        let by_name = all.iter().enumerate().map(|(i, t)| (t.name, i)).collect();
        Tokens { all, by_name }
    }

    /// The value in one theme after following `var()`.
    fn literal(&self, token: &Token<'a>, dark: bool) -> Option<&'a str> {
        self.follow(token, dark).map(|(value, _)| value)
    }

    /// How many times `var()` is followed to get to the value.
    fn references(&self, token: &Token<'a>, dark: bool) -> usize {
        self.follow(token, dark).map_or(0, |(_, count)| count)
    }

    fn follow(&self, token: &Token<'a>, dark: bool) -> Option<(&'a str, usize)> {
        let mut value = token.raw(dark)?;
        for count in 0..=self.all.len() {
            let Some((target, fallback)) = variable(value) else {
                return Some((value, count));
            };
            let next = self.by_name.get(target).map(|&at| &self.all[at]);
            value = next.and_then(|token| token.raw(dark)).or(fallback)?;
        }
        None
    }

    /// Give every token a place in the YAML, or leave it for the prose.
    fn place(&self, notes: &mut Vec<Note>) -> (Placed<'a>, Vec<&Token<'a>>) {
        let mut placed = Placed::new();
        let mut taken: HashSet<(Section, String, Option<&'static str>)> = HashSet::new();
        // The names that `read` gives go first, so that they come back as they were.
        let mut waiting = Vec::new();
        for token in &self.all {
            let own = own_place(token.name);
            match own.and_then(|(section, key, prop)| self.fit(token, section, key, prop).ok()) {
                Some(place) => {
                    taken.insert((place.section, place.key.clone(), place.prop.map(|p| p.key)));
                    placed.insert(token.name, place);
                }
                None => waiting.push(token),
            }
        }
        let mut prose = Vec::new();
        for token in waiting {
            let literal = self.literal(token, false).or(self.literal(token, true));
            let found = match (literal, likely_place(token, literal)) {
                (None, _) => Err("it points to a token that does not exist".to_owned()),
                (_, None) => Err("DESIGN.md has no place for this kind of token".to_owned()),
                (_, Some((section, key, prop))) => self.fit(token, section, key, prop),
            };
            match found {
                Ok(mut place) => {
                    let prop = place.prop.map(|prop| prop.key);
                    let bare = clean_name(token.name);
                    let free = std::iter::once(place.key.clone())
                        .chain(std::iter::once(bare.clone()))
                        .chain((2..).map(|n| format!("{bare}-{n}")))
                        .find(|key| {
                            !key.is_empty() && taken.insert((place.section, key.clone(), prop))
                        });
                    place.key = free.unwrap_or(bare);
                    placed.insert(token.name, place);
                }
                Err(reason) => {
                    notes.push(Note::new(
                        token.name,
                        format!("in the prose only, because {reason}"),
                    ));
                    prose.push(token);
                }
            }
        }
        for token in self.all.iter().filter(|token| token.light_only) {
            if placed.get(token.name).is_some_and(|place| !place.themed) {
                let reason = "only the light theme has it, and a DESIGN.md gives it to both";
                notes.push(Note::new(token.name, reason));
            }
        }
        // A token cannot stand beside a group with the same name.
        if placed.values().any(|place| place.themed) {
            for place in placed.values_mut() {
                place.themed |= place.section == Section::Colors
                    && ["light", "dark"].contains(&place.key.as_str());
            }
        }
        (placed, prose)
    }

    /// Check the values of a token against the place it would take.
    fn fit(
        &self,
        token: &Token<'a>,
        section: Section,
        key: String,
        prop: Option<&'static Prop>,
    ) -> Result<Place, String> {
        let wants = match (prop, section.shape()) {
            (Some(prop), _) => prop.wants,
            (None, Err(wants)) => wants,
            (None, Ok(_)) => return Err("it has several values".to_owned()),
        };
        let value = |dark| match (token.raw(dark), self.literal(token, dark)) {
            (None, _) => Ok(None),
            (Some(raw), None) => {
                let theme = if dark { "dark" } else { "light" };
                Err(format!("`{raw}` has no value in the {theme} theme"))
            }
            (Some(_), Some(literal)) => css_value(wants, literal)
                .map(Some)
                .ok_or_else(|| format!("`{literal}` is not {}", wants.expected())),
        };
        let values = [value(false)?, value(true)?];
        let mut themed = values[0] != values[1];
        if themed && section != Section::Colors {
            if !token.light_only {
                return Err("only colors can differ between the themes".to_owned());
            }
            themed = false;
        }
        Ok(Place {
            section,
            key,
            prop,
            values,
            themed,
        })
    }

    /// The YAML of one section.
    fn section(&self, section: Section, placed: &Placed<'a>) -> Mapping {
        let mut plain = Mapping::new();
        let mut themes = [Mapping::new(), Mapping::new()];
        for token in &self.all {
            let Some(place) = placed.get(token.name).filter(|p| p.section == section) else {
                continue;
            };
            let key = Value::from(place.key.as_str());
            if let Some(prop) = place.prop {
                let value = self.value(token, place, false, placed);
                let props = plain.entry(key).or_insert_with(|| Mapping::new().into());
                if let (Some(value), Some(props)) = (value, props.as_mapping_mut()) {
                    props.insert(prop.key.into(), value);
                }
            } else if place.themed {
                for (dark, theme) in [false, true].into_iter().zip(&mut themes) {
                    let value = self.value(token, place, dark, placed);
                    theme.extend(value.map(|value| (key.clone(), value)));
                }
            } else {
                let value = self.value(token, place, false, placed);
                plain.extend(value.map(|value| (key, value)));
            }
        }
        for value in plain.values_mut() {
            if let (Ok(props), Some(values)) = (section.shape(), value.as_mapping_mut()) {
                let in_order = props
                    .iter()
                    .filter_map(|prop| Some((prop.key.into(), values.remove(prop.key)?)));
                *values = in_order.collect();
            }
        }
        for (name, theme) in ["light", "dark"].into_iter().zip(themes) {
            if !theme.is_empty() {
                plain.insert(name.into(), theme.into());
            }
        }
        plain
    }

    /// A reference when the token points to another of its section, and the
    /// value itself otherwise.
    fn value(
        &self,
        token: &Token<'a>,
        place: &Place,
        dark: bool,
        placed: &Placed<'a>,
    ) -> Option<Value> {
        let literal = place.values[usize::from(dark)].as_deref()?;
        let target = token
            .raw(dark)
            .and_then(variable)
            .and_then(|(target, _)| placed.get(target))
            .filter(|target| place.section.keeps_aliases() && target.section == place.section)
            .filter(|target| target.values[usize::from(dark)].as_deref() == Some(literal))
            .filter(|_| self.references(token, dark) <= MAX_REFERENCES);
        Some(match target {
            Some(target) => format!("{{{}}}", target.path(target.theme(dark))).into(),
            None => {
                let wants = place.prop.map(|prop| prop.wants);
                let wants = wants.or(place.section.shape().err());
                yaml_value(wants.unwrap_or(Wants::Color), literal)
            }
        })
    }

    /// What the comments in the file say about the tokens of a section.
    fn comments(&self, section: Section, placed: &Placed<'a>) -> Vec<String> {
        self.all
            .iter()
            .filter_map(|token| {
                let place = placed.get(token.name).filter(|p| p.section == section)?;
                let prop = place.prop.map(|prop| format!(" {}", prop.key));
                let comment = token.comment.as_ref()?;
                Some(format!(
                    "**{}**{}: {comment}",
                    place.key,
                    prop.unwrap_or_default()
                ))
            })
            .collect()
    }

    /// What each token is called in the file, for the rules.
    fn paths(&self, placed: &Placed<'a>) -> HashMap<String, String> {
        let mut paths = HashMap::new();
        for (name, place) in placed {
            paths.insert((*name).to_owned(), place.path(None));
            if place.prop.is_some() {
                let (section, key) = (place.section, &place.key);
                let all = format!("--{}-{key}-*", section.prefix());
                paths.insert(all, format!("{}.{key}", section.key()));
            }
        }
        paths
    }
}

/// The target and the fallback of a value that is one `var(…)`.
fn variable(value: &str) -> Option<(&str, Option<&str>)> {
    let (_, args) = single_call(value).filter(|(name, _)| name.eq_ignore_ascii_case("var"))?;
    Some(match args.split_once(',') {
        Some((target, fallback)) => (target.trim(), Some(fallback.trim())),
        None => (args.trim(), None),
    })
}

/// Whether a comment says more than what Loom puts there itself.
fn says_more(comment: &str) -> bool {
    !comment.is_empty()
        && comment != super::STRUCTURAL
        && !static_regex!(r"(?i)^[0-9]+ uses?[.;]?$").is_match(comment)
}

type Spot = (Section, String, Option<&'static Prop>);

/// The place that `read` would have taken this name from.
fn own_place(name: &str) -> Option<Spot> {
    Section::ALL.into_iter().find_map(|section| {
        let rest = name.strip_prefix("--")?.strip_prefix(section.prefix())?;
        let rest = rest.strip_prefix('-')?;
        let (key, prop) = match section.shape() {
            Err(_) => (rest, None),
            Ok(props) => props.iter().find_map(|prop| {
                let key = rest.strip_suffix(prop.suffix)?.strip_suffix('-')?;
                Some((key, Some(prop)))
            })?,
        };
        let same = !key.is_empty() && clean_name(key) == key;
        same.then(|| (section, key.to_owned(), prop))
    })
}

/// The place that the role of a token asks for, whatever its name looks like.
fn likely_place(token: &Token<'_>, literal: Option<&str>) -> Option<Spot> {
    let name = token.name.trim_start_matches('-');
    let without = |words: &regex::Regex| clean_name(&words.replace_all(name, ""));
    let typed = |section: Section, key: &str| {
        let props = section.shape().unwrap_or_default();
        props.iter().find(|prop| prop.key == key)
    };
    let (section, key, prop) = match token.group.as_str() {
        "spacing" => {
            let words = static_regex!(r"^(?:spacing|space)[-_]");
            (Section::Spacing, without(words), None)
        }
        "radius" => {
            let words = static_regex!(r"^(?:border[-_]radius|radius|rounded)[-_]");
            (Section::Rounded, without(words), None)
        }
        "typography" => {
            let key = match classify(token.name, literal) {
                Some(Kind::Family) => "fontFamily",
                Some(Kind::Weight) => "fontWeight",
                Some(Kind::Size) => "fontSize",
                Some(Kind::LineHeight) => "lineHeight",
                _ if static_regex!(r"tracking|letter[-_]?spacing").is_match(name) => {
                    "letterSpacing"
                }
                _ if name.contains("feature") => "fontFeature",
                _ if name.contains("variation") => "fontVariation",
                _ => return None,
            };
            let words = static_regex!(
                r"^(?:(?:font|text|type|typescale)[-_])?(?:(?:size|family|weight|line-height|leading|letter-spacing|tracking|features?|variations?)[-_]+)?|[-_]+(?:size|family|weight|line-height|leading|letter-spacing|tracking|features?|variations?)$"
            );
            (
                Section::Typography,
                without(words),
                typed(Section::Typography, key),
            )
        }
        "motion" => {
            let key = match literal {
                Some(value) if css_value(Wants::Duration, value).is_none() => "timingFunction",
                _ if name.contains("delay") => "delay",
                _ => "duration",
            };
            let words = static_regex!(
                r"^(?:motion[-_])?(?:(?:duration|delay|easing|ease|transition)[-_])?|[-_](?:duration|delay|easing|ease)$"
            );
            (Section::Motion, without(words), typed(Section::Motion, key))
        }
        group if group.starts_with("color-") => {
            let words = static_regex!(r"(?i)^colou?rs?[-_]");
            (Section::Colors, without(words), None)
        }
        _ => return None,
    };
    Some((section, key, prop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EnforceRule, RuleLayer};
    use crate::core::design_md::read;

    fn written(tokens_css: &str) -> Written {
        write(&Source {
            name: "Acme",
            description: None,
            tokens_css,
            rules: &[],
            recipes: &[],
        })
    }

    /// The YAML after `name`, and the notes.
    fn yaml(tokens_css: &str) -> (String, Vec<String>) {
        let written = written(tokens_css);
        let (_, rest) = written.markdown.split_once("name: Acme\n").unwrap();
        let (yaml, _) = rest.split_once("---\n").unwrap();
        let notes = written.notes.iter();
        let notes = notes.map(|note| format!("{}: {}", note.path, note.reason));
        (yaml.to_owned(), notes.collect())
    }

    #[test]
    fn tokens_go_where_their_role_asks() {
        for (css, expected) in [
            ("--color-ink: #111; --ink-gray-9: #222;", "colors:\n  ink: '#111'\n  ink-gray-9: '#222'\n"),
            ("--space-1: 4px; --spacing-md: 1rem;", "spacing:\n  '1': 4px\n  md: 1rem\n"),
            ("--radius-md: 6px; --border-radius-lg: 9px;", "rounded:\n  md: 6px\n  lg: 9px\n"),
            (
                "--font-sans: Inter, sans-serif; --font-weight-bold: 700;",
                "typography:\n  sans:\n    fontFamily: Inter, sans-serif\n  bold:\n    fontWeight: 700\n",
            ),
            // One token of the format has several of ours, in the order of the spec.
            (
                "--text-sm--line-height: 1.5; --text-sm: 14px; --text-sm-tracking: 0.01em;",
                "typography:\n  sm:\n    fontSize: 14px\n    lineHeight: 1.5\n    letterSpacing: 0.01em\n",
            ),
            (
                "--duration-fast: .1s; --ease-soft: cubic-bezier(0.2, 0, 0, 1);",
                "motion:\n  fast:\n    duration: 100ms\n  soft:\n    timingFunction: cubic-bezier(0.2, 0, 0, 1)\n",
            ),
            // Two tokens never share a place.
            ("--space-sm: 1px; --spacing-sm: 2px;", "spacing:\n  space-sm: 1px\n  sm: 2px\n"),
        ] {
            assert_eq!(yaml(&format!(":root {{ {css} }}")), (expected.to_owned(), vec![]));
        }
    }

    #[test]
    fn themes_are_groups_and_aliases_are_references() {
        let (yaml, notes) = yaml(
            ":root { --color-white: #fff; --color-page: var(--color-white); --color-ink: #111;
               --color-link: var(--color-ink); --color-light: #eee; --radius-a: var(--space-1); --space-1: 4px }
             [data-theme=\"dark\"] { --color-page: #000; --color-ink: #eee; --color-glow: #0ff }",
        );
        assert_eq!(
            yaml,
            "colors:
  white: '#fff'
  light:
    page: '{colors.white}'
    ink: '#111'
    link: '{colors.light.ink}'
    light: '#eee'
  dark:
    page: '#000'
    ink: '#eee'
    link: '{colors.dark.ink}'
    light: '#eee'
    glow: '#0ff'
rounded:
  a: 4px
spacing:
  '1': 4px
"
        );
        assert_eq!(notes, [""; 0]);
    }

    #[test]
    fn a_light_token_is_not_given_to_the_dark_theme() {
        let (yaml, notes) = yaml(
            ".light { --color-ink: red; --radius-a: 4px }
             :root { --color-page: var(--color-ink, black); --color-line: var(--color-ink) }
             .dark { --color-glow: #0ff }",
        );
        assert_eq!(
            yaml,
            "colors:
  light:
    ink: red
    page: '{colors.light.ink}'
  dark:
    page: black
    glow: '#0ff'
rounded:
  a: 4px
"
        );
        assert_eq!(
            notes,
            [
                "--color-line: in the prose only, because `var(--color-ink)` has no value in the dark theme",
                "--radius-a: only the light theme has it, and a DESIGN.md gives it to both",
            ]
        );
        // With no dark theme, the light one is all there is.
        let (yaml, notes) = super::tests::yaml(".light { --color-ink: red }");
        assert_eq!((yaml.as_str(), notes.len()), ("colors:\n  ink: red\n", 0));
    }

    #[test]
    fn a_long_chain_is_cut_where_the_format_stops() {
        let links = |count: usize| {
            let links = (0..count).map(|i| format!("--color-c{i}: var(--color-c{});", i + 1));
            let css: String = links.collect();
            written(&format!(":root {{ {css} --color-c{count}: red }}")).markdown
        };
        assert!(links(10).contains("c0: '{colors.c1}'"));
        let long = links(12);
        assert!(
            long.contains("c0: red\n  c1: red\n  c2: '{colors.c3}'"),
            "{long}"
        );
        assert_eq!(read(&long).unwrap().notes, []);
    }

    #[test]
    fn what_the_yaml_cannot_hold_is_in_the_prose() {
        let written = written(
            ":root { --shadow-card: 0 1px 2px #000; --screen-md: 768px; --z-top: 10;
               --text-hero-size: clamp(1rem, 5vw, 3rem); --radius-a: 4px; --color-lost: var(--gone);
               --color-ink: #111; /* body text */ --color-line: #eee; /* 87 uses */ }
             .dark { --radius-a: 8px }
             @media print { :root { --color-ink: #000 } }",
        );
        let (_, prose) = written.markdown.rsplit_once("---\n").unwrap();
        assert_eq!(
            prose,
            "
## Colors

- **ink**: body text

## Layout

- `--screen-md`: `768px`

## Elevation & Depth

- `--shadow-card`: `0 1px 2px #000`

## Other Tokens

- `--z-top`: `10`
- `--text-hero-size`: `clamp(1rem, 5vw, 3rem)`
- `--radius-a`: `4px`, and `8px` in the dark theme
- `--color-lost`: `var(--gone)`
"
        );
        let notes: Vec<_> = written
            .notes
            .iter()
            .map(|note| (note.path.as_str(), note.reason.as_str()))
            .collect();
        let kind = "in the prose only, because DESIGN.md has no place for this kind of token";
        assert_eq!(
            notes,
            [
                ("--color-ink", "its value under `@media print :root` has no place in a DESIGN.md"),
                ("--shadow-card", kind),
                ("--screen-md", kind),
                ("--z-top", kind),
                (
                    "--text-hero-size",
                    "in the prose only, because `clamp(1rem, 5vw, 3rem)` is not a px, rem or em length"
                ),
                (
                    "--radius-a",
                    "in the prose only, because only colors can differ between the themes"
                ),
                (
                    "--color-lost",
                    "in the prose only, because it points to a token that does not exist"
                ),
            ]
        );
    }

    #[test]
    fn rules_and_recipes_are_prose() {
        let rule = |polarity, text: &str, enforce| MergedRule {
            id: "a-rule".to_owned(),
            text: text.to_owned(),
            enforce,
            polarity,
            source_layer: RuleLayer::System,
        };
        let check = EnforceRule::RequirePattern {
            scope: None,
            pattern: "x".to_owned(),
        };
        let rules = [
            rule(RulePolarity::Dont, "Never go\nabove 600", Some(check)),
            rule(
                RulePolarity::Do,
                "Use `--color-ink`, --text-body-* and --color-ink-2",
                None,
            ),
            rule(RulePolarity::Do, " ", None),
        ];
        let recipe: ComponentSpec =
            serde_yaml_ng::from_str("{ name: button, title: Button, summary: One action. }")
                .unwrap();
        let written = write(&Source {
            name: "Acme",
            description: Some("# Not a\nheading"),
            tokens_css: ":root { --color-ink: #111; --text-body-size: 1rem }
                .dark { --color-ink: #eee }",
            rules: &rules.iter().collect::<Vec<_>>(),
            recipes: &[&recipe],
        });
        let (_, prose) = written.markdown.rsplit_once("---\n").unwrap();
        assert_eq!(
            prose,
            "
## Overview

\\# Not a heading

## Components

- **Button** (`button`): One action.

## Do's and Don'ts

### Do

- Use `{colors.ink}`, {typography.body} and --color-ink-2

### Don't

- Never go above 600
"
        );
        assert_eq!(written.notes.len(), 2, "{:?}", written.notes);
        let doc = read(&written.markdown).unwrap();
        assert_eq!(doc.description.as_deref(), Some("# Not a heading"));
        assert_eq!(
            doc.rules[0].1,
            "Use `--color-ink`, --text-body-* and --color-ink-2"
        );
    }

    #[test]
    fn an_empty_system_is_still_a_file() {
        let written = written("");
        assert_eq!(written.markdown, "---\nversion: alpha\nname: Acme\n---\n");
        assert_eq!(written.notes, []);
    }
}
