//! DESIGN.md to `tokens.css` and rules.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_yaml_ng::{Mapping, Value};

use super::values::{css_value, Wants};
use super::{clean_name, Note, Prop, Section, MAX_REFERENCES, STRUCTURAL, VERSION};
use crate::config::RulePolarity;
use crate::core::styleguide::is_safe_var_name;
use crate::core::token_index::one_line;

/// How deep the spec lets groups go.
const MAX_GROUPS: usize = 20;

/// What a DESIGN.md holds, in Loom's terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignDoc {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tokens_css: String,
    /// The Do's and Don'ts in order, with `{colors.primary}` written as the
    /// token `--color-primary`.
    pub rules: Vec<(RulePolarity, String)>,
    /// Names in `components`. A Loom recipe is HTML and CSS, so these are left
    /// for somebody to build.
    pub components: Vec<String>,
    /// Everything else that did not become a token or a rule.
    pub notes: Vec<Note>,
}

/// Why a file cannot be read at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub message: String,
    pub fix: String,
}

impl Rejection {
    fn new(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            fix: fix.into(),
        }
    }
}

/// Read a DESIGN.md. A value that Loom cannot use is left out with a note. A
/// file that breaks the format, or has no tokens, is rejected.
pub fn read(text: &str) -> Result<DesignDoc, Rejection> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (front, body_start) = front_matter(text)?;
    let front = front.map(|at| (at.start, text[at].to_owned()));
    let prose = Prose::read(&text[body_start..])?;

    let mut top = Mapping::new();
    let blocks = front.into_iter().chain(
        prose
            .yaml
            .iter()
            .map(|(start, yaml)| (body_start + start, yaml.clone())),
    );
    for (start, yaml) in blocks {
        for (key, value) in yaml_block(&text[..start], &yaml)? {
            let name = scalar(&key).unwrap_or_default();
            if top.insert(key, value).is_some() {
                return Err(Rejection::new(
                    format!("`{name}` is defined in more than one YAML block"),
                    format!(
                        "Merge the `{name}` blocks into one. A DESIGN.md defines each key once."
                    ),
                ));
            }
        }
    }

    let mut notes = Vec::new();
    let mut tokens = Tokens::default();
    let (mut name, mut description, mut components) = (None, None, Vec::new());
    for (key, value) in &top {
        let key = scalar(key).unwrap_or_default();
        if let Some(section) = Section::ALL.into_iter().find(|s| s.key() == key) {
            tokens.collect(section, value, &mut notes);
            continue;
        }
        match (key.as_str(), value) {
            ("name", Value::String(text)) => name = Some(one_line(text)),
            ("description", Value::String(text)) => description = Some(one_line(text)),
            ("version", version) => {
                let version = scalar(version).unwrap_or_default();
                if version != VERSION {
                    notes.push(Note::new(
                        "version",
                        format!("the file says `{version}`, and Loom reads version `{VERSION}`"),
                    ));
                }
            }
            ("omitted", _) => {}
            ("components", Value::Mapping(map)) => {
                components = map.keys().filter_map(scalar).collect();
            }
            _ => notes.push(Note::new(key, "not a DESIGN.md token section")),
        }
    }
    let Some(css) = tokens.render(&mut notes) else {
        let mut message = "this DESIGN.md has no design tokens that Loom can read".to_owned();
        let of_token = |note: &&Note| Section::ALL.iter().any(|s| note.path.starts_with(s.key()));
        if let Some(Note { path, reason }) = notes.iter().find(of_token) {
            let _ = write!(message, " (`{path}`: {reason})");
        }
        return Err(Rejection::new(
            message,
            "Add `colors`, `typography`, `rounded` or `spacing` as YAML front matter (https://github.com/google-labs-code/design.md), or run `loom init <slug>` and write tokens.css from the prose.",
        ));
    };
    let names = tokens.names();
    let mut rules = Vec::new();
    for (polarity, text) in prose.rules {
        let rule = (polarity, with_token_names(&text, &names));
        if !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    if prose.has_rules_section && rules.is_empty() {
        notes.push(Note::new(
            "Do's and Don'ts",
            "no rules found, because Loom reads them from a list",
        ));
    }
    let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
    Ok(DesignDoc {
        name: filled(name).or(filled(prose.title)),
        description: filled(description).or(filled(prose.overview)),
        tokens_css: css,
        rules,
        components,
        notes,
    })
}

