//! Typed YAML schemas for `~/.loom/loom.yaml` and
//! `~/.loom/systems/<slug>/loom.yaml`.
//!
//! Deserialization goes through [`serde_path_to_error`] so config mistakes
//! report the exact YAML field path (e.g. `check.mode`) instead of a vague
//! "invalid type" message.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::config::merge;
use crate::error::{LoomError, Result};

/// Current on-disk schema version. Bump only with a migration.
pub const CONFIG_VERSION: u32 = 1;

fn default_version() -> u32 {
    CONFIG_VERSION
}

fn default_root_em_px() -> f64 {
    16.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewerMode {
    /// `lavish` was an earlier viewer; configs that still name it open in the
    /// browser.
    #[default]
    #[serde(alias = "lavish")]
    Browser,
    Ask,
}

impl ViewerMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Ask => "ask",
        }
    }
}

impl fmt::Display for ViewerMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ViewerMode {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "browser" | "lavish" => Ok(Self::Browser),
            "ask" => Ok(Self::Ask),
            other => Err(format!(
                "unknown viewer mode '{other}' (expected browser or ask)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckMode {
    #[default]
    Strict,
    Lenient,
}

impl CheckMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Lenient => "lenient",
        }
    }
}

impl fmt::Display for CheckMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CheckMode {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "strict" => Ok(Self::Strict),
            "lenient" => Ok(Self::Lenient),
            other => Err(format!(
                "unknown check mode '{other}' (expected strict or lenient)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceType {
    Url,
    Code,
    Import,
    #[default]
    Manual,
}

impl SourceType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::Code => "code",
            Self::Import => "import",
            Self::Manual => "manual",
        }
    }
}

impl fmt::Display for SourceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for SourceType {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "url" => Ok(Self::Url),
            "code" => Ok(Self::Code),
            "import" => Ok(Self::Import),
            "manual" => Ok(Self::Manual),
            other => Err(format!(
                "unknown source type '{other}' (expected url, code, import, or manual)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternScope {
    #[default]
    Html,
    Css,
    All,
}

impl PatternScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Css => "css",
            Self::All => "all",
        }
    }

    /// Scope of a pattern rule, resolving `None` to the documented default.
    pub fn resolved(scope: Option<Self>) -> Self {
        scope.unwrap_or_default()
    }
}

impl fmt::Display for PatternScope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PatternScope {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "html" => Ok(Self::Html),
            "css" => Ok(Self::Css),
            "all" => Ok(Self::All),
            other => Err(format!(
                "unknown pattern scope '{other}' (expected html, css, or all)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleLayer {
    BuiltIn,
    Global,
    System,
}

impl RuleLayer {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BuiltIn => "builtin",
            Self::Global => "global",
            Self::System => "system",
        }
    }
}

impl fmt::Display for RuleLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RulePolarity {
    Do,
    Dont,
}

impl RulePolarity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Do => "do",
            Self::Dont => "dont",
        }
    }
}

impl fmt::Display for RulePolarity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single deterministic or guidance rule as authored in YAML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// Stable identifier used for overrides and `rules.disable`.
    pub id: String,
    #[serde(default)]
    pub text: String,
    /// When present the rule is deterministic and runs inside `loom check`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enforce: Option<EnforceRule>,
    /// Set on rules returned by the merger; never authored in YAML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_layer: Option<RuleLayer>,
}

impl Rule {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            enforce: None,
            source_layer: None,
        }
    }

    pub fn with_enforce(mut self, enforce: EnforceRule) -> Self {
        self.enforce = Some(enforce);
        self
    }

    /// Guidance rules have no machine enforcement and are injected into
    /// `loom context` for agents/critics to read.
    pub fn is_guidance(&self) -> bool {
        self.enforce.is_none()
    }

    pub fn is_deterministic(&self) -> bool {
        self.enforce.is_some()
    }
}

/// Machine-checkable rule kinds. Internally tagged by `kind` with snake_case
/// names so YAML stays terse:
///
/// ```yaml
/// enforce: { kind: require_css_value, prop: font-variant-numeric, pattern: tabular-nums }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EnforceRule {
    ForbidPattern {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<PatternScope>,
        pattern: String,
    },
    RequirePattern {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<PatternScope>,
        pattern: String,
    },
    RequireCssProp {
        prop: String,
    },
    RequireCssValue {
        prop: String,
        pattern: String,
    },
    ForbidCssProp {
        prop: String,
    },
    MaxGaps {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colors: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lengths: Option<usize>,
    },
    RequireLegendSync,
}

