//! Rule merging: builtin defaults → global `loom.yaml` → system `loom.yaml`.
//!
//! Merge semantics:
//! - rules are matched by `id`;
//! - a duplicate id *within one layer* (across both `do` and `dont`) is a
//!   config error;
//! - the same id in a higher layer overrides the lower rule (text/enforce are
//!   preserved unless the higher layer supplies them, polarity follows the
//!   layer the rule is declared in);
//! - `system.rules.disable` removes matching ids from the merged result.

use std::collections::{HashMap, HashSet};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::config::schema::{
    EnforceRule, GlobalConfig, Rule, RuleLayer, RulePolarity, RuleSet, SystemConfig, SystemRuleSet,
};
use crate::error::{LoomError, Result};

/// Deterministic + guidance rules shipped with loom itself.
pub fn builtin_rules() -> RuleSet {
    RuleSet {
        do_rules: vec![Rule::new(
            "legend-required-for-gaps",
            "Every /* gap: ... */ value must appear in the visible legend.",
        )
        .with_enforce(EnforceRule::RequireLegendSync)],
        dont_rules: Vec::new(),
    }
}

/// A rule after layer merging, carrying its effective polarity and origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergedRule {
    pub id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enforce: Option<EnforceRule>,
    pub polarity: RulePolarity,
    pub source_layer: RuleLayer,
}

impl MergedRule {
    pub fn is_guidance(&self) -> bool {
        self.enforce.is_none()
    }

    pub fn is_deterministic(&self) -> bool {
        self.enforce.is_some()
    }

    /// Convert back into the authored [`Rule`] shape (source layer retained).
    pub fn to_rule(&self) -> Rule {
        Rule {
            id: self.id.clone(),
            text: self.text.clone(),
            enforce: self.enforce.clone(),
            source_layer: Some(self.source_layer),
        }
    }
}

/// The fully merged rule set, split by polarity for rendering / `loom context`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergedRules {
    #[serde(rename = "do", default)]
    pub do_rules: Vec<MergedRule>,
    #[serde(rename = "dont", default)]
    pub dont_rules: Vec<MergedRule>,
}

impl MergedRules {
    pub fn is_empty(&self) -> bool {
        self.do_rules.is_empty() && self.dont_rules.is_empty()
    }

    pub fn len(&self) -> usize {
        self.do_rules.len() + self.dont_rules.len()
    }

    /// All rules in declaration order (Do first, then Don't).
    pub fn iter(&self) -> impl Iterator<Item = &MergedRule> {
        self.do_rules.iter().chain(self.dont_rules.iter())
    }

    pub fn guidance(&self) -> impl Iterator<Item = &MergedRule> {
        self.iter().filter(|rule| rule.is_guidance())
    }

    pub fn deterministic(&self) -> impl Iterator<Item = &MergedRule> {
        self.iter().filter(|rule| rule.is_deterministic())
    }

