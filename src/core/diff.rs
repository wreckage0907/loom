//! Non-destructive token diffing.
//!
//! `loom diff` is the successor of the v0.1 `re-melt` command: re-extracting a
//! site must never silently overwrite a system a human has hand-tuned. This
//! module is intentionally **pure** — it takes token maps in and returns a
//! report; all filesystem work belongs in the command layer.
//!
//! Two entry points are provided:
//!
//! * [`diff_two_way`] — compare the current system against a fresh harvest. We
//!   cannot tell which current values were hand-edited, so the merged set is
//!   strictly additive: current values (and current names) always win.
//! * [`diff_three_way`] — compare `baseline` (the original harvest), `current`
//!   (the hand-tuned system), and `fresh` (today's harvest). Human edits that
//!   fresh did not touch are preserved; when both sides changed a token a
//!   [`TokenConflict`] is recorded and the human value is kept unless the
//!   caller chooses to force the fresh value.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// A design-token map: token name (e.g. `--color-primary`) to CSS value.
pub type TokenMap = BTreeMap<String, String>;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ChangedToken {
    pub name: String,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RenamedToken {
    pub old_name: String,
    pub new_name: String,
    pub value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PreservedOverride {
    pub name: String,
    pub baseline_value: String,
    pub human_value: String,
    /// The fresh value. Empty when the fresh harvest removed the token.
    pub fresh_value: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TokenConflict {
    pub name: String,
    pub baseline_value: String,
    /// Empty when a human deleted a token that fresh still changed.
    pub human_value: String,
    pub fresh_value: String,
}

/// A single attributed change. Mostly useful for consumers that want to walk
/// the report in execution order; [`DiffReport`] stores the same data in typed
/// buckets.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub enum TokenChange {
    Added {
        name: String,
        value: String,
    },
    Removed {
        name: String,
        old_value: String,
    },
    Changed {
        name: String,
        old_value: String,
        new_value: String,
    },
    Renamed {
        old_name: String,
        new_name: String,
        value: String,
    },
    HumanOverridePreserved {
        name: String,
        baseline_value: String,
        human_value: String,
        fresh_value: String,
    },
    Conflict {
        name: String,
        baseline_value: String,
        human_value: String,
        fresh_value: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffReport {
    /// Tokens present only in the fresh harvest.
    pub added: Vec<(String, String)>,
    /// Tokens present only in the current/system map.
    pub removed: Vec<(String, String)>,
    /// Tokens present in both maps with different values.
    pub changed: Vec<ChangedToken>,
    /// Tokens whose names changed while their value stayed the same.
    pub renamed: Vec<RenamedToken>,
    /// Three-way merges where the human edit is kept because fresh matches
    /// the baseline (i.e. the upstream token did not actually change).
    pub preserved_overrides: Vec<PreservedOverride>,
    /// Three-way merges where both the human and fresh changed a token.
    pub conflicts: Vec<TokenConflict>,
    /// Number of tokens with no reported change.
    pub unchanged_count: usize,
    /// The non-destructive merged token set.
    pub merged: BTreeMap<String, String>,
}

impl DiffReport {
    /// Flatten the typed buckets into a single ordered change list.
    pub fn changes(&self) -> Vec<TokenChange> {
        let mut changes = Vec::new();
        for (name, value) in &self.added {
            changes.push(TokenChange::Added {
                name: name.clone(),
                value: value.clone(),
            });
        }
        for (name, old_value) in &self.removed {
            changes.push(TokenChange::Removed {
                name: name.clone(),
                old_value: old_value.clone(),
            });
        }
        for change in &self.changed {
            changes.push(TokenChange::Changed {
                name: change.name.clone(),
                old_value: change.old_value.clone(),
                new_value: change.new_value.clone(),
            });
        }
        for rename in &self.renamed {
            changes.push(TokenChange::Renamed {
                old_name: rename.old_name.clone(),
                new_name: rename.new_name.clone(),
                value: rename.value.clone(),
            });
        }
        for kept in &self.preserved_overrides {
            changes.push(TokenChange::HumanOverridePreserved {
                name: kept.name.clone(),
                baseline_value: kept.baseline_value.clone(),
                human_value: kept.human_value.clone(),
                fresh_value: kept.fresh_value.clone(),
            });
        }
        for conflict in &self.conflicts {
            changes.push(TokenChange::Conflict {
                name: conflict.name.clone(),
                baseline_value: conflict.baseline_value.clone(),
                human_value: conflict.human_value.clone(),
                fresh_value: conflict.fresh_value.clone(),
            });
        }
        changes
    }

    /// Total number of reported changes (excluding unchanged tokens).
    pub fn change_count(&self) -> usize {
        self.added.len()
            + self.removed.len()
            + self.changed.len()
            + self.renamed.len()
            + self.preserved_overrides.len()
            + self.conflicts.len()
    }
}

/// Best-effort category for a token name: `color`, `space`, `radius`, `type`,
/// `shadow`, or `other`.
pub fn token_category(name: &str) -> &'static str {
    let lower = name.trim_start_matches('-').to_ascii_lowercase();
    let segments: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .collect();
    let has = |needles: &[&str]| segments.iter().any(|segment| needles.contains(segment));

    if has(&["radius", "radii", "round", "rounded", "corner", "corners"]) {
        "radius"
    } else if has(&["shadow", "shadows", "elevation", "elev", "blur"]) {
        "shadow"
    } else if has(&[
        "font",
        "fonts",
        "type",
        "typography",
        "weight",
        "leading",
        "tracking",
        "lineheight",
    ]) || (has(&["size"]) && has(&["font", "text", "type"]))
    {
        "type"
    } else if has(&[
        "space", "spacing", "gap", "gutter", "padding", "margin", "inset", "pad",
    ]) {
        "space"
    } else if has(&[
        "color",
        "colors",
        "colour",
        "bg",
        "background",
        "surface",
        "ink",
        "fg",
        "foreground",
        "border",
        "accent",
        "brand",
        "fill",
        "stroke",
        "tint",
        "shade",
        "primary",
        "secondary",
        "muted",
        "neutral",
        "white",
        "black",
        "transparent",
        "text",
    ]) {
        "color"
    } else {
        "other"
    }
}

/// Category inferred from a value when the name is uninformative.
pub fn value_category(value: &str) -> &'static str {
    let value = value.trim().to_ascii_lowercase();
    if value.starts_with('#')
        || value.starts_with("rgb")
        || value.starts_with("hsl")
        || value.starts_with("oklch(")
        || value.starts_with("oklab(")
        || value == "transparent"
        || value == "currentcolor"
    {
        "color"
    } else if value.ends_with("px") || value.ends_with("rem") || value.ends_with("em") {
        "space"
    } else if value.contains("px ") || value.contains("rgba(") || value.contains("shadow") {
        "shadow"
    } else {
        "other"
    }
}

fn combined_category(name: &str, value: &str) -> &'static str {
    let by_name = token_category(name);
    if by_name == "other" {
        value_category(value)
    } else {
        by_name
    }
}

fn categories_compatible(left: &str, right: &str) -> bool {
    left == right || left == "other" || right == "other"
}

/// Normalise a token value for comparison without destroying it: collapse
/// whitespace and lowercase hex colour literals (`#FFF` == `#fff`).
pub fn normalize_token_value(value: &str) -> String {
    let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.starts_with('#') && collapsed[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        collapsed.to_ascii_lowercase()
    } else {
        collapsed
    }
}

/// Compare the current token set against a fresh harvest.
///
/// Because there is no baseline we cannot distinguish a human edit from stale
/// data, so the merged result never overwrites current values or names: it only
/// adds tokens that exist exclusively in `fresh`. Genuine renames are still
/// reported (same value, compatible category) but the human-facing name wins.
pub fn diff_two_way(current: &TokenMap, fresh: &TokenMap) -> DiffReport {
    let mut report = DiffReport::default();
    let mut touched: BTreeSet<String> = BTreeSet::new();

    for (name, current_value) in current {
        if let Some(fresh_value) = fresh.get(name) {
            if normalize_token_value(current_value) != normalize_token_value(fresh_value) {
                report.changed.push(ChangedToken {
                    name: name.clone(),
                    old_value: current_value.clone(),
                    new_value: fresh_value.clone(),
                });
                touched.insert(name.clone());
            }
        }
    }

    let removed: Vec<(String, String)> = current
        .iter()
        .filter(|(name, _)| !fresh.contains_key(*name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let added: Vec<(String, String)> = fresh
        .iter()
        .filter(|(name, _)| !current.contains_key(*name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();

    let mut used_removed: BTreeSet<usize> = BTreeSet::new();
    let mut used_added: BTreeSet<usize> = BTreeSet::new();

    for (removed_index, (old_name, old_value)) in removed.iter().enumerate() {
        let old_category = combined_category(old_name, old_value);
        let candidate = added
            .iter()
            .enumerate()
            .find_map(|(index, (new_name, new_value))| {
                if used_added.contains(&index) {
                    return None;
                }
                if normalize_token_value(new_value) != normalize_token_value(old_value) {
                    return None;
                }
                if !categories_compatible(old_category, combined_category(new_name, new_value)) {
                    return None;
                }
                Some((index, new_name.clone(), new_value.clone()))
            });

        if let Some((added_index, new_name, value)) = candidate {
            used_removed.insert(removed_index);
            used_added.insert(added_index);
            touched.insert(old_name.clone());
            touched.insert(new_name.clone());
            report.renamed.push(RenamedToken {
                old_name: old_name.clone(),
                new_name,
                value,
            });
        }
    }

    for (index, (name, value)) in removed.iter().enumerate() {
        if !used_removed.contains(&index) {
            touched.insert(name.clone());
            report.removed.push((name.clone(), value.clone()));
        }
    }
    for (index, (name, value)) in added.iter().enumerate() {
        if !used_added.contains(&index) {
            touched.insert(name.clone());
            report.added.push((name.clone(), value.clone()));
        }
    }

    let mut merged = current.clone();
    for (index, (name, value)) in added.iter().enumerate() {
        if !used_added.contains(&index) {
            merged.insert(name.clone(), value.clone());
        }
    }

    let union_len = current
        .keys()
        .chain(fresh.keys())
        .collect::<BTreeSet<_>>()
        .len();
    report.unchanged_count = union_len.saturating_sub(touched.len());
    report.merged = merged;
    report
}

/// Three-way merge: `baseline` is the harvest the system was created from,
/// `current` is the (possibly) hand-tuned system, and `fresh` is today's
/// harvest.
///
/// Rules:
/// * human unchanged, fresh changed → fresh wins (reported as `changed`);
/// * human changed, fresh unchanged → human wins (`preserved_overrides`);
/// * both changed to different values → conflict, human wins by default;
/// * fresh added a token → added;
/// * human added a token → kept silently (never destroyed).
pub fn diff_three_way(baseline: &TokenMap, current: &TokenMap, fresh: &TokenMap) -> DiffReport {
    let mut report = DiffReport::default();
    let mut touched: BTreeSet<String> = BTreeSet::new();
    let mut merged: BTreeMap<String, String> = BTreeMap::new();

    let names: BTreeSet<String> = baseline
        .keys()
        .chain(current.keys())
        .chain(fresh.keys())
        .cloned()
        .collect();

    for name in &names {
        let base = baseline.get(name);
        let human = current.get(name);
        let new = fresh.get(name);

        match (base, human, new) {
            (Some(base_value), Some(human_value), Some(fresh_value)) => {
                if normalize_token_value(human_value) == normalize_token_value(base_value) {
                    if normalize_token_value(fresh_value) != normalize_token_value(human_value) {
                        report.changed.push(ChangedToken {
                            name: name.clone(),
                            old_value: human_value.clone(),
                            new_value: fresh_value.clone(),
                        });
                        touched.insert(name.clone());
                    }
                    merged.insert(name.clone(), fresh_value.clone());
                } else if normalize_token_value(fresh_value) == normalize_token_value(base_value) {
                    report.preserved_overrides.push(PreservedOverride {
                        name: name.clone(),
                        baseline_value: base_value.clone(),
                        human_value: human_value.clone(),
                        fresh_value: fresh_value.clone(),
                    });
                    touched.insert(name.clone());
                    merged.insert(name.clone(), human_value.clone());
                } else if normalize_token_value(fresh_value) == normalize_token_value(human_value) {
                    // Both sides converged on the same value — nothing to do.
                    merged.insert(name.clone(), human_value.clone());
                } else {
                    report.conflicts.push(TokenConflict {
                        name: name.clone(),
                        baseline_value: base_value.clone(),
                        human_value: human_value.clone(),
                        fresh_value: fresh_value.clone(),
                    });
                    touched.insert(name.clone());
                    merged.insert(name.clone(), human_value.clone());
                }
            }
            (Some(_base_value), Some(human_value), None) => {
                if normalize_token_value(human_value) == normalize_token_value(_base_value) {
                    // Fresh dropped an untouched token: accept the removal.
                    report.removed.push((name.clone(), _base_value.clone()));
                    touched.insert(name.clone());
                } else {
                    // Human edited a token fresh removed: keep the edit.
                    report.preserved_overrides.push(PreservedOverride {
                        name: name.clone(),
                        baseline_value: _base_value.clone(),
                        human_value: human_value.clone(),
                        fresh_value: String::new(),
                    });
                    touched.insert(name.clone());
                    merged.insert(name.clone(), human_value.clone());
                }
            }
            (None, Some(human_value), Some(fresh_value)) => {
                // The human added a token that the fresh harvest now also has.
                if normalize_token_value(human_value) != normalize_token_value(fresh_value) {
                    report.conflicts.push(TokenConflict {
                        name: name.clone(),
                        baseline_value: String::new(),
                        human_value: human_value.clone(),
                        fresh_value: fresh_value.clone(),
                    });
                    touched.insert(name.clone());
                }
                merged.insert(name.clone(), human_value.clone());
            }
            (None, Some(human_value), None) => {
                // Human-only token: never destroyed by a re-extract.
                merged.insert(name.clone(), human_value.clone());
            }
            (Some(base_value), None, Some(fresh_value)) => {
                // The human deleted the token. Honour the deletion; only report
                // it when fresh simultaneously changed the value.
                if normalize_token_value(base_value) != normalize_token_value(fresh_value) {
                    report.conflicts.push(TokenConflict {
                        name: name.clone(),
                        baseline_value: base_value.clone(),
                        human_value: String::new(),
                        fresh_value: fresh_value.clone(),
                    });
                    touched.insert(name.clone());
                }
            }
            (Some(_base_value), None, None) => {
                // Deleted by both sides: nothing to merge.
            }
            (None, None, Some(fresh_value)) => {
                report.added.push((name.clone(), fresh_value.clone()));
                touched.insert(name.clone());
                merged.insert(name.clone(), fresh_value.clone());
            }
            (None, None, None) => {}
        }
    }

    report.unchanged_count = names.len().saturating_sub(touched.len());

    // Rename detection also applies to the three-way delta: a token fresh
    // dropped and a token fresh added with the same value/category are the
    // same token under a new name.
    let (removed, added, renamed) = detect_renames(report.removed, report.added);
    report.removed = removed;
    report.added = added;
    report.renamed = renamed;

    report.merged = merged;
    report
}

/// The tokens of the light theme, and what the dark theme changes.
pub type Themes<'a> = [&'a TokenMap; 2];

fn in_theme<'a>([light, dark]: Themes<'a>, is_dark: bool, name: &str) -> Option<&'a String> {
    let own = dark.get(name).filter(|_| is_dark);
    own.or_else(|| light.get(name))
}

/// The tokens that a value reads with `var()`. A string can hold the same
/// characters and reads nothing.
fn references(value: &str) -> impl Iterator<Item = &str> {
    let found = static_regex!(r#"(?i)"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|var\(\s*(--[^\s(),]+)"#)
        .captures_iter(value);
    found.filter_map(|found| found.get(1).map(|name| name.as_str()))
}

/// Merging goes name by name, so one side can drop a token that a token of the
/// other side reads. Such a token stays, with the value of the side that reads
/// it, and both reports say so.
///
/// Returns the tokens that read themselves once the two sides are together. No
/// value of either side is right for those, so a person has to choose.
pub fn keep_targets(
    [light, dark]: [&mut DiffReport; 2],
    current: Themes,
    fresh: Themes,
) -> Vec<String> {
    loop {
        let merged = [&light.merged, &dark.merged];
        let mut dropped: BTreeMap<String, bool> = BTreeMap::new();
        for (at, theme) in merged.into_iter().enumerate() {
            for (name, value) in theme {
                let is_own = current[at].get(name) == Some(value);
                let side = if is_own { current } else { fresh };
                for target in references(value) {
                    let gone = |is_dark| {
                        in_theme(side, is_dark, target).is_some()
                            && in_theme(merged, is_dark, target).is_none()
                    };
                    // What the light theme declares holds in the dark one as well.
                    if gone(true) || at == 0 && gone(false) {
                        dropped.entry(target.to_owned()).or_insert(is_own);
                    }
                }
            }
        }
        if dropped.is_empty() {
            break;
        }
        for (name, is_own) in dropped {
            let side = if is_own { current } else { fresh };
            for (report, theme) in [&mut *light, &mut *dark].into_iter().zip(side) {
                if let Some(value) = theme.get(&name) {
                    report.keep(&name, value, is_own);
                }
            }
        }
    }
    let known = circles(current);
    let mut found = circles([&light.merged, &dark.merged]);
    found.retain(|name| !known.contains(name));
    found.into_iter().collect()
}

/// The tokens that read themselves in one of the themes.
fn circles(themes: Themes) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for is_dark in [false, true] {
        let reads = |name: &str| {
            let value = in_theme(themes, is_dark, name);
            value.into_iter().flat_map(|value| references(value))
        };
        for name in themes[0].keys().chain(themes[1].keys()) {
            let mut seen = BTreeSet::new();
            let mut next: Vec<&str> = reads(name).collect();
            while let Some(target) = next.pop() {
                if seen.insert(target) {
                    next.extend(reads(target));
                }
            }
            if seen.contains(name.as_str()) {
                found.insert(name.clone());
            }
        }
    }
    found
}

impl DiffReport {
    /// Put a token back that the merge left out. It is the person's own, which
    /// the fresh side dropped or renamed, or else a fresh one, which the person
    /// deleted or has under another name.
    fn keep(&mut self, name: &str, value: &str, is_own: bool) {
        if self.merged.contains_key(name) {
            return;
        }
        self.merged.insert(name.to_owned(), value.to_owned());
        let renamed = self.renamed.iter().position(|token| match is_own {
            true => token.old_name == name,
            false => token.new_name == name,
        });
        let renamed = renamed.map(|at| self.renamed.remove(at));
        if is_own {
            self.removed.retain(|(removed, _)| removed != name);
            self.added
                .extend(renamed.map(|token| (token.new_name, token.value)));
            self.preserved_overrides.push(PreservedOverride {
                name: name.to_owned(),
                baseline_value: value.to_owned(),
                human_value: value.to_owned(),
                fresh_value: String::new(),
            });
        } else {
            let before = self.conflicts.len();
            self.conflicts.retain(|token| token.name != name);
            if renamed.is_none() && self.conflicts.len() == before {
                self.unchanged_count = self.unchanged_count.saturating_sub(1);
            }
            self.removed
                .extend(renamed.map(|token| (token.old_name, token.value)));
            self.added.push((name.to_owned(), value.to_owned()));
        }
        self.added.sort();
        self.removed.sort();
    }
}

/// A list of `(name, value)` token pairs.
type TokenPairs = Vec<(String, String)>;

/// Pair removed/added tokens that share a normalised value and a compatible
/// category, returning the leftovers plus the detected renames.
fn detect_renames(
    removed: TokenPairs,
    added: TokenPairs,
) -> (TokenPairs, TokenPairs, Vec<RenamedToken>) {
    let mut used_removed: BTreeSet<usize> = BTreeSet::new();
    let mut used_added: BTreeSet<usize> = BTreeSet::new();
    let mut renamed = Vec::new();

    for (removed_index, (old_name, old_value)) in removed.iter().enumerate() {
        let old_category = combined_category(old_name, old_value);
        let candidate = added
            .iter()
            .enumerate()
            .find_map(|(index, (new_name, new_value))| {
                if used_added.contains(&index) {
                    return None;
                }
                if normalize_token_value(new_value) != normalize_token_value(old_value) {
                    return None;
                }
                if !categories_compatible(old_category, combined_category(new_name, new_value)) {
                    return None;
                }
                Some((index, new_name.clone(), new_value.clone()))
            });

        if let Some((added_index, new_name, value)) = candidate {
            used_removed.insert(removed_index);
            used_added.insert(added_index);
            renamed.push(RenamedToken {
                old_name: old_name.clone(),
                new_name,
                value,
            });
        }
    }

    let removed = removed
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !used_removed.contains(index))
        .map(|(_, token)| token)
        .collect();
    let added = added
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !used_added.contains(index))
        .map(|(_, token)| token)
        .collect();

    (removed, added, renamed)
}

