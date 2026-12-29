//! Component recipes: the parts a design system is built from.
//!
//! A system may ship `components/` next to its tokens:
//!
//! ```text
//! components/
//! ├── components.yaml   # manifest (this module's [`ComponentManifest`])
//! ├── button.css        # recipe CSS: classes + states, values only via var(--token)
//! └── button.html       # specimen fragment: every variant × size × state, frozen
//! ```
//!
//! A recipe is plain HTML/CSS taken from the system's real component source,
//! so single-file artifacts can reuse the real parts instead of rebuilding them.
//! `code`/`import` say what to use in application code.
//!
//! Pure: no filesystem access. The store reads the files and hands them over.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Helper classes a specimen may use for layout. The style guide styles them;
/// recipes must not.
pub const SPECIMEN_ROW_CLASS: &str = "loom-specimen-row";
pub const SPECIMEN_LABEL_CLASS: &str = "loom-specimen-label";

/// `components/components.yaml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentManifest {
    #[serde(default = "default_version")]
    pub version: u32,
    /// Class prefix every recipe uses (e.g. `fui`), informational.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Token painted behind specimens in the style guide (e.g. `--surface-base`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<String>,
    /// Where the recipes were taken from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ComponentSource>,
    #[serde(default)]
    pub components: Vec<ComponentSpec>,
}

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
}

/// What a recipe is for. An agent starts a screen from a page recipe and fills
/// it with components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// A part inside a page, such as a button.
    #[default]
    Component,
    /// The page around the parts, such as a shell, a header or a form.
    Page,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Component => "component",
            Self::Page => "page",
        }
    }

    fn is_component(&self) -> bool {
        *self == Self::Component
    }
}

/// One recipe's metadata. Files are `<name>.css` and `<name>.html`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentSpec {
    pub name: String,
    #[serde(default, skip_serializing_if = "Level::is_component")]
    pub level: Level,
    pub title: String,
    /// The first sentence is the rule an agent reads before using it.
    pub summary: String,
    /// Path of the real component in the source repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// How application code imports the real component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    /// Canonical application-code usage of the real component.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Root class of the recipe (e.g. `fui-button`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A recipe with its files loaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub spec: ComponentSpec,
    pub css: String,
    pub html: String,
}

/// Every recipe a system ships, in manifest order.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentSet {
    pub manifest: ComponentManifest,
    pub components: Vec<Component>,
}

impl ComponentSet {
    pub fn get(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.spec.name == name)
    }

    pub fn names(&self) -> Vec<&str> {
        self.components
            .iter()
            .map(|c| c.spec.name.as_str())
            .collect()
    }

    /// The recipes of one level, in manifest order.
    pub fn at(&self, level: Level) -> impl Iterator<Item = &Component> {
        self.components
            .iter()
            .filter(move |c| c.spec.level == level)
    }

    /// All recipe CSS in manifest order, each block headed by its name.
    pub fn bundle_css(&self) -> String {
        let mut out = String::new();
        for component in &self.components {
            out.push_str(&format!(
                "/* --- component: {} --- */\n",
                sanitize_comment(&component.spec.name)
            ));
            out.push_str(component.css.trim_end());
            out.push_str("\n\n");
        }
        out
    }
}

/// A component name doubles as a file stem.
pub fn is_valid_component_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Schema checks the YAML parser cannot express. Returns every problem found.
pub fn validate_manifest(manifest: &ComponentManifest) -> Vec<String> {
    let mut problems = Vec::new();
    if manifest.version != 1 {
        problems.push(format!(
            "unsupported components manifest version {} (expected 1)",
            manifest.version
        ));
    }
    if let Some(canvas) = &manifest.canvas {
        if !crate::core::styleguide::is_safe_var_name(canvas) {
            problems.push(format!(
                "`canvas` must be a custom property name such as `--surface-base`, got `{canvas}`"
            ));
        }
    }
    let mut seen = BTreeSet::new();
    for (i, spec) in manifest.components.iter().enumerate() {
        let at = format!("components[{i}]");
        if !is_valid_component_name(&spec.name) {
            problems.push(format!(
                "{at}.name `{}` must be lowercase letters, digits and `-`",
                spec.name
            ));
        } else if !seen.insert(spec.name.as_str()) {
            problems.push(format!("{at}.name `{}` is declared twice", spec.name));
        }
        if spec.title.trim().is_empty() {
            problems.push(format!("{at}.title is empty"));
        }
        if spec.summary.trim().is_empty() {
            problems.push(format!("{at}.summary is empty"));
        }
        if let Some(root) = &spec.root {
            let ok = !root.is_empty()
                && root
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !ok {
                problems.push(format!(
                    "{at}.root `{root}` must be a bare class name (no dot)"
                ));
            }
        }
    }
    problems
}

/// The first sentence of a summary: what an agent must read before use.
pub fn first_sentence(text: &str) -> &str {
    let text = text.trim();
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if matches!(b, b'.' | b'!' | b'?')
            && bytes
                .get(i + 1)
                .is_none_or(|next| next.is_ascii_whitespace())
        {
            return &text[..=i];
        }
    }
    text
}

fn sanitize_comment(text: &str) -> String {
    text.replace("*/", "* /")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str) -> ComponentSpec {
        ComponentSpec {
            name: name.to_string(),
            title: "Button".to_string(),
            summary: "Use for actions. More detail.".to_string(),
            ..Default::default()
        }
    }

    fn manifest(components: Vec<ComponentSpec>) -> ComponentManifest {
        ComponentManifest {
            version: 1,
            prefix: None,
            canvas: None,
            source: None,
            components,
        }
    }

    #[test]
    fn names_are_file_stems() {
        assert!(is_valid_component_name("button"));
        assert!(is_valid_component_name("text-input"));
        assert!(!is_valid_component_name("Button"));
        assert!(!is_valid_component_name("-x"));
        assert!(!is_valid_component_name("../x"));
        assert!(!is_valid_component_name(""));
    }

    #[test]
    fn validation_reports_every_problem() {
        let mut bad = spec("Bad Name");
        bad.root = Some(".fui-x".to_string());
        let mut m = manifest(vec![spec("button"), spec("button"), bad]);
        m.version = 2;
        m.canvas = Some("surface".to_string());
        let problems = validate_manifest(&m);
        assert_eq!(problems.len(), 5, "{problems:?}");
        assert!(validate_manifest(&manifest(vec![spec("button")])).is_empty());
    }

    #[test]
    fn first_sentence_stops_at_terminal_punctuation() {
        assert_eq!(first_sentence("Use for actions. More."), "Use for actions.");
        assert_eq!(first_sentence("v1.2 is fine. Next."), "v1.2 is fine.");
        assert_eq!(first_sentence("No period"), "No period");
    }

    #[test]
    fn bundle_keeps_manifest_order() {
        let set = ComponentSet {
            manifest: manifest(vec![spec("b"), spec("a")]),
            components: vec![
                Component {
                    spec: spec("b"),
                    css: ".b{}".into(),
                    html: String::new(),
                },
                Component {
                    spec: spec("a"),
                    css: ".a{}\n".into(),
                    html: String::new(),
                },
            ],
        };
        let css = set.bundle_css();
        assert!(css.find(".b{}").unwrap() < css.find(".a{}").unwrap());
        assert!(css.contains("/* --- component: a --- */"));
        assert_eq!(set.names(), vec!["b", "a"]);
    }
}
