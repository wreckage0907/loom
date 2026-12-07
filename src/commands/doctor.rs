//! `loom doctor` — health check for config schemas, systems, bindings, and tools.

use std::path::Path;

use serde::Serialize;

use crate::config::GlobalConfig;
use crate::error::{exit_code, Result};
use crate::harvest;
use crate::output;
use crate::store::LoomStore;

#[derive(Debug, Clone, Serialize)]
struct DoctorCheck {
    name: String,
    status: String,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<String>,
}

#[derive(Debug, Serialize)]
struct DoctorOutput {
    ok: bool,
    warnings: usize,
    errors: usize,
    checks: Vec<DoctorCheck>,
}

fn ok(name: impl Into<String>, detail: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name: name.into(),
        status: "ok".to_string(),
        detail: detail.into(),
        fix: None,
    }
}

fn warn(name: impl Into<String>, detail: impl Into<String>, fix: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name: name.into(),
        status: "warn".to_string(),
        detail: detail.into(),
        fix: Some(fix.into()),
    }
}

fn fail(name: impl Into<String>, detail: impl Into<String>, fix: impl Into<String>) -> DoctorCheck {
    DoctorCheck {
        name: name.into(),
        status: "fail".to_string(),
        detail: detail.into(),
        fix: Some(fix.into()),
    }
}

fn print_human(output: &DoctorOutput) {
    for check in &output.checks {
        let marker = match check.status.as_str() {
            "ok" => "✓",
            "warn" => "!",
            other => {
                let _ = other;
                "✗"
            }
        };
        println!("{marker} {:<24} {}", check.name, check.detail);
        if let Some(fix) = &check.fix {
            println!("  fix: {fix}");
        }
    }
    if output.ok {
        println!(
            "doctor: healthy{}",
            if output.warnings > 0 {
                format!(" ({} warning(s))", output.warnings)
            } else {
                String::new()
            }
        );
    } else {
        println!(
            "doctor: {} error(s), {} warning(s)",
            output.errors, output.warnings
        );
    }
}

/// Manifest validity plus the gate on every recipe. `None` when the system
/// ships no components.
fn components_check(
    store: &LoomStore,
    slug: &str,
    cfg: &crate::config::SystemConfig,
    global: &GlobalConfig,
) -> Option<DoctorCheck> {
    let name = format!("components {slug}");
    if !store.components_manifest_path(slug).exists() {
        return None;
    }
    let tokens_css = match std::fs::read_to_string(store.tokens_css_path(slug)) {
        Ok(text) => text,
        Err(_) => return None,
    };
    match super::common::component_statuses(store, slug, cfg, global, &tokens_css) {
        Err(error) => Some(fail(name, error.to_string(), error.fix_hint().to_string())),
        Ok(statuses) => {
            let failing: Vec<&str> = statuses
                .iter()
                .filter(|(_, ok, _)| !ok)
                .map(|(n, _, _)| n.as_str())
                .collect();
            if failing.is_empty() {
                Some(ok(
                    name,
                    format!("{} recipes pass loom check", statuses.len()),
                ))
            } else {
                Some(warn(
                    name,
                    format!(
                        "{} of {} recipes fail loom check: {}",
                        failing.len(),
                        statuses.len(),
                        failing.join(", ")
                    ),
                    format!(
                        "Inspect with `loom show {slug}`; print a recipe with `loom component <name> --system {slug}` and replace off-system values with tokens."
                    ),
                ))
            }
        }
    }
}