fn escape_markdown_cell(value: &str) -> String {
    value.replace('|', "\\|").replace('\n', " ")
}

/// Render a human-readable `RE-MELT.md` audit for a system.
pub fn render_diff_markdown(slug: &str, report: &DiffReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("# Re-melt audit — `{slug}`\n\n"));
    out.push_str(
        "> Non-destructive re-extract. Nothing was overwritten; review the delta below.\n\n",
    );

    out.push_str("## Summary\n\n");
    out.push_str("| Change | Count |\n|---|---|\n");
    out.push_str(&format!("| Added | {} |\n", report.added.len()));
    out.push_str(&format!("| Removed | {} |\n", report.removed.len()));
    out.push_str(&format!("| Changed | {} |\n", report.changed.len()));
    out.push_str(&format!("| Renamed | {} |\n", report.renamed.len()));
    out.push_str(&format!(
        "| Human overrides preserved | {} |\n",
        report.preserved_overrides.len()
    ));
    out.push_str(&format!("| Conflicts | {} |\n", report.conflicts.len()));
    out.push_str(&format!("| Unchanged | {} |\n", report.unchanged_count));

    if !report.added.is_empty() {
        out.push_str("\n## Added\n\n| Token | Value |\n|---|---|\n");
        for (name, value) in &report.added {
            out.push_str(&format!(
                "| `{}` | `{}` |\n",
                escape_markdown_cell(name),
                escape_markdown_cell(value)
            ));
        }
    }

    if !report.removed.is_empty() {
        out.push_str("\n## Removed\n\n| Token | Old value |\n|---|---|\n");
        for (name, value) in &report.removed {
            out.push_str(&format!(
                "| `{}` | `{}` |\n",
                escape_markdown_cell(name),
                escape_markdown_cell(value)
            ));
        }
    }

    if !report.changed.is_empty() {
        out.push_str("\n## Changed\n\n| Token | Old value | New value |\n|---|---|---|\n");
        for change in &report.changed {
            out.push_str(&format!(
                "| `{}` | `{}` | `{}` |\n",
                escape_markdown_cell(&change.name),
                escape_markdown_cell(&change.old_value),
                escape_markdown_cell(&change.new_value)
            ));
        }
    }

    if !report.renamed.is_empty() {
        out.push_str("\n## Renamed\n\n| Old name | New name | Value |\n|---|---|---|\n");
        for rename in &report.renamed {
            out.push_str(&format!(
                "| `{}` | `{}` | `{}` |\n",
                escape_markdown_cell(&rename.old_name),
                escape_markdown_cell(&rename.new_name),
                escape_markdown_cell(&rename.value)
            ));
        }
    }

    if !report.preserved_overrides.is_empty() {
        out.push_str(
            "\n## Human overrides preserved\n\n\
             These tokens were hand-edited and the fresh harvest did not change them.\n\n\
             | Token | Baseline | Human | Fresh |\n|---|---|---|---|\n",
        );
        for kept in &report.preserved_overrides {
            out.push_str(&format!(
                "| `{}` | `{}` | **`{}`** | `{}` |\n",
                escape_markdown_cell(&kept.name),
                escape_markdown_cell(&kept.baseline_value),
                escape_markdown_cell(&kept.human_value),
                escape_markdown_cell(&kept.fresh_value)
            ));
        }
    }

    if !report.conflicts.is_empty() {
        out.push_str(
            "\n## Conflicts\n\n\
             Both the human and the fresh harvest changed these tokens. The human value is\n\
             kept by default; re-run with `--force` to accept the fresh value.\n\n\
             | Token | Baseline | Human (kept) | Fresh |\n|---|---|---|---|\n",
        );
        for conflict in &report.conflicts {
            out.push_str(&format!(
                "| `{}` | `{}` | **`{}`** | `{}` |\n",
                escape_markdown_cell(&conflict.name),
                escape_markdown_cell(&conflict.baseline_value),
                escape_markdown_cell(&conflict.human_value),
                escape_markdown_cell(&conflict.fresh_value)
            ));
        }
    }

    out
}