impl EnforceRule {
    /// Short kind name, matching the YAML `kind:` tag.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::ForbidPattern { .. } => "forbid_pattern",
            Self::RequirePattern { .. } => "require_pattern",
            Self::RequireCssProp { .. } => "require_css_prop",
            Self::RequireCssValue { .. } => "require_css_value",
            Self::ForbidCssProp { .. } => "forbid_css_prop",
            Self::MaxGaps { .. } => "max_gaps",
            Self::RequireLegendSync => "require_legend_sync",
        }
    }
}

/// Rules authored in the global `loom.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    #[serde(rename = "do", default)]
    pub do_rules: Vec<Rule>,
    #[serde(rename = "dont", default)]
    pub dont_rules: Vec<Rule>,
}

impl RuleSet {
    pub fn is_empty(&self) -> bool {
        self.do_rules.is_empty() && self.dont_rules.is_empty()
    }

    /// All rules in declaration order: Do first, then Don't.
    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.do_rules.iter().chain(self.dont_rules.iter())
    }
}

/// Rules authored in a system `loom.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemRuleSet {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disable: Vec<String>,
    #[serde(rename = "do", default)]
    pub do_rules: Vec<Rule>,
    #[serde(rename = "dont", default)]
    pub dont_rules: Vec<Rule>,
}

