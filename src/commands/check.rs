//! `loom check <file>` — the strict conformance gate.

use std::path::Path;

use crate::config::{merge_rules, CheckMode};
use crate::core::artifact::parse_artifact_id;
use crate::core::conformance::{check_artifact, CheckOptions, CheckReport};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::LoomStore;

use super::common;

fn print_human(file: &Path, report: &CheckReport, system: Option<&str>) {
    let target = match system {
        Some(slug) => format!("{} · system {}", file.display(), slug),
        None => file.display().to_string(),
    };
    println!("loom check · {target}");
    println!(
        "{}  mode: {}",
        output::status_pill(report.ok),
        report.mode.as_str()
    );
    println!(
        "declarations: {} · colors: {} · lengths: {} · rules: {}",
        report.stats.declarations_checked,
        report.stats.colors_checked,
        report.stats.lengths_checked,
        report.stats.rules_evaluated
    );

    if !report.gaps_used.colors.is_empty() || !report.gaps_used.lengths.is_empty() {
        let mut gaps = Vec::new();
        if !report.gaps_used.colors.is_empty() {
            gaps.push(format!("colors {}", report.gaps_used.colors.join(" ")));
        }
        if !report.gaps_used.lengths.is_empty() {
            gaps.push(format!("lengths {}", report.gaps_used.lengths.join(" ")));
        }
        println!("gaps used: {}", gaps.join(" · "));
    }

    if report.violations.is_empty() {
        println!("no violations");
    } else {
        println!("violations ({}):", report.violations.len());
        for violation in &report.violations {
            let prop = if violation.prop.is_empty() {
                String::new()
            } else {
                format!("{} = ", violation.prop)
            };
            println!(
                "  line {} · {}{} — {}",
                violation.line, prop, violation.value, violation.message
            );
            println!("    fix: {}", violation.fix);
        }
    }

    if !report.guidance_checklist.is_empty() {
        println!("guidance checklist ({}):", report.guidance_checklist.len());
        for item in &report.guidance_checklist {
            println!("  - {}", item.text);
        }
    }
}

pub(crate) fn run(
    store: &LoomStore,
    file: &Path,
    system: Option<&str>,
    tokens: Option<&Path>,
    lenient: bool,
    strict: bool,
    json: bool,
) -> Result<bool> {
    let stored_page = file
        .to_str()
        .and_then(parse_artifact_id)
        .map(|(kind, name)| store.artifact_page_path(kind, name))
        .filter(|page| !file.is_file() && page.is_file());
    let file = stored_page.as_deref().unwrap_or(file);
    if !file.is_file() {
        return Err(LoomError::not_found(
            format!("no such artifact: {}", file.display()),
            "Pass an existing `.html` artifact, a CSS file, or a stored id like `artboard/home`.",
        ));
    }

    let global = store.load_global_config()?;

    // A stored artifact names its own system; an explicit `--system` still wins.
    let sidecar_system = match store.stored_artifact_of(file) {
        Some((kind, name)) => store.load_sidecar(kind, &name)?.system,
        None => None,
    };
    let resolved = match system.or(sidecar_system.as_deref()) {
        Some(slug) => Some(store.resolve_system(Some(slug), &common::cwd()?)?),
        None => common::resolve_optional(store)?,
    };

    let tokens_css = match tokens {
        Some(path) => common::read_text(path, "tokens file")?,
        None => match &resolved {
            Some(resolved) => common::read_tokens_css(store, &resolved.slug)?,
            None => {
                return Err(LoomError::not_found(
                    "no tokens to check against",
                    "Pass `--tokens <path>` or select a system with `--system <slug>` / `loom use <slug>`.",
                ))
            }
        },
    };

    let system_cfg = match &resolved {
        Some(resolved) => Some(resolved.load_config()?),
        None => None,
    };

    let merged = match &system_cfg {
        Some(cfg) => crate::config::merge_for_system(&global, cfg)?,
        None => merge_rules(&global.rules, None)?,
    };

    let mode = if lenient {
        CheckMode::Lenient
    } else if strict {
        CheckMode::Strict
    } else {
        system_cfg
            .as_ref()
            .map(|cfg| cfg.check_mode(&global))
            .unwrap_or(global.check.mode)
    };
    let root_em_px = system_cfg
        .as_ref()
        .map(|cfg| cfg.root_em_px(&global))
        .unwrap_or(global.check.root_em_px);

    let options = CheckOptions {
        mode,
        root_em_px,
        rules: merged.iter().cloned().collect(),
    };

    let html = common::read_text(file, "artifact")?;
    let report = check_artifact(&html, &tokens_css, &options);

    if json {
        output::print_json(&report)?;
    } else {
        print_human(
            file,
            &report,
            resolved.as_ref().map(|item| item.slug.as_str()),
        );
    }

    Ok(report.ok)
}