/// Compact one-line summary for the CLI (and `--json`-adjacent logging).
pub fn render_diff_summary(report: &DiffReport) -> String {
    format!(
        "diff: {} added · {} removed · {} changed · {} renamed · {} preserved · {} conflicts · {} unchanged",
        report.added.len(),
        report.removed.len(),
        report.changed.len(),
        report.renamed.len(),
        report.preserved_overrides.len(),
        report.conflicts.len(),
        report.unchanged_count
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> TokenMap {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect()
    }

    #[test]
    fn a_token_that_the_other_side_reads_stays() {
        let none = TokenMap::new();
        let merge = |base: &TokenMap, current: Themes, fresh: Themes| {
            let mut light = diff_three_way(base, current[0], fresh[0]);
            let mut dark = diff_three_way(&none, current[1], fresh[1]);
            let circles = keep_targets([&mut light, &mut dark], current, fresh);
            (light, dark, circles)
        };
        // The file drops one token and renames another, and both are in use.
        let base = map(&[("--color-a", "red"), ("--color-b", "blue")]);
        let own = map(&[
            ("--color-a", "red"),
            ("--color-b", "blue"),
            ("--mine", "1px solid var( --color-a )"),
            ("--other", "var(--color-b, var(--color-gone))"),
            ("--text", "'var(--color-c)'"),
        ]);
        let fresh = map(&[("--color-new", "blue"), ("--color-c", "tan")]);
        let (light, _, circles) = merge(&base, [&own, &none], [&fresh, &none]);
        let mut expected = own.clone();
        expected.extend(fresh.clone());
        assert_eq!(light.merged, expected);
        assert!(light.removed.is_empty() && light.renamed.is_empty());
        assert_eq!(light.added.len(), 2);
        assert_eq!(light.preserved_overrides.len(), 2);
        assert!(circles.is_empty());

        // A token that only the dark theme has comes back there.
        let own = map(&[("--mine", "var(--color-a)")]);
        let glow = map(&[("--color-a", "red")]);
        let mut light = diff_three_way(&none, &own, &none);
        let mut dark = diff_three_way(&glow, &glow, &none);
        keep_targets([&mut light, &mut dark], [&own, &glow], [&none, &none]);
        assert_eq!((light.merged, dark.merged), (own, glow));
    }

    #[test]
    fn tokens_that_end_up_in_a_circle_are_named() {
        let none = TokenMap::new();
        let base = map(&[("--a", "red"), ("--b", "blue"), ("--c", "tan")]);
        let own = map(&[("--a", "var(--b)"), ("--b", "blue"), ("--c", "var(--a)")]);
        let turned = map(&[("--a", "red"), ("--b", "var(--a)"), ("--c", "tan")]);
        let mut light = diff_three_way(&base, &own, &turned);
        let found = keep_targets(
            [&mut light, &mut DiffReport::default()],
            [&own, &none],
            [&turned, &none],
        );
        assert_eq!(found, ["--a", "--b"], "`--c` only leads to it");

        // Only the dark theme goes in a circle, and it is news only once.
        let dark = map(&[("--b", "var(--a)")]);
        for (current, names) in [([&own, &none], vec!["--a", "--b"]), ([&own, &dark], vec![])] {
            let mut light = diff_three_way(&base, &own, &base);
            let mut in_dark = diff_three_way(&none, current[1], &dark);
            let found = keep_targets([&mut light, &mut in_dark], current, [&base, &dark]);
            assert_eq!(found, names);
        }
    }

    #[test]
    fn two_way_detects_added_removed_changed() {
        let current = map(&[
            ("--color-bg", "#ffffff"),
            ("--color-ink", "#111111"),
            ("--space-4", "16px"),
        ]);
        let fresh = map(&[
            ("--color-bg", "#fafafa"),
            ("--color-ink", "#111111"),
            ("--color-accent", "#ff0000"),
        ]);

        let report = diff_two_way(&current, &fresh);

        assert_eq!(
            report.added,
            vec![("--color-accent".to_string(), "#ff0000".to_string())]
        );
        assert_eq!(
            report.removed,
            vec![("--space-4".to_string(), "16px".to_string())]
        );
        assert_eq!(report.changed.len(), 1);
        assert_eq!(report.changed[0].name, "--color-bg");
        assert_eq!(report.changed[0].old_value, "#ffffff");
        assert_eq!(report.changed[0].new_value, "#fafafa");
        assert_eq!(report.unchanged_count, 1);

        // Non-destructive by default: current values and names survive.
        assert_eq!(report.merged["--color-bg"], "#ffffff");
        assert_eq!(report.merged["--space-4"], "16px");
        assert_eq!(report.merged["--color-accent"], "#ff0000");
    }

    #[test]
    fn two_way_detects_rename_by_value_and_category() {
        let current = map(&[("--ink-primary", "#112233"), ("--space-2", "8px")]);
        let fresh = map(&[("--color-text-primary", "#112233"), ("--space-2", "8px")]);

        let report = diff_two_way(&current, &fresh);

        assert_eq!(report.renamed.len(), 1);
        let rename = &report.renamed[0];
        assert_eq!(rename.old_name, "--ink-primary");
        assert_eq!(rename.new_name, "--color-text-primary");
        assert_eq!(rename.value, "#112233");
        assert!(report.added.is_empty());
        assert!(report.removed.is_empty());
        // The human-facing name is preserved in the merged set.
        assert!(report.merged.contains_key("--ink-primary"));
        assert!(!report.merged.contains_key("--color-text-primary"));
    }

    #[test]
    fn rename_requires_compatible_category() {
        let current = map(&[("--space-tight", "4px")]);
        let fresh = map(&[("--radius-tight", "4px")]);

        let report = diff_two_way(&current, &fresh);

        assert!(report.renamed.is_empty());
        assert_eq!(report.added.len(), 1);
        assert_eq!(report.removed.len(), 1);
    }

    #[test]
    fn two_way_ignores_whitespace_and_hex_case() {
        let current = map(&[("--color-bg", "#FFFFFF"), ("--spacing-4", "16px")]);
        let fresh = map(&[("--color-bg", "#ffffff"), ("--spacing-4", "16px ")]);

        let report = diff_two_way(&current, &fresh);

        assert!(report.changed.is_empty());
        assert_eq!(report.unchanged_count, 2);
    }

    #[test]
    fn three_way_applies_fresh_when_human_unchanged() {
        let baseline = map(&[("--color-bg", "#ffffff")]);
        let current = map(&[("--color-bg", "#ffffff")]);
        let fresh = map(&[("--color-bg", "#f5f5f5")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert_eq!(report.changed.len(), 1);
        assert!(report.conflicts.is_empty());
        assert!(report.preserved_overrides.is_empty());
        assert_eq!(report.merged["--color-bg"], "#f5f5f5");
    }

    #[test]
    fn three_way_detects_rename_of_untouched_token() {
        let baseline = map(&[("--ink-primary", "#112233"), ("--space-4", "16px")]);
        let current = baseline.clone();
        let fresh = map(&[("--color-text-primary", "#112233"), ("--space-4", "16px")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert_eq!(report.renamed.len(), 1);
        assert_eq!(report.renamed[0].old_name, "--ink-primary");
        assert_eq!(report.renamed[0].new_name, "--color-text-primary");
        assert!(report.added.is_empty());
        assert!(report.removed.is_empty());
        assert_eq!(report.merged["--color-text-primary"], "#112233");
        assert!(!report.merged.contains_key("--ink-primary"));
    }

    #[test]
    fn three_way_preserves_human_override_when_fresh_matches_baseline() {
        let baseline = map(&[("--color-bg", "#ffffff")]);
        let current = map(&[("--color-bg", "#fffffe")]);
        let fresh = map(&[("--color-bg", "#ffffff")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert_eq!(report.preserved_overrides.len(), 1);
        let kept = &report.preserved_overrides[0];
        assert_eq!(kept.name, "--color-bg");
        assert_eq!(kept.baseline_value, "#ffffff");
        assert_eq!(kept.human_value, "#fffffe");
        assert_eq!(kept.fresh_value, "#ffffff");
        assert_eq!(report.merged["--color-bg"], "#fffffe");
        assert!(report.changed.is_empty());
    }

    #[test]
    fn three_way_surfaces_conflict_and_keeps_human_value() {
        let baseline = map(&[("--radius-lg", "8px")]);
        let current = map(&[("--radius-lg", "10px")]);
        let fresh = map(&[("--radius-lg", "12px")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert_eq!(report.conflicts.len(), 1);
        let conflict = &report.conflicts[0];
        assert_eq!(conflict.name, "--radius-lg");
        assert_eq!(conflict.baseline_value, "8px");
        assert_eq!(conflict.human_value, "10px");
        assert_eq!(conflict.fresh_value, "12px");
        assert_eq!(report.merged["--radius-lg"], "10px");
    }

    #[test]
    fn three_way_adds_fresh_tokens_and_keeps_human_only_tokens() {
        let baseline = map(&[("--space-4", "16px")]);
        let current = map(&[("--space-4", "16px"), ("--brand-loved", "#abcdef")]);
        let fresh = map(&[("--color-new", "#123456")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert_eq!(
            report.added,
            vec![("--color-new".to_string(), "#123456".to_string())]
        );
        assert_eq!(
            report.removed,
            vec![("--space-4".to_string(), "16px".to_string())]
        );
        assert_eq!(report.merged["--brand-loved"], "#abcdef");
        assert_eq!(report.merged["--color-new"], "#123456");
        assert!(!report.merged.contains_key("--space-4"));
    }

    #[test]
    fn three_way_honours_human_deletion() {
        let baseline = map(&[("--color-legacy", "#000000")]);
        let current = map(&[]);
        let fresh = map(&[("--color-legacy", "#000000")]);

        let report = diff_three_way(&baseline, &current, &fresh);

        assert!(report.merged.is_empty());
        assert_eq!(report.conflicts.len(), 0);
    }

    #[test]
    fn markdown_renders_all_sections() {
        let baseline = map(&[
            ("--color-bg", "#ffffff"),
            ("--radius-lg", "8px"),
            ("--space-4", "16px"),
        ]);
        let current = map(&[
            ("--color-bg", "#fffffe"),
            ("--radius-lg", "10px"),
            ("--space-4", "16px"),
        ]);
        let fresh = map(&[
            ("--color-bg", "#ffffff"),
            ("--radius-lg", "12px"),
            ("--color-accent", "#ff0000"),
            ("--ink-primary", "#111111"),
        ]);

        let report = diff_three_way(&baseline, &current, &fresh);
        let markdown = render_diff_markdown("acme", &report);

        assert!(markdown.starts_with("# Re-melt audit — `acme`"));
        assert!(markdown.contains("## Added"));
        assert!(markdown.contains("--color-accent"));
        assert!(markdown.contains("## Human overrides preserved"));
        assert!(markdown.contains("--color-bg"));
        assert!(markdown.contains("## Conflicts"));
        assert!(markdown.contains("--radius-lg"));

        let summary = render_diff_summary(&report);
        assert!(summary.starts_with("diff: "));
        assert!(summary.contains("2 added"));
        assert!(summary.contains("1 conflicts"));
    }

    #[test]
    fn changes_flattens_report() {
        let current = map(&[("--color-a", "#111111")]);
        let fresh = map(&[("--color-b", "#111111"), ("--color-c", "#222222")]);
        let report = diff_two_way(&current, &fresh);
        let changes = report.changes();
        assert!(changes
            .iter()
            .any(|change| matches!(change, TokenChange::Renamed { .. })));
        assert!(changes
            .iter()
            .any(|change| matches!(change, TokenChange::Added { .. })));
        assert_eq!(change_count_matches(&report), changes.len());
    }

    fn change_count_matches(report: &DiffReport) -> usize {
        report.change_count()
    }
}