/// The YAML between the `---` lines that may start the file, and where the
/// rest begins.
fn front_matter(text: &str) -> Result<(Option<Range<usize>>, usize), Rejection> {
    let mut at = 0;
    let mut start = None;
    for line in text.split_inclusive('\n') {
        let next = at + line.len();
        let fence = line.trim_end() == "---";
        match start {
            None if !fence => return Ok((None, 0)),
            None => start = Some(next),
            Some(start) if fence => return Ok((Some(start..at), next)),
            Some(_) => {}
        }
        at = next;
    }
    match start {
        None => Ok((None, 0)),
        Some(_) => Err(Rejection::new(
            "the YAML front matter never ends",
            "Add a line with only `---` after the YAML.",
        )),
    }
}

fn yaml_block(before: &str, yaml: &str) -> Result<Mapping, Rejection> {
    // Blank lines in front make the parser count lines as the file does.
    let yaml = "\n".repeat(before.matches('\n').count()) + yaml;
    match serde_yaml_ng::from_str(&yaml) {
        Ok(Value::Mapping(map)) => Ok(map),
        Ok(_) => Ok(Mapping::new()),
        Err(err) => Err(Rejection::new(
            format!("invalid YAML in the DESIGN.md: {err}"),
            "Fix the YAML at that line. Put a value in quotes when it holds `: ` or starts with `#`.",
        )),
    }
}

/// A YAML scalar as text. The spec reads `700` and `"700"` as the same value.
fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// What the markdown around the tokens says.
#[derive(Default)]
struct Prose {
    title: Option<String>,
    overview: Option<String>,
    /// The YAML blocks, each with the place of its first line.
    yaml: Vec<(usize, String)>,
    rules: Vec<(RulePolarity, String)>,
    has_rules_section: bool,
}

impl Prose {
    fn read(body: &str) -> Result<Self, Rejection> {
        let mut prose = Self::default();
        let mut headings = HashSet::new();
        let mut heading = String::new();
        let (mut in_overview, mut in_rules) = (false, false);
        let mut asked = None;
        // How many lists, items and quotes surround the event.
        let mut depth = 0usize;
        let mut yaml: Option<(usize, String)> = None;
        for (event, at) in Parser::new_ext(body, Options::empty()).into_offset_iter() {
            match event {
                Event::End(TagEnd::Item) if depth == 2 && in_rules => {
                    if let Some(text) = list_item(&body[at]) {
                        let polarity = asked.unwrap_or_else(|| polarity_of(&text));
                        prose.rules.push((polarity, text));
                    }
                    depth -= 1;
                }
                Event::Start(Tag::List(_) | Tag::Item | Tag::BlockQuote(_)) => depth += 1,
                Event::End(TagEnd::List(_) | TagEnd::Item | TagEnd::BlockQuote(_)) => depth -= 1,
                _ if depth > 0 => {}
                Event::Start(Tag::Heading { .. }) => heading.clear(),
                Event::Text(text) if yaml.is_none() => heading.push_str(&text),
                Event::Code(text) => heading.push_str(&text),
                Event::End(TagEnd::Heading(level)) => {
                    let title = one_line(&heading);
                    match level {
                        HeadingLevel::H1 => {
                            prose.title.get_or_insert(title);
                        }
                        HeadingLevel::H2 => {
                            let key = title.to_lowercase();
                            in_rules = is_rules_heading(&key);
                            in_overview = ["overview", "brand & style"].contains(&key.as_str());
                            prose.has_rules_section |= in_rules;
                            asked = None;
                            if !key.is_empty() && !headings.insert(key) {
                                return Err(Rejection::new(
                                    format!("the section `## {title}` appears twice"),
                                    "Merge the two sections. A DESIGN.md has each `##` heading once.",
                                ));
                            }
                        }
                        _ => asked = label(&title, false),
                    }
                }
                Event::Start(Tag::Paragraph) => heading.clear(),
                Event::End(TagEnd::Paragraph) => {
                    if in_rules {
                        asked = label(&heading, true).or(asked);
                    } else if in_overview && prose.overview.is_none() {
                        prose.overview = Some(one_line(&body[at]));
                    }
                }
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                    let language = info.split_whitespace().next();
                    let tokens = matches!(language, Some("yaml" | "yml"));
                    yaml = tokens.then(|| (at.end, String::new()));
                }
                Event::Text(line) => {
                    if let Some((start, block)) = &mut yaml {
                        *start = at.start.min(*start);
                        block.push_str(&line);
                    }
                }
                Event::End(TagEnd::CodeBlock) => prose.yaml.extend(yaml.take()),
                _ => {}
            }
        }
        Ok(prose)
    }
}

