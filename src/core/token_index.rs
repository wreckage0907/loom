//! A short index of a `tokens.css`: which tokens exist, sorted by role, and
//! what one group of them holds.
//!
//! An agent reads the names first and fetches values only for the groups that
//! its task needs, so the index has to be small and still name every token.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Serialize, Serializer};
use serde_json::{json, Value};

use super::styleguide::palette::{family, is_color};
use super::styleguide::scales::{classify, resolved, Kind};
use super::tokens::{
    token_doc_to_json, walk_tokens_css, CssToken, TokenDocument, TokenStep, TokenTheme,
};

/// The color roles that lead the index, as the guide names them.
const COLOR_ROLES: [&str; 7] = [
    "surface", "text", "border", "brand", "accent", "neutral", "status",
];

/// The groups after the colors, in the guide's order.
const SCALES: [&str; 7] = [
    "typography",
    "spacing",
    "radius",
    "shadows",
    "breakpoints",
    "motion",
    "other",
];

/// A color family smaller than this joins `color-other`, unless it is a role.
/// Otherwise a system with one color per component gets a group per component.
const MIN_FAMILY: usize = 5;

/// How many parts of a name can vary in one pattern. The rest of a longer name
/// stays in one piece, so that a name made of dashes costs nothing.
const MAX_PARTS: usize = 8;

/// Tokens with one role, such as `color-surface` or `spacing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenGroup<'a> {
    pub id: String,
    pub names: Vec<&'a str>,
}

/// The values of one group. A name is in `light` once and in `dark` only when
/// the dark theme changes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GroupValues<'a> {
    pub group: &'a str,
    #[serde(serialize_with = "in_order")]
    pub light: Vec<(&'a str, &'a str)>,
    #[serde(serialize_with = "in_order")]
    pub dark: Vec<(&'a str, &'a str)>,
    /// Values that hold only under a condition or a class of their own, such as
    /// `@media (min-width: 900px) :root` or `.theme-ocean`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scoped: Vec<ScopedValues<'a>>,
    /// The comments beside the tokens.
    #[serde(serialize_with = "in_order", skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<(&'a str, &'a str)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScopedValues<'a> {
    pub scope: &'a str,
    #[serde(serialize_with = "in_order")]
    pub values: Vec<(&'a str, &'a str)>,
}

/// What a file says about one token.
pub(super) struct TokenValues<'a> {
    pub light: Option<&'a str>,
    /// Set only when the dark theme changes the value.
    pub dark: Option<&'a str>,
    /// Whether the file has a dark theme, and this token no value in it.
    pub light_only: bool,
    /// Where the token has other values, as in [`ScopedValues`].
    pub scopes: Vec<&'a str>,
    pub comment: Option<&'a str>,
}

/// A JSON object in the order of the file, so that a scale reads as a scale.
fn in_order<S: Serializer>(pairs: &[(&str, &str)], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_map(pairs.iter().copied())
}

/// Declarations by name. The last one wins, as in CSS.
type Declared = BTreeMap<String, CssToken>;

/// Where a rule applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The whole page, in any theme or in one.
    Page(Option<TokenTheme>),
    /// Part of the page, or only under some condition.
    Scoped,
}

/// A parsed `tokens.css`.
pub struct TokenIndex {
    doc: TokenDocument,
    any: Declared,
    light: Declared,
    dark: Declared,
    scoped: Vec<(String, Declared)>,
    /// The rules that do more than declare tokens for the page in a theme.
    conditional: Vec<String>,
}

