//! `loom show [slug]` — deep human view with live artifact check statuses.

use serde::Serialize;

use crate::config::{merge_for_system, GlobalConfig, SourceProvenance, SystemConfig};
use crate::error::Result;
use crate::output;
use crate::store::LoomStore;

use super::common;

#[derive(Debug, Serialize)]
struct TokenCounts {
    light: usize,
    dark: usize,
    total: usize,
}

#[derive(Debug, Serialize)]
struct RuleCounts {
    do_total: usize,
    dont_total: usize,
    do_enforced: usize,
    do_guidance: usize,
    dont_enforced: usize,
    dont_guidance: usize,
}

#[derive(Debug, Serialize)]
struct ArtifactStatus {
    name: String,
    path: String,
    ok: bool,
    violations: usize,
}

#[derive(Debug, Serialize)]
struct ShowOutput {
    slug: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    system_dir: String,
    source: SourceProvenance,
    viewer: String,
    check: common::CheckSettings,
    tokens: TokenCounts,
    rules: RuleCounts,
    artifacts: Vec<ArtifactStatus>,
    components: Vec<ComponentStatus>,
    bound_dirs: Vec<String>,
}

#[derive(Debug, Serialize)]
struct ComponentStatus {
    name: String,
    ok: bool,
    violations: usize,
}

fn collect_artifacts(
    store: &LoomStore,
    slug: &str,
    cfg: &SystemConfig,
    global: &GlobalConfig,
    tokens_css: &str,
) -> Result<Vec<ArtifactStatus>> {
    let merged = merge_for_system(global, cfg)?;
    let opts = common::check_options_for(cfg, global, &merged);
    let mut artifacts = Vec::new();
    for path in common::artifact_files(store, slug) {
        let report = common::check_file(&path, tokens_css, &opts)?;
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        artifacts.push(ArtifactStatus {
            name,
            path: path.display().to_string(),
            ok: report.ok,
            violations: report.violations.len(),
        });
    }
    Ok(artifacts)
}

pub(crate) fn run(store: &LoomStore, slug: Option<&str>, json: bool) -> Result<()> {
    let resolved = common::resolve(store, slug)?;
    let cfg = resolved.load_config()?;
    let global = store.load_global_config()?;
    let (tokens_css, token_doc) = common::load_tokens(store, &resolved.slug)?;
    let merged = merge_for_system(&global, &cfg)?;

    let do_rules = &merged.do_rules;
    let dont_rules = &merged.dont_rules;
    let rules = RuleCounts {
        do_total: do_rules.len(),
        dont_total: dont_rules.len(),
        do_enforced: do_rules
            .iter()
            .filter(|rule| rule.is_deterministic())
            .count(),
        do_guidance: do_rules.iter().filter(|rule| rule.is_guidance()).count(),
        dont_enforced: dont_rules
            .iter()
            .filter(|rule| rule.is_deterministic())
            .count(),
        dont_guidance: dont_rules.iter().filter(|rule| rule.is_guidance()).count(),
    };

    let artifacts = collect_artifacts(store, &resolved.slug, &cfg, &global, &tokens_css)?;
    let components: Vec<ComponentStatus> =
        common::component_statuses(store, &resolved.slug, &cfg, &global, &tokens_css)?
            .into_iter()
            .map(|(name, ok, violations)| ComponentStatus {
                name,
                ok,
                violations,
            })
            .collect();
    let viewer = cfg.viewer_mode(&global).as_str().to_string();
    let check = common::CheckSettings {
        mode: cfg.check_mode(&global),
        root_em_px: cfg.root_em_px(&global),
    };
    let tokens = TokenCounts {
        light: token_doc.light.len(),
        dark: token_doc.dark.len(),
        total: token_doc.count(),
    };

    let output = ShowOutput {
        slug: resolved.slug.clone(),
        name: cfg.name.clone(),
        description: cfg.description.clone(),
        system_dir: common::system_dir_string(store, &resolved.slug),
        source: cfg.source.clone(),
        viewer,
        check,
        tokens,
        rules,
        artifacts,
        components,
        bound_dirs: common::bound_dirs(&global, &resolved.slug),
    };

    if json {
        output::print_json(&output)?;
        return Ok(());
    }

    println!("{}  ({})", cfg.name, resolved.slug);
    if let Some(description) = &cfg.description {
        println!("{description}");
    }
    println!("system:  {}", output.system_dir);
    println!("source:  {}", common::provenance_text(&cfg));
    println!(
        "viewer:  {} · check: {} · root {}px",
        output.viewer,
        output.check.mode.as_str(),
        output.check.root_em_px
    );
    println!(
        "tokens:  {} light · {} dark",
        output.tokens.light, output.tokens.dark
    );
    println!(
        "rules:   do {} ({} enforced, {} guidance) · dont {} ({} enforced, {} guidance)",
        output.rules.do_total,
        output.rules.do_enforced,
        output.rules.do_guidance,
        output.rules.dont_total,
        output.rules.dont_enforced,
        output.rules.dont_guidance
    );
    if !output.bound_dirs.is_empty() {
        println!("bound:   {}", output.bound_dirs.join(", "));
    }

    if output.components.is_empty() {
        println!("components: none");
    } else {
        let failing: Vec<String> = output
            .components
            .iter()
            .filter(|c| !c.ok)
            .map(|c| format!("{} ({} violation(s))", c.name, c.violations))
            .collect();
        let names: Vec<&str> = output.components.iter().map(|c| c.name.as_str()).collect();
        if failing.is_empty() {
            println!(
                "components: {} · all pass · {}",
                names.len(),
                names.join(", ")
            );
        } else {
            println!(
                "components: {} · {} fail: {}",
                names.len(),
                failing.len(),
                failing.join(", ")
            );
        }
    }

    if output.artifacts.is_empty() {
        println!("artifacts: none");
        return Ok(());
    }

    println!("artifacts:");
    let rows: Vec<Vec<String>> = output
        .artifacts
        .iter()
        .map(|artifact| {
            vec![
                output::status_pill(artifact.ok),
                artifact.name.clone(),
                artifact.path.clone(),
                format!("{} violation(s)", artifact.violations),
            ]
        })
        .collect();
    println!(
        "{}",
        output::format_table(&["STATUS", "NAME", "PATH", "CHECK"], &rows)
    );
    Ok(())
}