    pub fn find(&self, id: &str) -> Option<&MergedRule> {
        self.iter().find(|rule| rule.id == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.find(id).is_some()
    }

    pub fn ids(&self) -> Vec<&str> {
        self.iter().map(|rule| rule.id.as_str()).collect()
    }
}

/// Merge global and (optional) system rules on top of the builtin defaults.
pub fn merge_rules(global: &RuleSet, system: Option<&SystemRuleSet>) -> Result<MergedRules> {
    let builtin = builtin_rules();
    validate_rule_set(&builtin, RuleLayer::BuiltIn)?;
    validate_rule_set(global, RuleLayer::Global)?;
    if let Some(system) = system {
        validate_system_rule_set(system, RuleLayer::System)?;
    }

    let mut order: Vec<String> = Vec::new();
    let mut merged: HashMap<String, MergedRule> = HashMap::new();

    let mut apply = |layer: RuleLayer, entries: Vec<(&Rule, RulePolarity)>| -> Result<()> {
        let mut seen: HashSet<&str> = HashSet::new();
        for (rule, polarity) in entries {
            if !seen.insert(rule.id.as_str()) {
                return Err(duplicate_id_error(&rule.id, layer));
            }
            if let Some(existing) = merged.get_mut(&rule.id) {
                if !rule.text.trim().is_empty() {
                    existing.text = rule.text.clone();
                }
                if rule.enforce.is_some() {
                    existing.enforce = rule.enforce.clone();
                }
                existing.polarity = polarity;
                existing.source_layer = layer;
            } else {
                order.push(rule.id.clone());
                merged.insert(
                    rule.id.clone(),
                    MergedRule {
                        id: rule.id.clone(),
                        text: rule.text.clone(),
                        enforce: rule.enforce.clone(),
                        polarity,
                        source_layer: layer,
                    },
                );
            }
        }
        Ok(())
    };

    apply(
        RuleLayer::BuiltIn,
        builtin
            .do_rules
            .iter()
            .map(|r| (r, RulePolarity::Do))
            .chain(builtin.dont_rules.iter().map(|r| (r, RulePolarity::Dont)))
            .collect(),
    )?;
    apply(
        RuleLayer::Global,
        global
            .do_rules
            .iter()
            .map(|r| (r, RulePolarity::Do))
            .chain(global.dont_rules.iter().map(|r| (r, RulePolarity::Dont)))
            .collect(),
    )?;
    if let Some(system) = system {
        apply(
            RuleLayer::System,
            system
                .do_rules
                .iter()
                .map(|r| (r, RulePolarity::Do))
                .chain(system.dont_rules.iter().map(|r| (r, RulePolarity::Dont)))
                .collect(),
        )?;
    }

    let disabled: HashSet<&str> = system
        .map(|s| s.disable.iter().map(String::as_str).collect())
        .unwrap_or_default();

    let mut out = MergedRules::default();
    for id in order {
        if disabled.contains(id.as_str()) {
            continue;
        }
        let Some(rule) = merged.remove(&id) else {
            continue;
        };
        match rule.polarity {
            RulePolarity::Do => out.do_rules.push(rule),
            RulePolarity::Dont => out.dont_rules.push(rule),
        }
    }

    validate_merged(&out)?;
    Ok(out)
}

/// Convenience wrapper for the common `GlobalConfig` + `SystemConfig` case.
pub fn merge_for_system(global: &GlobalConfig, system: &SystemConfig) -> Result<MergedRules> {
    merge_rules(&global.rules, Some(&system.rules))
}

/// Merge with optional configs (builtin rules always included).
pub fn merged_rules(
    global: Option<&GlobalConfig>,
    system: Option<&SystemConfig>,
) -> Result<MergedRules> {
    let default_global = GlobalConfig::default();
    let global = global.unwrap_or(&default_global);
    merge_rules(&global.rules, system.map(|s| &s.rules))
}

fn duplicate_id_error(id: &str, layer: RuleLayer) -> LoomError {
    LoomError::config(
        format!(
            "duplicate rule id `{id}` in the {} rules layer (an id may appear only once across do/dont)",
            layer
        ),
        format!(
            "Rename or remove the duplicate `{id}` rule in the {} `loom.yaml`.",
            layer
        ),
    )
}

fn invalid_rule(message: impl Into<String>, fix: impl Into<String>) -> LoomError {
    LoomError::config(message, fix)
}

/// Validate every rule in a global-style rule set (global or builtin layer).
pub fn validate_rule_set(set: &RuleSet, layer: RuleLayer) -> Result<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    for rule in set.iter() {
        validate_rule(rule, layer)?;
        if !seen.insert(rule.id.as_str()) {
            return Err(duplicate_id_error(&rule.id, layer));
        }
    }
    Ok(())
}

/// Validate every rule in a system rule set plus its `disable` list.
pub fn validate_system_rule_set(set: &SystemRuleSet, layer: RuleLayer) -> Result<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    for rule in set.iter() {
        validate_rule(rule, layer)?;
        if !seen.insert(rule.id.as_str()) {
            return Err(duplicate_id_error(&rule.id, layer));
        }
    }
    for id in &set.disable {
        if id.trim().is_empty() {
            return Err(invalid_rule(
                format!("empty id in the {layer} rules.disable list"),
                "Remove the empty entry from `rules.disable`.",
            ));
        }
    }
    Ok(())
}

/// Validate one rule's id and (if deterministic) its regex patterns.
pub fn validate_rule(rule: &Rule, layer: RuleLayer) -> Result<()> {
    if rule.id.trim().is_empty() {
        return Err(invalid_rule(
            format!("rule with an empty id in the {layer} rules layer"),
            "Give every rule a non-empty stable `id:`, for example `plain-html-zero-build`.",
        ));
    }
    if let Some(enforce) = &rule.enforce {
        validate_enforce(&rule.id, enforce)?;
    }
    Ok(())
}