impl TokenIndex {
    pub fn new(tokens_css: &str) -> Self {
        let (mut any, mut light, mut dark) = (Declared::new(), Declared::new(), Declared::new());
        let mut scoped: Vec<(String, Declared)> = Vec::new();
        let mut conditional: Vec<String> = Vec::new();
        let mut around: Vec<String> = Vec::new();
        let doc = walk_tokens_css(tokens_css, &mut |step| match step {
            TokenStep::Enter(prelude) => around.push(one_line(prelude)),
            TokenStep::Leave => {
                around.pop();
            }
            TokenStep::Rule(_, []) => {}
            TokenStep::Rule(selector, tokens) => {
                let (reach, is_plain) = reach(&around, selector);
                if !is_plain {
                    let rule = around.iter().cloned().chain([one_line(selector)]);
                    let rule = rule.collect::<Vec<_>>().join(" ");
                    if !conditional.contains(&rule) {
                        conditional.push(rule);
                    }
                }
                let target = match reach {
                    Reach::Page(None) => &mut any,
                    Reach::Page(Some(TokenTheme::Light)) => &mut light,
                    Reach::Page(Some(TokenTheme::Dark)) => &mut dark,
                    Reach::Scoped => {
                        let mut scope = around.clone();
                        scope.push(one_line(selector));
                        let scope = scope.join(" ");
                        let at = scoped
                            .iter()
                            .position(|(known, _)| *known == scope)
                            .unwrap_or_else(|| {
                                scoped.push((scope, Declared::new()));
                                scoped.len() - 1
                            });
                        &mut scoped[at].1
                    }
                };
                target.extend(tokens.iter().map(|t| (t.name.clone(), t.clone())));
            }
        });
        Self {
            doc,
            any,
            light,
            dark,
            scoped,
            conditional,
        }
    }

    /// The page-wide values in the light theme, and those that the dark theme
    /// declares or that differ in it.
    pub fn themes(&self) -> [BTreeMap<String, String>; 2] {
        self.page_rules().map(|rules| {
            rules
                .into_iter()
                .map(|(name, token)| (name.to_owned(), token.value.clone()))
                .collect()
        })
    }

    fn page_rules(&self) -> [BTreeMap<&str, &CssToken>; 2] {
        let [light, mut dark] = [&self.light, &self.dark].map(|specific| {
            self.any
                .iter()
                .chain(specific)
                .map(|(name, token)| (name.as_str(), token))
                .collect::<BTreeMap<_, _>>()
        });
        dark.retain(|name, _| self.dark.contains_key(*name) || self.light.contains_key(*name));
        [light, dark]
    }

    /// The current page-wide declarations, in first-name-occurrence order, with CSS notes.
    /// Scoped values remain in the original CSS and the grouped context.
    fn page_document(&self) -> TokenDocument {
        let [light, dark] = self.page_rules();
        let ordered = |mut rules: BTreeMap<&str, &CssToken>, theme| {
            let (first, rest) = match theme {
                TokenTheme::Light => (&self.doc.light, &self.doc.dark),
                TokenTheme::Dark => (&self.doc.dark, &self.doc.light),
            };
            first
                .iter()
                .chain(rest)
                .filter_map(|decl| {
                    rules.remove(decl.name.as_str()).map(|token| CssToken {
                        theme,
                        ..token.clone()
                    })
                })
                .collect()
        };
        TokenDocument {
            light: ordered(light, TokenTheme::Light),
            dark: ordered(dark, TokenTheme::Dark),
            header_comment: self.doc.header_comment.clone(),
        }
    }

    /// Full context reads values from CSS. A harvest also records observations:
    /// a count describes that particular name and value, not its replacement.
    pub fn context_tokens(&self, mirror: Option<Value>) -> Value {
        let doc = self.page_document();
        let Some(mut harvest) =
            mirror.filter(|value| value["colors"].is_array() && value["meta"].is_object())
        else {
            return token_doc_to_json(&doc);
        };
        retain_observed(&mut harvest, &self.any, &self.light);
        if let Some(theme) = harvest.get_mut("dark") {
            retain_observed(theme, &self.any, &self.dark);
        }
        harvest["lightMap"] = json!(doc.light_map());
        harvest["darkMap"] = json!(doc.dark_map());
        harvest
    }