fn is_rules_heading(title: &str) -> bool {
    static_regex!(r"\bdo['’]?s?\s*(?:and|&|/)\s*don['’]?t['’]?s?\b").is_match(title)
}

/// The side that a heading or a line above a list names. A whole paragraph has
/// to be the label, so that a sentence that starts with "Do" is not one.
fn label(text: &str, whole: bool) -> Option<RulePolarity> {
    let text = text.trim_matches(|c: char| !c.is_alphanumeric());
    // The first alternative that matches wins, so "do not" comes before "do".
    let found = static_regex!(r"(?i)^(?:do not|don['’]?t['’]?s?|avoid|never|(do['’]?s?))\b")
        .captures(text)?;
    if whole && found[0].len() != text.len() {
        return None;
    }
    Some(match found.get(1) {
        Some(_) => RulePolarity::Do,
        None => RulePolarity::Dont,
    })
}

/// A rule in a list with no label above it says which side it is on.
fn polarity_of(rule: &str) -> RulePolarity {
    let text = rule.trim_start_matches(|c: char| !c.is_alphanumeric());
    if static_regex!(r"(?i)^(?:do not|don['’]?t|never|avoid|no)\b").is_match(text) {
        RulePolarity::Dont
    } else {
        RulePolarity::Do
    }
}

/// The markdown of a list item on one line, without its bullet.
fn list_item(source: &str) -> Option<String> {
    let text = static_regex!(r"^\s*(?:[-*+]|[0-9]{1,9}[.)])(?:\s+|$)").replace(source, "");
    Some(one_line(&text)).filter(|text| text.contains(char::is_alphanumeric))
}

fn with_token_names(text: &str, names: &HashMap<String, String>) -> String {
    static_regex!(r"\{([A-Za-z0-9_.-]+)\}")
        .replace_all(text, |found: &regex::Captures| {
            names.get(&found[1]).unwrap_or(&found[0].to_owned()).clone()
        })
        .into_owned()
}

/// One value in the file, and the custom property it becomes.
struct Leaf {
    section: Section,
    /// Where it is in the file, such as `colors.dark.surface`.
    path: String,
    /// The path of the token that holds it, when that has several values.
    token: Option<(String, String)>,
    name: String,
    wants: Wants,
    dark: bool,
    text: String,
}

#[derive(Default)]
struct Tokens {
    leaves: Vec<Leaf>,
    by_path: HashMap<String, usize>,
    /// Who declares each name in the light and in the dark block.
    owners: HashMap<(bool, String), usize>,
}

impl Tokens {
    fn collect(&mut self, section: Section, value: &Value, notes: &mut Vec<Note>) {
        self.walk(section, &mut Vec::new(), value, notes);
    }

    fn walk(
        &mut self,
        section: Section,
        keys: &mut Vec<String>,
        value: &Value,
        notes: &mut Vec<Note>,
    ) {
        let path = path_of(section, keys);
        let Value::Mapping(map) = value else {
            let expected = match (section.shape(), scalar(value)) {
                (Err(wants), Some(text)) if !keys.is_empty() => {
                    return self.add(section, keys, None, wants, text, notes);
                }
                (Err(wants), _) => wants.expected().to_owned(),
                (Ok(props), _) => {
                    let props: Vec<&str> = props.iter().map(|prop| prop.key).collect();
                    format!("a map with {}", props.join(", "))
                }
            };
            return notes.push(Note::new(path, format!("expected {expected}")));
        };
        if keys.len() > MAX_GROUPS {
            return notes.push(Note::new(
                path,
                format!("more than {MAX_GROUPS} groups deep"),
            ));
        }
        let token = section
            .shape()
            .ok()
            .filter(|_| !keys.is_empty() && map.values().any(|value| !value.is_mapping()));
        for (key, value) in map {
            let Some(key) = scalar(key) else {
                notes.push(Note::new(path.clone(), "a key that is not text"));
                continue;
            };
            let Some(props) = token else {
                keys.push(key);
                self.walk(section, keys, value, notes);
                keys.pop();
                continue;
            };
            let at = format!("{path}.{key}");
            match (props.iter().find(|prop| prop.key == key), scalar(value)) {
                (Some(prop), Some(text)) => {
                    self.add(section, keys, Some(prop), prop.wants, text, notes);
                }
                (Some(prop), None) => {
                    notes.push(Note::new(at, format!("expected {}", prop.wants.expected())));
                }
                (None, _) => {
                    let kind = section.key();
                    notes.push(Note::new(at, format!("not a DESIGN.md {kind} property")));
                }
            }
        }
    }

