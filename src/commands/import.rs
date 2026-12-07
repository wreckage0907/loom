//! `loom import <path>` — non-destructive copy of legacy systems and token files.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::config::{parse_rules_from_components_md, SourceType, SystemConfig};
use crate::core::tokens::{parse_tokens_css, token_doc_to_json};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportOutput {
    slug: String,
    path: String,
    copied: Vec<String>,
    do_rules: usize,
    dont_rules: usize,
    legacy_style_guide: Option<String>,
    style_guide: String,
    tokens: usize,
}

fn is_skipped_dir(name: &str) -> bool {
    matches!(name, ".git" | ".firecrawl" | "node_modules" | "target")
}

fn is_skipped_file(name: &str) -> bool {
    matches!(name, "loom.yaml" | "loom.yaml.lock")
}

fn copy_file_into(
    source: &Path,
    destination_dir: &Path,
    copies: &mut Vec<String>,
    legacy_guide: &mut bool,
) -> Result<()> {
    let name = source
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    if is_skipped_file(&name) {
        return Ok(());
    }

    let destination_name = if name == "style-guide.html" {
        *legacy_guide = true;
        "style-guide.legacy.html".to_string()
    } else {
        name
    };
    let destination = destination_dir.join(destination_name);
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            LoomError::io(
                format!("failed to create `{}`", parent.display()),
                format!("Check permissions on `{}` and retry.", parent.display()),
                err,
            )
        })?;
    }
    fs::copy(source, &destination).map_err(|err| {
        LoomError::io(
            format!(
                "failed to copy `{}` to `{}`",
                source.display(),
                destination.display()
            ),
            "Check permissions on both paths and retry. The source is never modified.",
            err,
        )
    })?;
    copies.push(destination.display().to_string());
    Ok(())
}

fn copy_tree(
    source_root: &Path,
    destination_root: &Path,
    copies: &mut Vec<String>,
    legacy_guide: &mut bool,
) -> Result<()> {
    let Ok(entries) = fs::read_dir(source_root) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry.map_err(|err| {
            LoomError::io(
                format!("failed to read an entry in `{}`", source_root.display()),
                "Check that the directory is readable.",
                err,
            )
        })?;
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = entry.file_type().map_err(|err| {
            LoomError::io(
                format!("failed to inspect `{}`", entry.path().display()),
                "Check that the directory is readable.",
                err,
            )
        })?;
        if file_type.is_dir() {
            if is_skipped_dir(&name) {
                continue;
            }
            let nested_destination = destination_root.join(&name);
            fs::create_dir_all(&nested_destination).map_err(|err| {
                LoomError::io(
                    format!("failed to create `{}`", nested_destination.display()),
                    format!(
                        "Check permissions on `{}` and retry.",
                        nested_destination.display()
                    ),
                    err,
                )
            })?;
            copy_tree(&entry.path(), &nested_destination, copies, legacy_guide)?;
        } else if file_type.is_file() {
            copy_file_into(&entry.path(), destination_root, copies, legacy_guide)?;
        }
    }
    Ok(())
}

fn read_components_rules(
    target: &Path,
) -> Result<(Vec<crate::config::Rule>, Vec<crate::config::Rule>)> {
    let path = target.join("components.md");
    if !path.is_file() {
        return Ok((Vec::new(), Vec::new()));
    }
    let markdown = common::read_text(&path, "components.md")?;
    Ok(parse_rules_from_components_md(&markdown))
}