    /// What a file with only a light and a dark theme cannot say: the rules that
    /// hold under some other condition, and the tokens that the dark theme lacks.
    pub fn beyond_themes(&self) -> Vec<String> {
        let light_only = self.light.keys().filter(|name| self.is_light_only(name));
        let light_only = light_only.map(|name| format!("`{name}` in the light theme only"));
        let conditional = self.conditional.iter().map(|rule| format!("`{rule}`"));
        conditional.chain(light_only).collect()
    }

    /// Whether the file has a dark theme, and this token no value in it.
    fn is_light_only(&self, name: &str) -> bool {
        self.light.contains_key(name)
            && !self.dark.is_empty()
            && !self.any.contains_key(name)
            && !self.dark.contains_key(name)
    }

    /// Every token once, in exactly one group. Groups are never empty.
    pub fn groups(&self) -> Vec<TokenGroup<'_>> {
        let roles: Vec<(&str, String)> = resolved(&self.doc)
            .into_iter()
            .map(|(name, value)| (name, role(name, value)))
            .collect();
        let mut sizes: HashMap<&str, usize> = HashMap::new();
        for (_, role) in &roles {
            *sizes.entry(role).or_default() += 1;
        }
        let mut order: Vec<String> = COLOR_ROLES.iter().map(|role| color(role)).collect();
        let fixed = order.len();
        let mut names: HashMap<&str, Vec<&str>> = HashMap::new();
        let other = color("other");
        for (name, role) in &roles {
            let small = role.starts_with("color-")
                && !order[..fixed].contains(role)
                && sizes
                    .get(role.as_str())
                    .is_none_or(|size| *size < MIN_FAMILY);
            let role = if small { &other } else { role };
            if !order.contains(role) && *role != other && !SCALES.contains(&role.as_str()) {
                order.push(role.clone());
            }
            names.entry(role).or_default().push(name);
        }
        order.push(other.clone());
        order.extend(SCALES.map(str::to_owned));
        order
            .into_iter()
            .filter_map(|id| {
                let names = names.remove(id.as_str())?;
                Some(TokenGroup { id, names })
            })
            .collect()
    }

    /// The page-wide value in the light theme, and in the dark one if that
    /// changes it. A system can also be dark first and override the light theme.
    fn themed(&self, name: &str) -> (Option<&CssToken>, Option<&CssToken>) {
        let any = self.any.get(name);
        let light = self.light.get(name).or(any);
        let dark = self.dark.get(name).or(any);
        let changes = dark.filter(|dark| light.is_none_or(|light| light.value != dark.value));
        (light, changes)
    }

    /// How many tokens the dark theme changes or adds.
    pub fn dark_overrides(&self) -> usize {
        let names: BTreeSet<&String> = [&self.any, &self.light, &self.dark]
            .into_iter()
            .flat_map(BTreeMap::keys)
            .collect();
        names
            .into_iter()
            .filter(|name| self.themed(name).1.is_some())
            .count()
    }

    /// Every token once, with its group and all that the file says about it.
    pub(super) fn each(&self) -> Vec<(&str, String, TokenValues<'_>)> {
        let groups = self.groups().into_iter();
        let tokens = groups.flat_map(|TokenGroup { id, names }| {
            let named = move |name| (name, id.clone(), self.token(name));
            names.into_iter().map(named)
        });
        tokens.collect()
    }

    fn token(&self, name: &str) -> TokenValues<'_> {
        let (light, dark) = self.themed(name);
        let scoped = self.scoped.iter();
        TokenValues {
            light: light.map(|token| token.value.as_str()),
            dark: dark.map(|token| token.value.as_str()),
            light_only: self.is_light_only(name),
            scopes: scoped
                .filter(|(_, declared)| declared.contains_key(name))
                .map(|(scope, _)| scope.as_str())
                .collect(),
            comment: [light, dark]
                .into_iter()
                .flatten()
                .find_map(|token| token.comment.as_deref()),
        }
    }

    pub fn values<'a>(&'a self, group: &'a TokenGroup<'a>) -> GroupValues<'a> {
        let mut values = GroupValues {
            group: &group.id,
            light: Vec::new(),
            dark: Vec::new(),
            scoped: Vec::new(),
            notes: Vec::new(),
        };
        for &name in &group.names {
            let token = self.token(name);
            values.light.extend(token.light.map(|value| (name, value)));
            values.dark.extend(token.dark.map(|value| (name, value)));
            values.notes.extend(token.comment.map(|note| (name, note)));
        }
        for (scope, declared) in &self.scoped {
            let found: Vec<_> = group
                .names
                .iter()
                .filter_map(|name| Some((*name, declared.get(*name)?.value.as_str())))
                .collect();
            if !found.is_empty() {
                values.scoped.push(ScopedValues {
                    scope,
                    values: found,
                });
            }
        }
        values
    }
}

