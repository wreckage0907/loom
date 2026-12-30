//! Global and per-system YAML configuration + rules engine.
//!
//! - [`schema`] — typed `loom.yaml` structures and YAML (de)serialization.
//! - [`merge`] — builtin → global → system rule merging and validation.

pub mod merge;
pub mod schema;

pub use merge::{
    builtin_rules, guidance_rules, is_untouched_guidance, merge_for_system, merge_rules,
    merged_rules, parse_rules_from_components_md, taken_rule_ids, validate_enforce, validate_rule,
    validate_rule_set, validate_system_rule_set, MergedRule, MergedRules,
};
pub use schema::{
    deserialize_yaml, serialize_yaml, CheckConfig, CheckMode, EnforceRule, GlobalConfig,
    PatternScope, Rule, RuleLayer, RulePolarity, RuleSet, SourceProvenance, SourceType,
    SystemCheckOverride, SystemConfig, SystemRuleSet, SystemViewerOverride, ViewerConfig,
    ViewerMode, CONFIG_VERSION,
};