impl SystemRuleSet {
    pub fn is_empty(&self) -> bool {
        self.disable.is_empty() && self.do_rules.is_empty() && self.dont_rules.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Rule> {
        self.do_rules.iter().chain(self.dont_rules.iter())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewerConfig {
    #[serde(default)]
    pub default: ViewerMode,
    /// The `lavish` block that older configs carry. It is read so
    /// those configs still load, never written back, and `loom doctor` asks
    /// for it to be removed.
    #[serde(default, rename = "lavish", skip_serializing)]
    pub legacy_lavish: Option<serde_yaml_ng::Value>,
}

impl Default for ViewerConfig {
    fn default() -> Self {
        Self {
            default: ViewerMode::Browser,
            legacy_lavish: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckConfig {
    #[serde(default)]
    pub mode: CheckMode,
    #[serde(default = "default_root_em_px")]
    pub root_em_px: f64,
}

impl Default for CheckConfig {
    fn default() -> Self {
        Self {
            mode: CheckMode::Strict,
            root_em_px: default_root_em_px(),
        }
    }
}

/// `~/.loom/loom.yaml` — the global source of truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlobalConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub viewer: ViewerConfig,
    #[serde(default)]
    pub check: CheckConfig,
    /// Canonical repo directory path -> system slug.
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
    #[serde(default)]
    pub rules: RuleSet,
}

impl Default for GlobalConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            viewer: ViewerConfig::default(),
            check: CheckConfig::default(),
            bindings: BTreeMap::new(),
            rules: RuleSet::default(),
        }
    }
}

impl GlobalConfig {
    /// Validate version, numeric ranges, and rule ids/patterns.
    pub fn validate(&self) -> Result<()> {
        if self.version != CONFIG_VERSION {
            return Err(LoomError::config(
                format!(
                    "unsupported config version {} (expected {})",
                    self.version, CONFIG_VERSION
                ),
                format!("Set `version: {CONFIG_VERSION}` in ~/.loom/loom.yaml or upgrade loom."),
            ));
        }
        if !self.check.root_em_px.is_finite() || self.check.root_em_px <= 0.0 {
            return Err(LoomError::config(
                format!(
                    "check.root_em_px must be a positive number (got {})",
                    self.check.root_em_px
                ),
                "Set `check.root_em_px` to a positive value such as `16` in ~/.loom/loom.yaml.",
            ));
        }
        merge::validate_rule_set(&self.rules, RuleLayer::Global)?;
        Ok(())
    }

    pub fn from_yaml_str(text: &str, source: &str) -> Result<Self> {
        let cfg: Self = deserialize_yaml(text, source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_yaml_string(&self) -> Result<String> {
        self.validate()?;
        serialize_yaml(self, "global config")
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceProvenance {
    #[serde(rename = "type", default)]
    pub source_type: SourceType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extracted_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemViewerOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<ViewerMode>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemCheckOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<CheckMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_em_px: Option<f64>,
}

/// `~/.loom/systems/<slug>/loom.yaml` — the per-system source of truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SystemConfig {
    #[serde(default = "default_version")]
    pub version: u32,
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub source: SourceProvenance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewer: Option<SystemViewerOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<SystemCheckOverride>,
    #[serde(default)]
    pub rules: SystemRuleSet,
}

impl SystemConfig {
    pub fn new(slug: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            version: CONFIG_VERSION,
            slug: slug.into(),
            name: name.into(),
            description: None,
            source: SourceProvenance::default(),
            viewer: None,
            check: None,
            rules: SystemRuleSet::default(),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != CONFIG_VERSION {
            return Err(LoomError::config(
                format!(
                    "unsupported system config version {} (expected {}) for `{}`",
                    self.version, CONFIG_VERSION, self.slug
                ),
                format!(
                    "Set `version: {CONFIG_VERSION}` in ~/.loom/systems/{}/loom.yaml or upgrade loom.",
                    self.slug
                ),
            ));
        }
        crate::store::validate_slug(&self.slug).map_err(|_| {
            LoomError::config(
                format!("invalid system slug `{}`", self.slug),
                "Use lowercase ASCII letters, digits, and hyphens (1-64 characters).",
            )
        })?;
        if let Some(check) = &self.check {
            if let Some(px) = check.root_em_px {
                if !px.is_finite() || px <= 0.0 {
                    return Err(LoomError::config(
                        format!("system `{}` has invalid check.root_em_px: {px}", self.slug),
                        "Set `check.root_em_px` to a positive value such as `16`.",
                    ));
                }
            }
        }
        merge::validate_system_rule_set(&self.rules, RuleLayer::System)?;
        Ok(())
    }

    pub fn from_yaml_str(text: &str, source: &str) -> Result<Self> {
        let cfg: Self = deserialize_yaml(text, source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_yaml_string(&self) -> Result<String> {
        self.validate()?;
        serialize_yaml(self, "system config")
    }

    /// Effective viewer mode for this system (falls back to the global mode).
    pub fn viewer_mode(&self, global: &GlobalConfig) -> ViewerMode {
        self.viewer
            .as_ref()
            .and_then(|v| v.default)
            .unwrap_or(global.viewer.default)
    }

    /// Effective check mode for this system (falls back to the global mode).
    pub fn check_mode(&self, global: &GlobalConfig) -> CheckMode {
        self.check
            .as_ref()
            .and_then(|c| c.mode)
            .unwrap_or(global.check.mode)
    }

    /// Effective root em size for this system (falls back to the global value).
    pub fn root_em_px(&self, global: &GlobalConfig) -> f64 {
        self.check
            .as_ref()
            .and_then(|c| c.root_em_px)
            .unwrap_or(global.check.root_em_px)
    }
}

/// Deserialize YAML, reporting the failing field path in the error message.
pub fn deserialize_yaml<T: DeserializeOwned>(text: &str, source: &str) -> Result<T> {
    let deserializer = serde_yaml_ng::Deserializer::from_str(text);
    match serde_path_to_error::deserialize::<_, T>(deserializer) {
        Ok(value) => Ok(value),
        Err(err) => {
            let field_path = err.path().to_string();
            let inner = err.into_inner();
            let message = if field_path.is_empty() {
                format!("invalid YAML in {source}: {inner}")
            } else {
                format!("invalid YAML in {source} at `{field_path}`: {inner}")
            };
            let fix = if field_path.is_empty() {
                format!("Fix the YAML in {source} and run `loom doctor`.")
            } else {
                format!(
                    "Fix `{field_path}` in {source} (see `loom doctor` for the expected schema; set `version: {CONFIG_VERSION}`)."
                )
            };
            Err(LoomError::config(message, fix))
        }
    }
}

/// Serialize a config value to YAML, mapping failures to a config error.
pub fn serialize_yaml<T: Serialize>(value: &T, what: &str) -> Result<String> {
    serde_yaml_ng::to_string(value).map_err(|err| {
        LoomError::config(
            format!("failed to serialize {what}: {err}"),
            "This is a loom bug — please report it with the config that triggered it.",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::exit_code;

    #[test]
    fn global_defaults_are_locked() {
        let cfg = GlobalConfig::default();
        assert_eq!(cfg.version, 1);
        assert_eq!(cfg.viewer.default, ViewerMode::Browser);
        assert!(cfg.viewer.legacy_lavish.is_none());
        assert_eq!(cfg.check.mode, CheckMode::Strict);
        assert_eq!(cfg.check.root_em_px, 16.0);
        assert!(cfg.bindings.is_empty());
        assert!(cfg.rules.is_empty());
        cfg.validate().expect("defaults are valid");
    }

    #[test]
    fn missing_fields_get_defaults() {
        let cfg = GlobalConfig::from_yaml_str("version: 1\n", "<test>").unwrap();
        assert_eq!(cfg.viewer.default, ViewerMode::Browser);
        assert_eq!(cfg.check.mode, CheckMode::Strict);
        assert_eq!(cfg.check.root_em_px, 16.0);

        let sys = SystemConfig::from_yaml_str("slug: penny\nname: Penny\n", "<test>").unwrap();
        assert_eq!(sys.source.source_type, SourceType::Manual);
        assert!(sys.rules.do_rules.is_empty());
    }

    #[test]
    fn configs_from_before_0_4_still_load() {
        let text = "version: 1\nviewer:\n  default: lavish\n  lavish: { bin: npx, args: [\"-y\", \"lavish-axi@0.1.98\"] }\n";
        let cfg = GlobalConfig::from_yaml_str(text, "<test>").unwrap();
        assert_eq!(cfg.viewer.default, ViewerMode::Browser);
        assert!(cfg.viewer.legacy_lavish.is_some());
        let written = serde_yaml_ng::to_string(&cfg).unwrap();
        assert!(!written.contains("lavish"), "{written}");
        assert_eq!("lavish".parse::<ViewerMode>(), Ok(ViewerMode::Browser));
    }

    #[test]
    fn global_yaml_roundtrip() {
        let text = r#"
version: 1
viewer:
  default: ask
check:
  mode: lenient
  root_em_px: 18
bindings:
  /Users/you/projects/penny: penny
rules:
  do:
    - id: plain-html-zero-build
      text: "Single-file plain HTML with inline CSS and inline SVG; no external CDNs."
      enforce: { kind: forbid_pattern, scope: html, pattern: "<script[^>]+src=|cdn\\.tailwindcss|unpkg\\.com" }
    - id: legend-required-for-gaps
      text: "Every /* gap: ... */ value must appear in the visible legend."
      enforce: { kind: require_legend_sync }
  dont:
    - id: no-unbounded-flex-overflow
      text: "Never omit min-width: 0 on grid/flex children with truncating rows."
"#;
        let cfg = GlobalConfig::from_yaml_str(text, "<test>").unwrap();
        assert_eq!(cfg.viewer.default, ViewerMode::Ask);
        assert_eq!(cfg.check.mode, CheckMode::Lenient);
        assert_eq!(cfg.check.root_em_px, 18.0);
        assert_eq!(cfg.rules.do_rules.len(), 2);
        assert_eq!(cfg.rules.dont_rules.len(), 1);

        let yaml = cfg.to_yaml_string().unwrap();
        let again = GlobalConfig::from_yaml_str(&yaml, "<roundtrip>").unwrap();
        assert_eq!(cfg, again);
        // Rules keep the terse `do` / `dont` keys.
        assert!(yaml.contains("do:"));
        assert!(yaml.contains("dont:"));
        assert!(!yaml.contains("source_layer"));
    }

    #[test]
    fn system_yaml_roundtrip() {
        let text = r#"
version: 1
slug: penny
name: Penny Personal Finance
description: personal finance
source:
  type: import
  origin: ~/.design-studio/penny
  imported_at: "2026-12-04T10:00:00Z"
  updated_at: "2026-12-04T11:00:00Z"
viewer:
  default: browser
check:
  mode: lenient
  root_em_px: 18
rules:
  disable: []
  do:
    - id: tabular-figures
      text: "font-variant-numeric: tabular-nums on all currency amounts."
      enforce: { kind: require_css_value, prop: font-variant-numeric, pattern: "tabular-nums" }
    - id: sign-plus-glyph
      text: "Carry +/- deltas by BOTH color and explicit glyph."
  dont:
    - id: no-status-rainbow
      text: "Don't invent status badge colors; use --ink-primary + --surface-subtle."
      enforce: { kind: max_gaps, colors: 2, lengths: 4 }
"#;
        let cfg = SystemConfig::from_yaml_str(text, "<test>").unwrap();
        assert_eq!(cfg.slug, "penny");
        assert_eq!(cfg.source.source_type, SourceType::Import);
        assert_eq!(
            cfg.viewer.as_ref().unwrap().default,
            Some(ViewerMode::Browser)
        );
        assert_eq!(cfg.rules.do_rules.len(), 2);
        assert_eq!(cfg.rules.dont_rules.len(), 1);
        assert_eq!(cfg.check.as_ref().unwrap().mode, Some(CheckMode::Lenient));

        let yaml = cfg.to_yaml_string().unwrap();
        let again = SystemConfig::from_yaml_str(&yaml, "<roundtrip>").unwrap();
        assert_eq!(cfg, again);
        assert!(yaml.contains("type: import"));
    }

    #[test]
    fn invalid_field_path_is_reported() {
        let err = GlobalConfig::from_yaml_str("version: 1\ncheck:\n  mode: wild\n", "<test>")
            .unwrap_err();
        assert!(matches!(err, LoomError::Config { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
        let message = err.to_string();
        assert!(
            message.contains("check.mode"),
            "expected field path in message, got: {message}"
        );
        assert!(err.fix_hint().contains("check.mode") || err.fix_hint().contains("loom doctor"));

        let err = GlobalConfig::from_yaml_str("version: 1\ncheck:\n  root_em_px: [1]\n", "<test>")
            .unwrap_err();
        assert!(err.to_string().contains("check.root_em_px"), "{err}");
    }

    #[test]
    fn invalid_yaml_syntax_is_config_error() {
        let err = GlobalConfig::from_yaml_str("version: [unclosed\n", "<test>").unwrap_err();
        assert!(matches!(err, LoomError::Config { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
    }

    #[test]
    fn unsupported_version_is_rejected() {
        let err = GlobalConfig::from_yaml_str("version: 2\n", "<test>").unwrap_err();
        assert!(matches!(err, LoomError::Config { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
        assert!(err.to_string().contains("version"));
    }

    #[test]
    fn unknown_field_is_rejected_with_path() {
        let err = GlobalConfig::from_yaml_str("version: 1\nnope: true\n", "<test>").unwrap_err();
        assert!(err.to_string().contains("YAML"), "{err}");
    }

    #[test]
    fn enum_display_and_parse_roundtrip() {
        for mode in [ViewerMode::Browser, ViewerMode::Ask] {
            assert_eq!(mode.to_string().parse::<ViewerMode>().unwrap(), mode);
        }
        for mode in [CheckMode::Strict, CheckMode::Lenient] {
            assert_eq!(mode.to_string().parse::<CheckMode>().unwrap(), mode);
        }
        assert!("nope".parse::<CheckMode>().is_err());
    }

    #[test]
    fn system_overrides_fall_back_to_global() {
        let global = GlobalConfig::default();
        let sys = SystemConfig::new("penny", "Penny");
        assert_eq!(sys.viewer_mode(&global), ViewerMode::Browser);
        assert_eq!(sys.check_mode(&global), CheckMode::Strict);
        assert_eq!(sys.root_em_px(&global), 16.0);

        let mut overridden = sys.clone();
        overridden.viewer = Some(SystemViewerOverride {
            default: Some(ViewerMode::Ask),
        });
        overridden.check = Some(SystemCheckOverride {
            mode: Some(CheckMode::Lenient),
            root_em_px: Some(20.0),
        });
        assert_eq!(overridden.viewer_mode(&global), ViewerMode::Ask);
        assert_eq!(overridden.check_mode(&global), CheckMode::Lenient);
        assert_eq!(overridden.root_em_px(&global), 20.0);
    }
}