fn retain_observed(section: &mut Value, base: &Declared, overrides: &Declared) {
    for group in [
        "colors",
        "accents",
        "neutrals",
        "fonts",
        "fontSizes",
        "fontWeights",
        "radii",
        "spacing",
        "shadows",
        "motions",
        "structural",
    ] {
        if let Some(rows) = section.get_mut(group).and_then(Value::as_array_mut) {
            rows.retain(|row| {
                row["name"]
                    .as_str()
                    .and_then(|name| overrides.get(name).or_else(|| base.get(name)))
                    .is_some_and(|token| row["value"].as_str() == Some(token.value.as_str()))
            });
        }
    }
}

fn color(family: &str) -> String {
    format!("color-{family}")
}

/// The group a token belongs to. Its value is `None` when an alias is broken.
fn role(name: &str, value: Option<&str>) -> String {
    let scale = match classify(name, value) {
        Some(Kind::Family | Kind::Weight | Kind::Size | Kind::LineHeight) => "typography",
        Some(Kind::Spacing) => "spacing",
        Some(Kind::Radius) => "radius",
        Some(Kind::Shadow) => "shadows",
        Some(Kind::Breakpoint) => "breakpoints",
        Some(Kind::Motion) => "motion",
        None if is_color(name, value) => return color(&family(name).to_ascii_lowercase()),
        // The guide has no section for these, but they are set with the type.
        None if static_regex!(
            r"(?i)(?:^|[-_])(?:font|text|type|typescale|tracking|letter|word)(?:[-_]|$)"
        )
        .is_match(name) =>
        {
            "typography"
        }
        None => "other",
    };
    scale.to_owned()
}

pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the rules in an at-rule always apply: a layer, or a feature query
/// that asks for support. One with `not` holds the fallback for old browsers.
fn holds_today(prelude: &str) -> bool {
    static_regex!(r"(?i)^@(?:layer|supports)\b").is_match(prelude)
        && !static_regex!(r"(?i)^@supports\b.*\bnot\b").is_match(prelude)
}