pub(crate) fn run(store: &LoomStore, json: bool) -> Result<u8> {
    let mut checks = Vec::new();
    let mut worst_code = exit_code::OK;

    let global = match store.load_global_config() {
        Ok(cfg) => {
            checks.push(ok(
                "global config",
                store.global_config_path().display().to_string(),
            ));
            cfg
        }
        Err(error) => {
            let code = error.exit_code();
            if code > worst_code {
                worst_code = code;
            }
            checks.push(fail(
                "global config",
                error.to_string(),
                error.fix_hint().to_string(),
            ));
            GlobalConfig::default()
        }
    };

    match store.list_systems() {
        Ok(systems) if systems.is_empty() => {
            checks.push(warn(
                "systems",
                "no systems installed yet",
                "Run `loom init <slug>` or `loom import <path>` to create one.",
            ));
        }
        Ok(systems) => {
            for summary in systems {
                match store.load_system_config(&summary.slug) {
                    Ok(cfg) => {
                        checks.push(ok(
                            format!("system {}", summary.slug),
                            format!("{} · {} tokens", cfg.name, summary.token_count),
                        ));
                        if store.tokens_css_path(&summary.slug).is_file() {
                            checks
                                .push(ok(format!("tokens {}", summary.slug), "tokens.css parses"));
                            if let Some(check) =
                                components_check(store, &summary.slug, &cfg, &global)
                            {
                                if check.status == "fail" && exit_code::USAGE_OR_CONFIG > worst_code
                                {
                                    worst_code = exit_code::USAGE_OR_CONFIG;
                                }
                                checks.push(check);
                            }
                        } else {
                            checks.push(fail(
                                format!("tokens {}", summary.slug),
                                "tokens.css is missing",
                                format!(
                                    "Regenerate it with `loom extract` / `loom init`, or remove the system directory {}.",
                                    store.system_dir(&summary.slug).display()
                                ),
                            ));
                            if exit_code::USAGE_OR_CONFIG > worst_code {
                                worst_code = exit_code::USAGE_OR_CONFIG;
                            }
                        }
                    }
                    Err(error) => {
                        if error.exit_code() > worst_code {
                            worst_code = error.exit_code();
                        }
                        checks.push(fail(
                            format!("system {}", summary.slug),
                            error.to_string(),
                            error.fix_hint().to_string(),
                        ));
                    }
                }
            }
        }
        Err(error) => {
            if error.exit_code() > worst_code {
                worst_code = error.exit_code();
            }
            checks.push(fail(
                "systems",
                error.to_string(),
                error.fix_hint().to_string(),
            ));
        }
    }

    if global.bindings.is_empty() {
        checks.push(warn(
            "bindings",
            "no repo bindings yet",
            "Run `loom use <slug>` inside a project to bind it.",
        ));
    } else {
        for (dir, slug) in &global.bindings {
            let path_exists = Path::new(dir).is_dir();
            let system_exists = store.system_exists(slug);
            if path_exists && system_exists {
                checks.push(ok(format!("binding {slug}"), dir.clone()));
            } else {
                let detail = if !path_exists {
                    format!("`{dir}` no longer exists")
                } else {
                    format!("target system `{slug}` is missing")
                };
                checks.push(fail(
                    format!("binding {slug}"),
                    detail,
                    format!("Rebind the project with `loom use <slug>`, or remove `{dir}` from ~/.loom/loom.yaml."),
                ));
                if exit_code::NOT_FOUND > worst_code {
                    worst_code = exit_code::NOT_FOUND;
                }
            }
        }
    }

    // External tools are optional: they warn and are never fatal.
    match harvest::check_agent_browser_available() {
        Ok(version) => checks.push(ok("agent-browser", version)),
        Err(_) => checks.push(warn(
            "agent-browser",
            "not installed",
            "Install agent-browser (`npm install -g agent-browser && agent-browser install`) for `loom extract <url>`, or harvest with any browser tool via `loom extract --print-harvester` and `--from-harvest -`.",
        )),
    }

    if global.viewer.legacy_lavish.is_some() {
        checks.push(warn(
            "config",
            "`viewer.lavish` is no longer used",
            "Delete the `viewer.lavish` block from ~/.loom/loom.yaml; loom opens pages in the browser.",
        ));
    }

    let errors = checks.iter().filter(|check| check.status == "fail").count();
    let warnings = checks.iter().filter(|check| check.status == "warn").count();
    let healthy = errors == 0;
    let output_value = DoctorOutput {
        ok: healthy,
        warnings,
        errors,
        checks,
    };

    if json {
        output::print_json(&output_value)?;
    } else {
        print_human(&output_value);
    }

    if healthy {
        Ok(exit_code::OK)
    } else if worst_code == exit_code::OK {
        Ok(exit_code::USAGE_OR_CONFIG)
    } else {
        Ok(worst_code)
    }
}