/// Compile any regexes in an enforcement rule so invalid ones fail at load
/// time (`loom doctor` / exit code 2) instead of mid-check.
pub fn validate_enforce(rule_id: &str, enforce: &EnforceRule) -> Result<()> {
    let check_regex = |pattern: &str, what: &str| -> Result<()> {
        Regex::new(pattern).map(|_| ()).map_err(|err| {
            invalid_rule(
                format!("rule `{rule_id}` has an invalid {what} regex `{pattern}`: {err}"),
                format!("Fix the `pattern` value of rule `{rule_id}` so it compiles with the Rust `regex` crate."),
            )
        })
    };

    match enforce {
        EnforceRule::ForbidPattern { pattern, .. }
        | EnforceRule::RequirePattern { pattern, .. } => check_regex(pattern, "pattern"),
        EnforceRule::RequireCssValue { prop, pattern } => {
            if prop.trim().is_empty() {
                return Err(invalid_rule(
                    format!("rule `{rule_id}` has an empty css property in require_css_value"),
                    format!("Set `prop` on rule `{rule_id}` to a CSS property name."),
                ));
            }
            check_regex(pattern, "value")
        }
        EnforceRule::RequireCssProp { prop } | EnforceRule::ForbidCssProp { prop } => {
            if prop.trim().is_empty() {
                return Err(invalid_rule(
                    format!("rule `{rule_id}` has an empty css property"),
                    format!("Set `prop` on rule `{rule_id}` to a CSS property name."),
                ));
            }
            Ok(())
        }
        EnforceRule::MaxGaps { .. } | EnforceRule::RequireLegendSync => Ok(()),
    }
}

fn validate_merged(rules: &MergedRules) -> Result<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    for rule in rules.iter() {
        if rule.id.trim().is_empty() {
            return Err(invalid_rule(
                "merged rules contain an empty id",
                "Give every rule a non-empty `id:`.",
            ));
        }
        if !seen.insert(rule.id.as_str()) {
            return Err(invalid_rule(
                format!("duplicate rule id `{}` after merging", rule.id),
                "Rules are matched by id across layers — this is a loom bug.",
            ));
        }
        if let Some(enforce) = &rule.enforce {
            validate_enforce(&rule.id, enforce)?;
        }
    }
    Ok(())
}

/// Extract `- **Do** …` / `- **Don't** …` bullets from a markdown
/// `## Usage rules` section.
///
/// Continuation lines (wrapped bullets) are joined into one text, and ids are
/// deterministic slugs derived from the guidance text, prefixed `do-` /
/// `dont-` and de-duplicated with `-2`, `-3`, …
pub fn parse_rules_from_components_md(markdown: &str) -> (Vec<Rule>, Vec<Rule>) {
    guidance_rules(usage_rule_bullets(markdown), HashSet::new())
}

/// The id of a guidance rule with this text, before a number that sets it apart.
fn guidance_id(polarity: RulePolarity, text: &str) -> String {
    let prefix = match polarity {
        RulePolarity::Do => "do",
        RulePolarity::Dont => "dont",
    };
    format!("{prefix}-{}", slugify_guidance(text))
}

/// Whether a rule is as [`guidance_rules`] made it, for a list of `count` texts:
/// nobody gave it another id, other words or a check. The number in an id only
/// tells rules of one list apart, or one of them from a rule that was there.
pub fn is_untouched_guidance(rule: &Rule, polarity: RulePolarity, count: usize) -> bool {
    let base = guidance_id(polarity, &rule.text);
    let is_made = |rest: &str| {
        let number = rest.strip_prefix('-').and_then(|n| n.parse::<usize>().ok());
        let number = number.filter(|n| rest == format!("-{n}"));
        rest.is_empty() || number.is_some_and(|n| (2..=count + 1).contains(&n))
    };
    rule.enforce.is_none() && rule.id.strip_prefix(&base).is_some_and(is_made)
}

/// The ids that a new rule of a system cannot take. A rule of a lower layer
/// with the same id would lose its text to the new one and give it its check.
pub fn taken_rule_ids(global: &GlobalConfig, system: &SystemConfig) -> Result<HashSet<String>> {
    let lower = merged_rules(Some(global), None)?;
    let own = system.rules.iter().map(|rule| rule.id.clone());
    let ids = lower.iter().map(|rule| rule.id.clone()).chain(own);
    Ok(ids.chain(system.rules.disable.iter().cloned()).collect())
}