    fn add(
        &mut self,
        section: Section,
        keys: &[String],
        prop: Option<&Prop>,
        wants: Wants,
        text: String,
        notes: &mut Vec<Note>,
    ) {
        let token_path = path_of(section, keys);
        let path = prop.map_or_else(
            || token_path.clone(),
            |prop| format!("{token_path}.{}", prop.key),
        );
        // The spec groups the colors of a theme under `light` and `dark`.
        let theme = match keys {
            [theme, _, ..] if section == Section::Colors => Some(theme.as_str()),
            _ => None,
        };
        let dark = theme == Some("dark");
        let named = &keys[usize::from(matches!(theme, Some("light" | "dark")))..];
        let joined = named.join("-");
        let clean = clean_name(&joined);
        let stem = format!("--{}-{clean}", section.prefix());
        let name = prop.map_or_else(|| stem.clone(), |prop| format!("{stem}-{}", prop.suffix));
        if clean.is_empty() || !is_safe_var_name(&name) {
            return notes.push(Note::new(path, "its name cannot be a CSS name"));
        }
        if let Some(&owner) = self.owners.get(&(dark, name.clone())) {
            let taken = &self.leaves[owner].path;
            return notes.push(Note::new(
                path,
                format!("`{taken}` already has the name `{name}`"),
            ));
        }
        if clean != joined.replace('.', "-") {
            notes.push(Note::new(path.clone(), format!("renamed to `{name}`")));
        }
        let index = self.leaves.len();
        self.owners.insert((dark, name.clone()), index);
        self.by_path.insert(path.clone(), index);
        self.leaves.push(Leaf {
            section,
            path,
            token: prop.map(|_| (token_path, format!("{stem}-*"))),
            name,
            wants,
            dark,
            text,
        });
    }

    /// What each path in the file is called in CSS, for the prose. That can also
    /// name a color without its theme, as in `{colors.primary}`.
    fn names(&self) -> HashMap<String, String> {
        let mut names = HashMap::new();
        for leaf in &self.leaves {
            names.insert(leaf.path.clone(), leaf.name.clone());
            names.extend(leaf.token.clone());
        }
        for leaf in &self.leaves {
            for theme in ["colors.light.", "colors.dark."] {
                if let Some(key) = leaf.path.strip_prefix(theme) {
                    let plain = names.entry(format!("colors.{key}"));
                    plain.or_insert_with(|| leaf.name.clone());
                }
            }
        }
        names
    }

    /// The value of a leaf after following its references.
    fn literal(&self, leaf: &Leaf) -> Result<String, String> {
        let mut at = leaf;
        for _ in 0..=MAX_REFERENCES {
            let Some(path) = reference(&at.text) else {
                return css_value(leaf.wants, &at.text).ok_or_else(|| {
                    format!("expected {}, not `{}`", leaf.wants.expected(), at.text)
                });
            };
            at = self
                .by_path
                .get(path)
                .map(|&index| &self.leaves[index])
                .ok_or_else(|| format!("`{{{path}}}` does not point to a value"))?;
        }
        Err(format!(
            "its references go in a circle, or through more than {MAX_REFERENCES} tokens"
        ))
    }

    /// The token that a leaf can point to in CSS. A custom property follows the
    /// theme, and a reference in the file does not, so the two have to mean the
    /// same value wherever the leaf applies.
    fn alias(&self, leaf: &Leaf) -> Option<&Leaf> {
        let target = *self.by_path.get(reference(&leaf.text)?)?;
        let found = &self.leaves[target];
        let owner = |dark: bool, name: &str| {
            let own = self.owners.get(&(dark, name.to_owned()));
            own.or_else(|| self.owners.get(&(false, name.to_owned())))
        };
        let overridden = self.owners.contains_key(&(true, leaf.name.clone()));
        let light = leaf.dark || owner(false, &found.name) == Some(&target);
        let dark = (!leaf.dark && overridden) || owner(true, &found.name) == Some(&target);
        (leaf.section.keeps_aliases() && leaf.section == found.section && light && dark)
            .then_some(found)
    }

