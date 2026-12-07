//! `loom list`: every system with counts, source type, age, and binding
//! marker. With `--kind` or `--project` it prints the artifact menu instead.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::catalog::{self, Entry};
use crate::cli::KindFilter;
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::LoomStore;

use super::common;

#[derive(Debug, Serialize)]
struct ListRow {
    slug: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    token_count: usize,
    artifact_count: usize,
    source: String,
    age: String,
    bound: bool,
    bound_dirs: Vec<String>,
}

#[derive(Debug, Serialize)]
struct MenuOutput<'a> {
    artifacts: Vec<&'a Entry>,
    warnings: &'a [String],
}

pub(crate) fn run(
    store: &LoomStore,
    kind: Option<KindFilter>,
    project: Option<&Path>,
    json: bool,
) -> Result<()> {
    if kind.is_some() || project.is_some() {
        return run_menu(store, kind.unwrap_or(KindFilter::All), project, json);
    }
    run_systems(store, json)
}

fn run_menu(store: &LoomStore, kind: KindFilter, project: Option<&Path>, json: bool) -> Result<()> {
    let catalog = catalog::collect(store)?;
    let project = match project {
        Some(dir) => Some(
            fs::canonicalize(dir)
                .map_err(|err| {
                    LoomError::io(
                        format!("project directory `{}` is not readable", dir.display()),
                        "Pass an existing directory to `--project`.",
                        err,
                    )
                })?
                .display()
                .to_string(),
        ),
        None => None,
    };
    let scoped: Vec<&Entry> = match &project {
        Some(dir) => catalog.for_project(dir),
        None => catalog.entries.iter().collect(),
    };
    let artifacts: Vec<&Entry> = scoped
        .into_iter()
        .filter(|entry| match kind {
            KindFilter::All => true,
            KindFilter::Only(only) => entry.kind == only,
        })
        .collect();

    if json {
        output::print_json(&MenuOutput {
            artifacts,
            warnings: &catalog.warnings,
        })?;
        return Ok(());
    }

    for warning in &catalog.warnings {
        eprintln!("warning: {warning}");
    }
    if artifacts.is_empty() {
        println!("no artifacts");
        println!("next: loom new <artboard|doc|diagram|other> <name>");
        return Ok(());
    }
    let rows: Vec<Vec<String>> = artifacts
        .iter()
        .map(|entry| {
            let detail = entry
                .label
                .clone()
                .or_else(|| entry.system.clone())
                .unwrap_or_default();
            vec![
                entry.kind.as_str().to_string(),
                entry.id.clone(),
                entry.title.clone(),
                detail,
            ]
        })
        .collect();
    println!(
        "{}",
        output::format_table(&["KIND", "ID", "TITLE", "SYSTEM/LABEL"], &rows)
    );
    Ok(())
}

fn run_systems(store: &LoomStore, json: bool) -> Result<()> {
    let systems = store.list_systems()?;
    let mut rows = Vec::with_capacity(systems.len());

    for system in &systems {
        let cfg = store.load_system_config(&system.slug)?;
        rows.push(ListRow {
            slug: system.slug.clone(),
            name: system.name.clone(),
            description: system.description.clone(),
            token_count: system.token_count,
            artifact_count: system.artifact_count,
            source: cfg.source.source_type.as_str().to_string(),
            age: output::format_age(system.updated_at.as_deref(), system.modified),
            bound: system.bound,
            bound_dirs: system.bound_dirs.clone(),
        });
    }

    if json {
        output::print_json(&rows)?;
        return Ok(());
    }

    if rows.is_empty() {
        println!("no systems yet");
        println!("next:");
        println!("  loom init my-system");
        println!("  loom extract https://example.com --slug reference");
        return Ok(());
    }

    let current_slug = common::resolve_optional(store)?.map(|resolved| resolved.slug);
    let table_rows: Vec<Vec<String>> = rows
        .iter()
        .map(|row| {
            vec![
                if current_slug.as_deref() == Some(row.slug.as_str()) {
                    "●".to_string()
                } else {
                    String::new()
                },
                row.slug.clone(),
                row.name.clone(),
                row.token_count.to_string(),
                row.source.clone(),
                row.age.clone(),
            ]
        })
        .collect();

    println!(
        "{}",
        output::format_table(
            &["", "SLUG", "NAME", "TOKENS", "SOURCE", "UPDATED"],
            &table_rows
        )
    );
    Ok(())
}