/// Guidance rules for these texts, with ids that are not in `used_ids`.
pub fn guidance_rules(
    texts: Vec<(RulePolarity, String)>,
    mut used_ids: HashSet<String>,
) -> (Vec<Rule>, Vec<Rule>) {
    let mut do_rules = Vec::new();
    let mut dont_rules = Vec::new();

    for (polarity, text) in texts {
        let base = guidance_id(polarity, &text);
        let mut id = base.clone();
        let mut n = 2;
        while used_ids.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        used_ids.insert(id.clone());
        let rule = Rule::new(id, text);
        match polarity {
            RulePolarity::Do => do_rules.push(rule),
            RulePolarity::Dont => dont_rules.push(rule),
        }
    }

    (do_rules, dont_rules)
}

fn usage_rule_bullets(markdown: &str) -> Vec<(RulePolarity, String)> {
    let mut bullets: Vec<(Option<RulePolarity>, String)> = Vec::new();
    let mut in_section = false;
    let mut current: Option<(Option<RulePolarity>, String)> = None;

    let flush = |current: &mut Option<(Option<RulePolarity>, String)>,
                 bullets: &mut Vec<(Option<RulePolarity>, String)>| {
        if let Some(entry) = current.take() {
            if entry.0.is_some() {
                bullets.push(entry);
            }
        }
    };

    for line in markdown.lines() {
        let trimmed = line.trim();
        let heading_level = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=2).contains(&heading_level) {
            let heading = trimmed[heading_level..].trim().to_ascii_lowercase();
            if !in_section && heading.starts_with("usage rules") {
                in_section = true;
                continue;
            }
            if in_section {
                flush(&mut current, &mut bullets);
                break;
            }
        }

        if !in_section {
            continue;
        }

        if let Some(content) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            flush(&mut current, &mut bullets);
            let (polarity, text) = classify_bullet(content);
            current = Some((polarity, text));
        } else if let Some((_, text)) = current.as_mut() {
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(trimmed);
            }
        }
    }
    flush(&mut current, &mut bullets);

    bullets
        .into_iter()
        .filter_map(|(polarity, text)| {
            let text = normalize_whitespace(&text);
            if text.is_empty() {
                None
            } else {
                polarity.map(|p| (p, text))
            }
        })
        .collect()
}

fn classify_bullet(content: &str) -> (Option<RulePolarity>, String) {
    let lower = content.to_ascii_lowercase();
    for marker in ["**don't**", "**don’t**", "**dont**", "**do not**"] {
        if lower.starts_with(marker) {
            return (
                Some(RulePolarity::Dont),
                strip_marker(content, marker.len()),
            );
        }
    }
    if lower.starts_with("**do**") {
        return (
            Some(RulePolarity::Do),
            strip_marker(content, "**do**".len()),
        );
    }
    (None, String::new())
}