    /// The `tokens.css`, or `None` when no token has a value.
    fn render(&self, notes: &mut Vec<Note>) -> Option<String> {
        let mut light = String::new();
        let mut dark = String::new();
        let mut section = None;
        let (mut has_zero, mut has_transparent) = (false, false);
        for leaf in &self.leaves {
            let literal = match self.literal(leaf) {
                Ok(literal) => literal,
                Err(reason) => {
                    notes.push(Note::new(leaf.path.clone(), reason));
                    continue;
                }
            };
            if !leaf.dark {
                has_zero |= leaf.section == Section::Spacing && literal == "0px";
                has_transparent |= literal.eq_ignore_ascii_case("transparent");
            }
            let value = self
                .alias(leaf)
                .map_or(literal, |target| format!("var({})", target.name));
            let block = if leaf.dark { &mut dark } else { &mut light };
            if !leaf.dark && section.replace(leaf.section) != Some(leaf.section) {
                let gap = if block.is_empty() { "" } else { "\n" };
                let _ = writeln!(block, "{gap}  /* {} */", leaf.section.key());
            }
            let _ = writeln!(block, "  {}: {value};", leaf.name);
        }
        if light.is_empty() && dark.is_empty() {
            return None;
        }
        // The strict gate takes a zero or a transparent only from a token.
        let structural = [
            (has_zero, "--spacing-0", "0px"),
            (has_transparent, "--color-transparent", "transparent"),
        ]
        .into_iter()
        .filter(|(found, name, _)| !found && !self.owners.contains_key(&(false, (*name).into())));
        for (i, (_, name, value)) in structural.enumerate() {
            let heading = if i == 0 { "\n  /* structural */\n" } else { "" };
            let _ = writeln!(light, "{heading}  {name}: {value}; /* {STRUCTURAL} */");
        }

        let mut css = format!(
            "/* tokens.css — imported from a DESIGN.md by loom.\n   This file holds the values from now on. */\n:root {{\n{light}}}\n"
        );
        if !dark.is_empty() {
            let _ = write!(css, "\n[data-theme=\"dark\"] {{\n{dark}}}\n");
        }
        Some(css)
    }
}