/// Where a rule applies, given the at-rules around it, and whether that is all
/// there is to say about it. A rule in `@supports` or with `:not(…)` is read as
/// if its condition holds, which is right to look at and wrong to write back.
fn reach(around: &[String], selector: &str) -> (Reach, bool) {
    let (mut asked, mut is_plain) = (None, true);
    for prelude in around {
        let scheme = static_regex!(
            r"(?i)^@media\s*(?:(?:only\s+)?(?:all|screen)\s+and\s*)?\(\s*prefers-color-scheme\s*:\s*(light|dark)\s*\)$"
        );
        if let Some(scheme) = scheme.captures(prelude) {
            asked = Some(theme_named(&scheme[1]));
        } else if holds_today(prelude) {
            is_plain = false;
        } else {
            return (Reach::Scoped, false);
        }
    }
    // `:root:not(.dark)` leaves a theme out and names none.
    let not = static_regex!(r"(?i):not\((?:[^()]|\([^()]*\))*\)");
    is_plain &= !not.is_match(selector);
    let selector = not.replace_all(selector, "");
    let selector = static_regex!(r"(?i):(?:is|where)\(|\)").replace_all(&selector, " ");
    let marker =
        static_regex!(r#"(?i)\[data-theme\s*=\s*["']?(light|dark)["']?\s*\]|\.(light|dark)\b"#);
    let page = static_regex!(r"(?i):root\b|:host\b|\bhtml\b|\bbody\b|[*>\s]");
    let mut themes = Vec::new();
    for part in selector.split(',').filter(|part| !part.trim().is_empty()) {
        let rest = marker.replace_all(part, "");
        if page.replace_all(&rest, "").is_empty() {
            let named = marker.captures(part).and_then(|m| m.get(1).or(m.get(2)));
            let named = named.map(|named| theme_named(named.as_str()));
            is_plain &= named.is_none() || asked.is_none() || named == asked;
            themes.push(named.or(asked));
        } else {
            is_plain = false;
        }
    }
    let reach = match themes[..] {
        [] => Reach::Scoped,
        [first, ref rest @ ..] if rest.iter().all(|theme| *theme == first) => Reach::Page(first),
        _ => Reach::Page(None),
    };
    (reach, is_plain)
}

fn theme_named(name: &str) -> TokenTheme {
    if name.eq_ignore_ascii_case("dark") {
        TokenTheme::Dark
    } else {
        TokenTheme::Light
    }
}

/// Write names as a shell writes brace patterns: `--ink-{red,gray}-{1,2}` stands
/// for four names. Names share a pattern only when every combination of its
/// parts is one of them, so the patterns name exactly the tokens given.
pub fn compact(names: &[&str]) -> Vec<String> {
    let mut patterns: Vec<Vec<Vec<&str>>> = Vec::new();
    let mut verbatim: Vec<String> = Vec::new();
    for name in names {
        match name.strip_prefix("--") {
            Some(rest) if !rest.contains(|c: char| "{},\\".contains(c) || c.is_whitespace()) => {
                patterns.push(rest.splitn(MAX_PARTS, '-').map(|part| vec![part]).collect());
            }
            _ => verbatim.push((*name).to_owned()),
        }
    }
    for at in (0..MAX_PARTS).rev() {
        let mut merged: Vec<Vec<Vec<&str>>> = Vec::with_capacity(patterns.len());
        let mut places: HashMap<Vec<Vec<&str>>, usize> = HashMap::new();
        for pattern in patterns {
            let mut key = pattern.clone();
            let Some(choices) = key.get_mut(at).map(std::mem::take) else {
                merged.push(pattern);
                continue;
            };
            match places.get(&key) {
                Some(&place) => merged[place][at].extend(choices),
                None => {
                    places.insert(key, merged.len());
                    merged.push(pattern);
                }
            }
        }
        patterns = merged;
    }
    let part = |choices: &Vec<&str>| match choices[..] {
        [only] => only.to_owned(),
        _ => format!("{{{}}}", choices.join(",")),
    };
    patterns
        .iter()
        .map(|pattern| pattern.iter().map(part).collect::<Vec<_>>().join("-"))
        .map(|pattern| format!("--{pattern}"))
        .chain(verbatim)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_name_exactly_the_tokens_given() {
        for (names, patterns) in [
            (vec!["--space-1", "--space-2"], vec!["--space-{1,2}"]),
            (
                vec!["--ink-red-1", "--ink-red-2", "--ink-gray-1", "--ink-gray-2"],
                vec!["--ink-{red,gray}-{1,2}"],
            ),
            // `--ink-gray-2` does not exist, so nothing may imply it.
            (
                vec!["--ink-red-1", "--ink-red-2", "--ink-gray-1"],
                vec!["--ink-red-{1,2}", "--ink-gray-1"],
            ),
            (vec!["--black", "--white"], vec!["--{black,white}"]),
            (
                vec!["--text-sm--line-height", "--text-lg--line-height"],
                vec!["--text-{sm,lg}--line-height"],
            ),
            (
                vec!["--a-{1", "--a-2", "--a,b"],
                vec!["--a-2", "--a-{1", "--a,b"],
            ),
            // In a shell `{1\,2}` is one choice, so an escaped name stays whole.
            (vec![r"--a-1\", "--a-2"], vec!["--a-2", r"--a-1\"]),
            (vec![], vec![]),
        ] {
            assert_eq!(compact(&names), patterns);
        }
        let dashes = format!("--{}", "-".repeat(20_000));
        assert_eq!(compact(&[&dashes]), [dashes.as_str()]);
    }

    fn ids(index: &TokenIndex) -> Vec<(String, usize)> {
        let groups = index.groups().into_iter();
        groups.map(|group| (group.id, group.names.len())).collect()
    }

    #[test]
    fn groups_follow_the_role_and_put_known_colors_first() {
        let mut css = String::from(
            ":root { --motion-fast: 120ms; --shadow-card: 0 1px 2px #000; --screen-md: 768px;
              --radius-sm: 4px; --space-1: 4px; --font-size-body: 16px; --text-sm-tracking: 0.02em;
              --max-width-md: 448px; --button-bg: #eee; --nav-bg: #ddd; --alias: var(--color-ink);
              --color-ink: #111; --color-surface: #fff; --color-lost: var(--gone);",
        );
        for step in 1..=MIN_FAMILY {
            css.push_str(&format!("--mint-{step}: #0f{step};"));
        }
        css.push('}');
        let expected = [
            ("color-surface", 1),
            ("color-text", 1),
            ("color-mint", MIN_FAMILY),
            ("color-other", 4),
            ("typography", 2),
            ("spacing", 1),
            ("radius", 1),
            ("shadows", 1),
            ("breakpoints", 1),
            ("motion", 1),
            ("other", 1),
        ];
        assert_eq!(
            ids(&TokenIndex::new(&css)),
            expected.map(|(id, count)| (id.to_owned(), count))
        );
        assert!(TokenIndex::new("").groups().is_empty());
    }

    /// The values of a token as `light`, `dark` and `scope: value` lines.
    fn shown(css: &str) -> Vec<String> {
        let index = TokenIndex::new(css);
        let groups = index.groups();
        assert_eq!(groups.len(), 1, "{css}");
        let values = index.values(&groups[0]);
        let light = values
            .light
            .iter()
            .map(|(_, value)| format!("light {value}"));
        let dark = values.dark.iter().map(|(_, value)| format!("dark {value}"));
        let scoped = values.scoped.iter().flat_map(|scoped| {
            let values = scoped.values.iter();
            values.map(|(_, value)| format!("{}: {value}", scoped.scope))
        });
        light.chain(dark).chain(scoped).collect()
    }

    #[test]
    fn a_value_is_reported_once_and_where_it_applies() {
        for (css, expected) in [
            // The last page-wide value wins, as in CSS.
            (":root { --space-a: 1px } html { --space-a: 2px }", vec!["light 2px"]),
            (
                ":root { --space-a: 1px } [data-theme=\"dark\"] { --space-a: 2px }",
                vec!["light 1px", "dark 2px"],
            ),
            (":root { --space-a: 1px } .dark { --space-a: 1px }", vec!["light 1px"]),
            (".dark { --space-a: 2px }", vec!["dark 2px"]),
            (
                ":root { --space-a: 1px } @media (prefers-color-scheme: dark) {
                 :root:not([data-theme=\"light\"]) { --space-a: 2px } }",
                vec!["light 1px", "dark 2px"],
            ),
            // Dark first: the light theme is the one that overrides.
            (
                ":root { --space-a: 1px } [data-theme='light'] { --space-a: 2px }",
                vec!["light 2px", "dark 1px"],
            ),
            (
                ":root, [data-theme=light] { --space-a: 1px } :root.dark { --space-a: 2px }",
                vec!["light 1px", "dark 2px"],
            ),
            (
                ":where(.dark, .dark *) { --space-a: 2px }",
                vec!["dark 2px"],
            ),
            // A condition or a brand is not the light value.
            (
                ":root { --space-a: 1px }
                 @media (min-width: 900px) { :root { --space-a: 2px } }
                 .theme-ocean { --space-a: 3px }
                 @media (prefers-color-scheme: dark) { .card { --space-a: 4px } }",
                vec![
                    "light 1px",
                    "@media (min-width: 900px) :root: 2px",
                    ".theme-ocean: 3px",
                    "@media (prefers-color-scheme: dark) .card: 4px",
                ],
            ),
            (
                "@media (prefers-color-scheme: dark) and (min-width: 9px) { :root { --space-a: 1px } }",
                vec!["@media (prefers-color-scheme: dark) and (min-width: 9px) :root: 1px"],
            ),
            ("@layer base { :root { --space-a: 1px } }", vec!["light 1px"]),
            (".dark-mode { --space-a: 1px }", vec![".dark-mode: 1px"]),
            // A browser of today passes a feature query, so its value is the one
            // in use, and the value before it is the fallback.
            (
                ":root { --space-a: 1px } @supports (color: oklch(1 0 0)) {
                 :root { --space-a: 2px } .dark { --space-a: 3px } }",
                vec!["light 2px", "dark 3px"],
            ),
            (
                ":root { --space-a: 1px } @supports not (color: oklch(1 0 0)) {
                 :root { --space-a: 2px } }",
                vec!["light 1px", "@supports not (color: oklch(1 0 0)) :root: 2px"],
            ),
        ] {
            assert_eq!(shown(css), expected, "{css}");
        }
    }

    #[test]
    fn harvested_dark_counts_stay_with_their_theme_and_original_value() {
        let index = TokenIndex::new(":root { --ink: red } .dark { --ink: blue }");
        let entry = json!({"name":"--ink","value":"red","uses":4});
        let meta = json!({"elements":10});
        let snapshot = json!({
            "meta": meta, "colors":[entry], "dark":{"meta":meta, "colors":[entry]}
        });
        let full = index.context_tokens(Some(snapshot.clone()));
        assert_eq!(full["colors"], json!([entry]));
        assert_eq!(full["dark"]["colors"], json!([]));
        assert_eq!(full["dark"]["meta"], meta);
        assert_eq!(full["darkMap"]["--ink"], "blue");

        let inherited = TokenIndex::new(":root { --ink: red }").context_tokens(Some(snapshot));
        assert_eq!(inherited["darkMap"], json!({}));
        assert_eq!(inherited["dark"]["colors"], json!([entry]));
    }

    #[test]
    fn counts_tokens_the_dark_theme_changes_or_adds() {
        let index = TokenIndex::new(
            ":root { --space-a: 1px; --space-b: 1px; --space-c: 1px }
             .dark { --space-a: 2px; --space-b: 1px; --space-d: 1px }",
        );
        assert_eq!(index.dark_overrides(), 2);
    }

    #[test]
    fn values_keep_the_order_of_the_file_and_its_notes() {
        let index = TokenIndex::new(
            ":root { --space-2: 8px; /* row gap */ --space-10: 40px; --space-1: 4px }",
        );
        let groups = index.groups();
        let json = serde_json::to_string(&index.values(&groups[0])).unwrap();
        assert_eq!(
            json,
            r#"{"group":"spacing","light":{"--space-2":"8px","--space-10":"40px","--space-1":"4px"},"dark":{},"notes":{"--space-2":"row gap"}}"#
        );
    }
}