fn strip_marker(content: &str, marker_len: usize) -> String {
    content[marker_len..]
        .trim_start()
        .trim_start_matches([':', '-', '—', '–'])
        .trim()
        .to_string()
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn slugify_guidance(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    let mut pending_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !slug.is_empty() {
                slug.push('-');
            }
            pending_dash = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if slug.len() > 56 {
        slug.truncate(56);
        while slug.ends_with('-') {
            slug.pop();
        }
    }
    if slug.is_empty() {
        "rule".to_string()
    } else {
        slug
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::schema::{CheckMode, SystemCheckOverride, SystemRuleSet};
    use crate::error::exit_code;

    fn rule(id: &str, text: &str) -> Rule {
        Rule::new(id, text)
    }

    #[test]
    fn builtin_contains_legend_rule() {
        let builtin = builtin_rules();
        assert_eq!(builtin.do_rules.len(), 1);
        let legend = &builtin.do_rules[0];
        assert_eq!(legend.id, "legend-required-for-gaps");
        assert_eq!(legend.enforce, Some(EnforceRule::RequireLegendSync));
    }

    #[test]
    fn merge_order_is_builtin_global_system() {
        let builtin = builtin_rules();
        let global = RuleSet {
            do_rules: vec![rule("global-do", "global do")],
            dont_rules: vec![rule("global-dont", "global dont")],
        };
        let system = SystemRuleSet {
            disable: vec![],
            do_rules: vec![rule("system-do", "system do")],
            dont_rules: vec![rule("system-dont", "system dont")],
        };

        let merged = merge_rules(&global, Some(&system)).unwrap();
        let ids = merged.ids();
        assert_eq!(
            ids,
            vec![
                "legend-required-for-gaps",
                "global-do",
                "system-do",
                "global-dont",
                "system-dont"
            ]
        );
        assert_eq!(
            merged.find("global-do").unwrap().source_layer,
            RuleLayer::Global
        );
        assert_eq!(
            merged.find("system-do").unwrap().source_layer,
            RuleLayer::System
        );
        assert_eq!(
            merged
                .find("legend-required-for-gaps")
                .unwrap()
                .source_layer,
            RuleLayer::BuiltIn
        );
        assert_eq!(builtin.do_rules.len(), 1);
    }

    #[test]
    fn higher_layer_overrides_by_id_and_can_flip_polarity() {
        let global = RuleSet {
            do_rules: vec![rule("shared", "global text").with_enforce(
                EnforceRule::RequireCssProp {
                    prop: "font-variant-numeric".into(),
                },
            )],
            dont_rules: vec![],
        };
        let system = SystemRuleSet {
            disable: vec![],
            do_rules: vec![],
            dont_rules: vec![rule("shared", "system text")],
        };

        let merged = merge_rules(&global, Some(&system)).unwrap();
        assert_eq!(merged.find("shared").unwrap().text, "system text");
        assert_eq!(merged.find("shared").unwrap().polarity, RulePolarity::Dont);
        // A missing enforce is preserved from the lower layer.
        assert_eq!(
            merged.find("shared").unwrap().enforce,
            Some(EnforceRule::RequireCssProp {
                prop: "font-variant-numeric".into()
            })
        );
        assert!(merged.do_rules.iter().all(|r| r.id != "shared"));
        assert!(merged.dont_rules.iter().any(|r| r.id == "shared"));

        // Overriding the enforce block replaces it.
        let system2 = SystemRuleSet {
            disable: vec![],
            do_rules: vec![rule("shared", "")],
            dont_rules: vec![],
        };
        let merged2 = merge_rules(&global, Some(&system2)).unwrap();
        let shared = merged2.find("shared").unwrap();
        assert_eq!(
            shared.text, "global text",
            "empty text preserves lower text"
        );
        assert_eq!(shared.polarity, RulePolarity::Do);
    }

    #[test]
    fn disable_suppresses_ids() {
        let global = RuleSet {
            do_rules: vec![rule("keep-me", "keep")],
            dont_rules: vec![rule("drop-me", "drop")],
        };
        let system = SystemRuleSet {
            disable: vec!["drop-me".into(), "legend-required-for-gaps".into()],
            do_rules: vec![],
            dont_rules: vec![],
        };

        let merged = merge_rules(&global, Some(&system)).unwrap();
        assert!(!merged.contains("drop-me"));
        assert!(!merged.contains("legend-required-for-gaps"));
        assert!(merged.contains("keep-me"));
    }

    #[test]
    fn duplicate_id_within_layer_is_config_error() {
        let global = RuleSet {
            do_rules: vec![rule("dup", "first")],
            dont_rules: vec![rule("dup", "second")],
        };
        let err = merge_rules(&global, None).unwrap_err();
        assert!(matches!(err, LoomError::Config { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
        assert!(err.to_string().contains("dup"), "{err}");

        // Also validated without merging.
        assert!(validate_rule_set(&global, RuleLayer::Global).is_err());

        let system = SystemRuleSet {
            disable: vec![],
            do_rules: vec![rule("dup", "a")],
            dont_rules: vec![rule("dup", "b")],
        };
        assert!(validate_system_rule_set(&system, RuleLayer::System).is_err());
    }

    #[test]
    fn same_id_across_layers_is_allowed() {
        let global = RuleSet {
            do_rules: vec![rule("shared", "global")],
            dont_rules: vec![],
        };
        let system = SystemRuleSet {
            disable: vec![],
            do_rules: vec![rule("shared", "system")],
            dont_rules: vec![],
        };
        let merged = merge_rules(&global, Some(&system)).unwrap();
        assert_eq!(merged.find("shared").unwrap().text, "system");
    }

    #[test]
    fn invalid_regex_is_config_error() {
        let global = RuleSet {
            do_rules: vec![
                rule("bad-regex", "bad").with_enforce(EnforceRule::ForbidPattern {
                    scope: None,
                    pattern: "([unclosed".into(),
                }),
            ],
            dont_rules: vec![],
        };
        let err = merge_rules(&global, None).unwrap_err();
        assert!(matches!(err, LoomError::Config { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
        assert!(err.to_string().contains("bad-regex"), "{err}");
        assert!(err.to_string().contains("regex"), "{err}");

        let bad_value = RuleSet {
            do_rules: vec![
                rule("bad-value", "bad").with_enforce(EnforceRule::RequireCssValue {
                    prop: "font-variant-numeric".into(),
                    pattern: "*oops".into(),
                }),
            ],
            dont_rules: vec![],
        };
        assert!(merge_rules(&bad_value, None).is_err());
    }

    #[test]
    fn valid_regex_accepts() {
        let global = RuleSet {
            do_rules: vec![rule("ok", "ok").with_enforce(EnforceRule::ForbidPattern {
                scope: Some(crate::config::schema::PatternScope::Html),
                pattern: "<script[^>]+src=|cdn\\.tailwindcss|unpkg\\.com".into(),
            })],
            dont_rules: vec![],
        };
        let merged = merge_rules(&global, None).unwrap();
        assert!(merged.contains("ok"));
    }

    #[test]
    fn components_md_extracts_penny_rules() {
        let markdown = r#"
# Penny — component inventory & gap rules

## Usage rules (do / don't)

- **Do** put a `testTag` on every assertable node (project rule, mirrors parity tests).
- **Don't** invent colors: charts always use the essential/want/positive trio;
  feedback always uses positive/want/warning/essential.
- **Don't** mix radii: pills are 34/35, tiles 20, cards 16, controls 12,
  options 8. A new surface snaps to the nearest named radius.
- **Don't** use dark mode — the app is light-only; `PennyTheme` has no dark scheme.

## Gap rules — what to do when the system is silent

1. **Missing component** (badge, stepper, empty-state…): build it only from
   existing tokens.
"#;
        let (do_rules, dont_rules) = parse_rules_from_components_md(markdown);
        assert_eq!(do_rules.len(), 1);
        assert_eq!(dont_rules.len(), 3);
        assert_eq!(
            do_rules[0].text,
            "put a `testTag` on every assertable node (project rule, mirrors parity tests)."
        );
        assert!(do_rules[0].id.starts_with("do-put-a-testtag"));
        assert!(do_rules[0].is_guidance());
        assert_eq!(
            dont_rules[0].text,
            "invent colors: charts always use the essential/want/positive trio; feedback always uses positive/want/warning/essential."
        );
        assert!(dont_rules[0].id.starts_with("dont-invent-colors"));
        assert!(dont_rules.iter().all(|r| r.id.starts_with("dont-")));
        // The gap-rules section is not scraped.
        assert!(dont_rules
            .iter()
            .all(|r| !r.text.to_lowercase().contains("missing component")));
        // IDs are deterministic.
        let (do_again, dont_again) = parse_rules_from_components_md(markdown);
        assert_eq!(do_rules, do_again);
        assert_eq!(dont_rules, dont_again);
    }

    #[test]
    fn components_md_dedupes_ids() {
        let markdown = "## Usage rules\n\n- **Do** keep it simple.\n- **Do** keep it simple.\n";
        let (do_rules, _) = parse_rules_from_components_md(markdown);
        assert_eq!(do_rules.len(), 2);
        assert_ne!(do_rules[0].id, do_rules[1].id);
        assert_eq!(do_rules[1].id, format!("{}-2", do_rules[0].id));
    }

    #[test]
    fn components_md_without_section_is_empty() {
        let (do_rules, dont_rules) = parse_rules_from_components_md("# Other\n\n- **Do** nope.\n");
        assert!(do_rules.is_empty());
        assert!(dont_rules.is_empty());
    }

    #[test]
    fn merge_with_default_global_includes_builtin() {
        let global = GlobalConfig::default();
        let mut system = SystemConfig::new("penny", "Penny");
        system.check = Some(SystemCheckOverride {
            mode: Some(CheckMode::Lenient),
            root_em_px: None,
        });
        let merged = merge_for_system(&global, &system).unwrap();
        assert!(merged.contains("legend-required-for-gaps"));
        assert_eq!(merged.len(), 1);
    }
}