fn path_of(section: Section, keys: &[String]) -> String {
    std::iter::once(section.key())
        .chain(keys.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(".")
}

/// The path in a value that is one `{path.to.token}`.
fn reference(text: &str) -> Option<&str> {
    text.trim()
        .strip_prefix('{')?
        .strip_suffix('}')
        .filter(|path| !path.contains(['{', '}']))
        .map(str::trim)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The declarations that some YAML becomes, with `dark` in front of those
    /// in the dark theme. The zeros that Loom adds are left out.
    fn tokens(yaml: &str) -> (Vec<String>, Vec<String>) {
        let doc = read(&format!("---\n{yaml}\n---\n")).unwrap();
        let css = crate::core::tokens::parse_tokens_css(&doc.tokens_css);
        let own = css
            .all_tokens()
            .filter(|token| token.comment.as_deref() != Some(STRUCTURAL))
            .map(|token| {
                let theme = match token.theme {
                    crate::core::tokens::TokenTheme::Light => "",
                    crate::core::tokens::TokenTheme::Dark => "dark ",
                };
                format!("{theme}{}: {}", token.name, token.value)
            });
        let notes = doc.notes.iter();
        (
            own.collect(),
            notes
                .map(|note| format!("{}: {}", note.path, note.reason))
                .collect(),
        )
    }

    #[test]
    fn tokens_are_named_after_their_path() {
        for (yaml, css) in [
            ("colors: { primary: '#0a0', on-primary: white }", vec!["--color-primary: #0a0", "--color-on-primary: white"]),
            ("colors: { surface: { card: { hover: '#eee' } } }", vec!["--color-surface-card-hover: #eee"]),
            ("colors: { surface.card: '#eee' }", vec!["--color-surface-card: #eee"]),
            ("rounded: { DEFAULT: 0.25rem, none: 0 }", vec!["--radius-DEFAULT: 0.25rem", "--radius-none: 0px"]),
            ("spacing: { 1: 4px, 2xl: 3rem, columns: 12, inset: 8px 16px }", vec!["--spacing-1: 4px", "--spacing-2xl: 3rem", "--spacing-columns: 12", "--spacing-inset: 8px 16px"]),
            (
                "typography: { body: { fontFamily: Public Sans, fontSize: 16px, fontWeight: '400', lineHeight: 1.60, letterSpacing: 0, fontFeature: tnum } }",
                vec![
                    "--text-body-family: \"Public Sans\"",
                    "--text-body-size: 16px",
                    "--text-body-weight: 400",
                    "--text-body-line-height: 1.6",
                    "--text-body-letter-spacing: 0px",
                    "--text-body-feature: \"tnum\"",
                ],
            ),
            ("typography: { display: { lg: { fontSize: 48px } } }", vec!["--text-display-lg-size: 48px"]),
            ("motion: { fast: { duration: 100ms, timingFunction: ease-out } }", vec!["--motion-fast-duration: 100ms", "--motion-fast-easing: ease-out"]),
        ] {
            assert_eq!(tokens(yaml), (css.iter().map(|css| (*css).to_owned()).collect(), vec![]), "{yaml}");
        }
    }

    #[test]
    fn light_and_dark_groups_are_themes() {
        let (css, notes) = tokens(
            "colors: { brand: '#00f', light: { ink: '#111', link: '{colors.brand}' }, dark: { ink: '#eee', link: '{colors.dark.ink}' } }",
        );
        assert_eq!(
            css,
            [
                "--color-brand: #00f",
                "--color-ink: #111",
                "--color-link: var(--color-brand)",
                "dark --color-ink: #eee",
                "dark --color-link: var(--color-ink)",
            ]
        );
        assert_eq!(notes, [""; 0]);
        // A color can also have one of these names, and only colors have themes.
        let (css, _) =
            tokens("colors: { light: '#fff', dark: '#000' }\nspacing: { dark: { sm: 4px } }");
        assert_eq!(
            css,
            [
                "--color-light: #fff",
                "--color-dark: #000",
                "--spacing-dark-sm: 4px"
            ]
        );
    }

    #[test]
    fn a_reference_stays_one_only_where_css_reads_it_the_same() {
        for (yaml, value) in [
            (
                "colors: { a: '{colors.b}', b: red }",
                "--color-a: var(--color-b)",
            ),
            (
                "rounded: { a: '{rounded.b}', b: 4px }",
                "--radius-a: var(--radius-b)",
            ),
            // The type and the motion of the format cannot point anywhere.
            (
                "typography: { a: { fontSize: '{spacing.b}' } }\nspacing: { b: 4px }",
                "--text-a-size: 4px",
            ),
            (
                "rounded: { a: '{spacing.b}' }\nspacing: { b: 4px }",
                "--radius-a: 4px",
            ),
            // The dark theme changes `--color-b`, and `colors.a` stays red.
            (
                "colors: { a: '{colors.light.b}', light: { b: red }, dark: { b: blue } }",
                "--color-a: red",
            ),
            (
                "colors: { a: '{colors.dark.b}', light: { b: red }, dark: { b: blue } }",
                "--color-a: blue",
            ),
        ] {
            assert_eq!(tokens(yaml).0[0], value, "{yaml}");
        }
        let chain = |links: usize| {
            let links = (0..links).map(|i| format!("c{i}: '{{colors.c{}}}'", i + 1));
            links.collect::<Vec<_>>().join(", ")
        };
        let (css, notes) = tokens(&format!("colors: {{ {}, c10: red }}", chain(10)));
        assert_eq!((css.len(), notes.len()), (11, 0));
        let (css, notes) = tokens(&format!("colors: {{ {}, c11: red }}", chain(11)));
        assert_eq!((css.len(), notes.len()), (11, 1));
    }

    #[test]
    fn what_does_not_fit_is_noted_and_the_rest_is_kept() {
        for (yaml, note) in [
            ("colors: { a: 12px }", "colors.a: expected a CSS color, not `12px`"),
            ("colors: { a: [red] }", "colors.a: expected a CSS color"),
            ("colors: { a: ~ }", "colors.a: expected a CSS color"),
            ("colors: red", "colors: expected a CSS color"),
            ("colors: { a: 'red; } * { color: red' }", "colors.a: expected a CSS color, not `red; } * { color: red`"),
            ("colors: { a: '{colors.gone}' }", "colors.a: `{colors.gone}` does not point to a value"),
            ("colors: { a: '{spacing}' }", "colors.a: `{spacing}` does not point to a value"),
            ("colors: { a: '{colors.a}' }", "colors.a: its references go in a circle, or through more than 10 tokens"),
            ("colors: { a: '{spacing.ok}' }", "colors.a: expected a CSS color, not `4px`"),
            ("colors: { a b: red, a-b: blue }", "colors.a b: renamed to `--color-a-b`; colors.a-b: `colors.a b` already has the name `--color-a-b`"),
            ("colors: { a: { b: red }, a.b: blue }", "colors.a.b: `colors.a.b` already has the name `--color-a-b`"),
            ("colors: { '--': red }", "colors.--: its name cannot be a CSS name"),
            ("typography: { a: { fontSize: 4px, textTransform: uppercase } }", "typography.a.textTransform: not a DESIGN.md typography property"),
            ("typography: { a: { fontSize: { sm: 4px }, fontWeight: 400 } }", "typography.a.fontSize: expected a px, rem or em length"),
            ("typography: Inter", "typography: expected a map with fontFamily, fontSize, fontWeight, lineHeight, letterSpacing, fontFeature, fontVariation"),
            ("license: MIT", "license: not a DESIGN.md token section"),
            ("version: '1.0'", "version: the file says `1.0`, and Loom reads version `alpha`"),
        ] {
            let ok = if yaml.contains("spacing") || !yaml.contains("colors: {") {
                format!("{yaml}\nspacing: {{ ok: 4px }}")
            } else {
                format!("{yaml}\nspacing: {{ ok: 4px }}\nversion: alpha\nomitted: [motion]")
            };
            let (css, notes) = tokens(&ok);
            assert_eq!(notes.join("; "), note, "{yaml}");
            assert_eq!(css.iter().filter(|css| *css == "--spacing-ok: 4px").count(), 1);
        }
        let deep = |groups: usize| {
            let (open, close) = ("{ a: ".repeat(groups), " }".repeat(groups));
            tokens(&format!("spacing: {{ ok: 4px }}\ncolors: {open}red{close}"))
        };
        assert_eq!(deep(MAX_GROUPS).1, [""; 0]);
        assert_eq!(deep(MAX_GROUPS + 5).0, ["--spacing-ok: 4px"]);
    }

    #[test]
    fn zero_and_transparent_are_always_there_once() {
        let css = |yaml: &str| read(&format!("---\n{yaml}\n---")).unwrap().tokens_css;
        let added = css("colors: { ink: '#000' }");
        assert!(
            added.contains("--spacing-0: 0px;")
                && added.contains("--color-transparent: transparent;")
        );
        let own = css("colors: { clear: transparent }\nspacing: { none: 0 }");
        assert!(!own.contains("--spacing-0") && !own.contains("--color-transparent"));
        // A token that has the name keeps its value.
        let taken = css("spacing: { 0: 4px }");
        assert_eq!(taken.matches("--spacing-0:").count(), 1, "{taken}");
    }

    #[test]
    fn yaml_blocks_and_front_matter_are_one_document() {
        let doc = read(concat!(
            "\u{feff}---\r\nname: Heritage\r\ncolors:\r\n  ink: '#111'\r\n---\r\n",
            "# Title\r\n\r\n## Overview\r\n\r\nBold and\r\ncalm.\r\n\r\nMore.\r\n\r\n",
            "## Layout\r\n\r\n```yaml\r\nspacing:\r\n  sm: 4px\r\n```\r\n\r\n",
            "```css\r\nrounded: 1px\r\n```\r\n\r\n- item\r\n\r\n  ```yaml\r\n  rounded: { a: 1px }\r\n  ```\r\n",
        ))
        .unwrap();
        assert_eq!(doc.name.as_deref(), Some("Heritage"));
        assert_eq!(doc.description.as_deref(), Some("Bold and calm."));
        assert!(doc.tokens_css.contains("--color-ink: #111;"));
        assert!(doc.tokens_css.contains("--spacing-sm: 4px;"));
        assert!(!doc.tokens_css.contains("--radius"), "{}", doc.tokens_css);

        let doc = read(
            "# Only prose\n\n  ```yml\n  colors:\n    ink: red\n  spacing: { a: 1px }\n  ```\n",
        )
        .unwrap();
        assert!(doc.tokens_css.contains("--spacing-a: 1px;"));
        assert_eq!(doc.name.as_deref(), Some("Only prose"));
    }

    #[test]
    fn a_file_that_breaks_the_format_is_rejected() {
        for (text, message) in [
            ("", "this DESIGN.md has no design tokens that Loom can read"),
            ("# Prose\n\n---\n\nMore", "this DESIGN.md has no design tokens that Loom can read"),
            ("---\ncolors: {}\n---", "this DESIGN.md has no design tokens that Loom can read"),
            ("---\ncolors: { a: red }\n", "the YAML front matter never ends"),
            // Tokens that are there and cannot be used are no better than none.
            (
                "---\ncolors: { a: '{colors.a}' }\nrounded: { b: 50% }\n---",
                "this DESIGN.md has no design tokens that Loom can read (`colors.a`: its references go in a circle, or through more than 10 tokens)",
            ),
            (
                "---\nname: A\ndescription: calm: quiet\n---\n",
                "invalid YAML in the DESIGN.md: mapping values are not allowed in this context at line 3 column 18",
            ),
            (
                "---\ncolors: { a: red }\n---\n\n```yaml\ncolors: { b: red }\n```\n",
                "`colors` is defined in more than one YAML block",
            ),
            (
                "---\ncolors: { a: red }\n---\n## Colors\n\n## colors ##\n",
                "the section `## colors` appears twice",
            ),
        ] {
            let rejection = read(text).unwrap_err();
            assert_eq!(rejection.message, message);
            assert!(!rejection.fix.is_empty());
        }
    }

    fn rules(markdown: &str) -> Vec<(RulePolarity, String)> {
        let front = "---\ncolors: { primary: red, light: { ink: '#111' } }\ntypography: { body: { fontSize: 16px } }\n---\n";
        read(&format!("{front}{markdown}")).unwrap().rules
    }

    #[test]
    fn rules_come_from_the_dos_and_donts() {
        use RulePolarity::{Do, Dont};
        for (markdown, expected) in [
            (
                "## Do's and Don'ts\n\n### Do\n\n- Use *one* accent\n  per view.\n* Keep `{colors.primary}` rare.\n\n### Don't\n\n1. Add shadows.\n",
                vec![
                    (Do, "Use *one* accent per view."),
                    (Do, "Keep `--color-primary` rare."),
                    (Dont, "Add shadows."),
                ],
            ),
            // With no label, the words of the rule decide.
            (
                "## 7. Do’s & Don’ts\n- Do use space\n- Don’t crowd\n- **Never** shout\n- Notice the grid\n- Avoid red\n",
                vec![
                    (Do, "Do use space"),
                    (Dont, "Don’t crowd"),
                    (Dont, "**Never** shout"),
                    (Do, "Notice the grid"),
                    (Dont, "Avoid red"),
                ],
            ),
            (
                "## Dos and Don'ts\n\n**Do:**\n\n- One\n\n**Don't:**\n\n- Two\n\nDo not forget the last list, which is on the same side.\n\n- Three\n\n## Other\n\n- Not a rule\n",
                vec![(Do, "One"), (Dont, "Two"), (Dont, "Three")],
            ),
            (
                "## Do's and Don'ts\n\n### Do not\n\n- One\n\n**Do not:**\n\n- Two\n\n**Do**\n\n- Three\n",
                vec![(Dont, "One"), (Dont, "Two"), (Do, "Three")],
            ),
            // The same words on the same side are one rule.
            (
                "## Do's and Don'ts\n### Do\n- One\n- One\n### Don't\n- One\n",
                vec![(Do, "One"), (Dont, "One")],
            ),
            // A list in a rule is part of it, and a rule has words.
            (
                "## Do's and Don'ts\n- Pair:\n  - a\n  - b\n- ***\n-\n",
                vec![(Do, "Pair: - a - b")],
            ),
            (
                "## Do's and Don'ts\n- Set {typography.body} with {typography.body.fontSize}, {colors.ink}, {colors.light.ink} and {colors.gone}\n",
                vec![(Do, "Set --text-body-* with --text-body-size, --color-ink, --color-ink and {colors.gone}")],
            ),
            ("## Colors\n- Do use red\n", vec![]),
        ] {
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(polarity, text)| (polarity, text.to_owned()))
                .collect();
            assert_eq!(rules(markdown), expected, "{markdown}");
        }
        let doc = read("---\ncolors: { a: red }\n---\n## Do's and Don'ts\n\nBe calm.\n").unwrap();
        assert_eq!(doc.notes.len(), 1, "{:?}", doc.notes);
    }

    #[test]
    fn components_are_named() {
        let doc = read("---\ncolors: { a: red }\ncomponents: { button: { backgroundColor: red }, card: {} }\n---").unwrap();
        assert_eq!(doc.components, ["button", "card"]);
        assert_eq!(doc.notes, []);
    }
}