pub(crate) fn run(
    store: &LoomStore,
    path: &Path,
    slug: Option<&str>,
    name: Option<&str>,
    json: bool,
) -> Result<()> {
    if !path.exists() {
        return Err(LoomError::not_found(
            format!("no such import source: {}", path.display()),
            "Pass a legacy `~/.design-studio/<name>` directory, a token directory, or a tokens.css file.",
        ));
    }

    let default_name = if path.is_dir() {
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        path.file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    };
    let slug = slug
        .map(str::to_string)
        .unwrap_or_else(|| common::slugify_name(&default_name));
    store::validate_slug(&slug)?;

    if store.system_exists(&slug) {
        return Err(LoomError::usage(
            format!("system `{slug}` already exists"),
            "Pass `--slug <new-slug>` to import under a different name (sources are never modified).",
        ));
    }

    store.ensure_initialized()?;
    let target = store.system_dir(&slug);
    fs::create_dir_all(&target).map_err(|err| {
        LoomError::io(
            format!("failed to create `{}`", target.display()),
            format!("Check permissions on `{}` and retry.", target.display()),
            err,
        )
    })?;

    let mut copies = Vec::new();
    let mut legacy_guide = false;
    let legacy_root = path.join("design-system");

    if path.is_dir() && legacy_root.join("tokens.css").is_file() {
        // Legacy `~/.design-studio/<name>/design-system/` layout: flatten it.
        copy_tree(&legacy_root, &target, &mut copies, &mut legacy_guide)?;
        for dir in ["artifacts", "critic", "evaluations"] {
            let source_dir = path.join(dir);
            if source_dir.is_dir() {
                let destination = target.join(dir);
                fs::create_dir_all(&destination).map_err(|err| {
                    LoomError::io(
                        format!("failed to create `{}`", destination.display()),
                        "Check permissions on the store and retry.",
                        err,
                    )
                })?;
                copy_tree(&source_dir, &destination, &mut copies, &mut legacy_guide)?;
            }
        }
    } else if path.is_dir() {
        if !path.join("tokens.css").is_file() {
            return Err(LoomError::usage(
                format!("`{}` does not contain a tokens.css", path.display()),
                "Point loom at a legacy `design-system/` parent, a flat token directory, or a single tokens.css file.",
            ));
        }
        copy_tree(path, &target, &mut copies, &mut legacy_guide)?;
    } else {
        // Single file import (normally tokens.css).
        let destination = target.join("tokens.css");
        fs::copy(path, &destination).map_err(|err| {
            LoomError::io(
                format!(
                    "failed to copy `{}` to `{}`",
                    path.display(),
                    destination.display()
                ),
                "Check permissions and retry. The source is never modified.",
                err,
            )
        })?;
        copies.push(destination.display().to_string());
    }

    let tokens_path = target.join("tokens.css");
    if !tokens_path.is_file() {
        return Err(LoomError::not_found(
            "import did not produce a tokens.css",
            "Check that the source is a legacy system or a token directory.",
        ));
    }

    // Keep a machine index even when the legacy system did not ship one.
    let tokens_json_path = target.join("tokens.json");
    if !tokens_json_path.is_file() {
        let css = common::read_text(&tokens_path, "tokens.css")?;
        let json = token_doc_to_json(&parse_tokens_css(&css));
        common::write_json(&tokens_json_path, &json)?;
        copies.push(tokens_json_path.display().to_string());
    }

    let (do_rules, dont_rules) = read_components_rules(&target)?;

    let mut cfg = SystemConfig::new(
        &slug,
        name.map(str::to_string)
            .unwrap_or_else(|| common::title_from_slug(&slug)),
    );
    cfg.source.source_type = SourceType::Import;
    cfg.source.origin = Some(path.display().to_string());
    let now = common::now_iso();
    cfg.source.imported_at = Some(now.clone());
    cfg.source.updated_at = Some(now);
    cfg.rules.do_rules = do_rules;
    cfg.rules.dont_rules = dont_rules;
    store.save_system_config(&cfg)?;

    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    let (_, doc) = common::load_tokens(store, &slug)?;
    let legacy_style_guide =
        legacy_guide.then(|| target.join("style-guide.legacy.html").display().to_string());

    if json {
        output::print_json(&ImportOutput {
            slug: slug.clone(),
            path: target.display().to_string(),
            copied: copies,
            do_rules: cfg.rules.do_rules.len(),
            dont_rules: cfg.rules.dont_rules.len(),
            legacy_style_guide,
            style_guide: guide.path.display().to_string(),
            tokens: doc.count(),
        })?;
        return Ok(());
    }

    println!("imported {slug} from {}", path.display());
    println!(
        "copied {} file(s) into {} (source untouched)",
        copies.len(),
        target.display()
    );
    println!(
        "rules seeded: {} do · {} dont",
        cfg.rules.do_rules.len(),
        cfg.rules.dont_rules.len()
    );
    if let Some(legacy) = &legacy_style_guide {
        println!("legacy style guide kept at {legacy}");
    }
    println!(
        "style guide: {} {}",
        guide.path.display(),
        output::status_pill(guide.check_pass)
    );
    println!("next: run `loom open {slug}`");
    Ok(())
}
