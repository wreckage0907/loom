//! `loom rules [slug]` — read-only renderer for merged Do/Don't rules.

use serde::Serialize;

use crate::config::{merge_for_system, merge_rules, MergedRule, MergedRules};
use crate::error::Result;
use crate::output;
use crate::store::LoomStore;

use super::common;

#[derive(Debug, Serialize)]
struct RuleCounts {
    do_rules: usize,
    dont_rules: usize,
    enforced: usize,
    guidance: usize,
}

#[derive(Debug, Serialize)]
struct RulesOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    slug: Option<String>,
    #[serde(rename = "do")]
    do_rules: Vec<MergedRule>,
    #[serde(rename = "dont")]
    dont_rules: Vec<MergedRule>,
    #[serde(rename = "guidanceChecklist")]
    guidance_checklist: Vec<MergedRule>,
    counts: RuleCounts,
}

fn render_human(title: &str, rules: &[MergedRule]) {
    println!("## {title} ({})", rules.len());
    if rules.is_empty() {
        println!("- none");
        return;
    }
    for rule in rules {
        let badge = if rule.is_deterministic() {
            "enforced"
        } else {
            "guidance"
        };
        let layer = rule.source_layer.as_str();
        println!("- [{badge}] {}  ({}, {layer})", rule.text, rule.id);
    }
}

pub(crate) fn run(store: &LoomStore, slug: Option<&str>, json: bool) -> Result<()> {
    let global = store.load_global_config()?;

    let (resolved_slug, merged): (Option<String>, MergedRules) = match slug {
        Some(slug) => {
            let resolved = common::resolve(store, Some(slug))?;
            let cfg = resolved.load_config()?;
            let merged = merge_for_system(&global, &cfg)?;
            (Some(resolved.slug), merged)
        }
        None => match common::resolve_optional(store)? {
            Some(resolved) => {
                let cfg = resolved.load_config()?;
                let merged = merge_for_system(&global, &cfg)?;
                (Some(resolved.slug), merged)
            }
            None => (None, merge_rules(&global.rules, None)?),
        },
    };

    let counts = RuleCounts {
        do_rules: merged.do_rules.len(),
        dont_rules: merged.dont_rules.len(),
        enforced: merged.iter().filter(|rule| rule.is_deterministic()).count(),
        guidance: merged.iter().filter(|rule| rule.is_guidance()).count(),
    };

    if json {
        output::print_json(&RulesOutput {
            slug: resolved_slug,
            do_rules: merged.do_rules.clone(),
            dont_rules: merged.dont_rules.clone(),
            guidance_checklist: merged.guidance().cloned().collect(),
            counts,
        })?;
        return Ok(());
    }

    match &resolved_slug {
        Some(slug) => println!(
            "rules · {slug} (builtin → global → system) · {} do · {} dont · {} enforced · {} guidance",
            counts.do_rules, counts.dont_rules, counts.enforced, counts.guidance
        ),
        None => println!(
            "rules · global + builtin (no system bound) · {} do · {} dont · {} enforced · {} guidance",
            counts.do_rules, counts.dont_rules, counts.enforced, counts.guidance
        ),
    }
    render_human("Do", &merged.do_rules);
    render_human("Don't", &merged.dont_rules);
    Ok(())
}
