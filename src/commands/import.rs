//! `loom import <path>` — a system from a DESIGN.md, a token file or a legacy
//! system. The source is never modified.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::config::{
    guidance_rules, parse_rules_from_components_md, taken_rule_ids, GlobalConfig, SourceType,
    SystemConfig,
};
use crate::core::design_md::Note;
use crate::core::tokens::{parse_tokens_css, token_doc_to_json};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;
use super::design_md::{self, DesignFile};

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
    #[serde(flatten)]
    design_md: Option<LeftOut>,
}

/// What a DESIGN.md has and the new system does not.
#[derive(Debug, Serialize)]
struct LeftOut {
    components: Vec<String>,
    notes: Vec<Note>,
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

fn check_free(store: &LoomStore, slug: &str) -> Result<()> {
    if store.system_exists(slug) {
        return Err(LoomError::usage(
            format!("system `{slug}` already exists"),
            "Pass `--slug <new-slug>` to import under a different name (sources are never modified).",
        ));
    }
    Ok(())
}

/// The slug for a DESIGN.md: the name it gives, or else the folder it is in,
/// because most of these files have the same file name.
fn design_slug(source: &Path, file: &DesignFile) -> Result<String> {
    let folder = fs::canonicalize(source).ok();
    let folder = folder
        .as_deref()
        .and_then(Path::parent)
        .and_then(Path::file_name);
    let folder = folder.map(|name| name.to_string_lossy().to_string());
    [file.doc.name.clone(), folder]
        .into_iter()
        .flatten()
        .find(|name| name.contains(|c: char| c.is_ascii_alphanumeric()))
        .map(|name| common::slugify_name(&name))
        .ok_or_else(|| {
            LoomError::usage(
                "this DESIGN.md has no name to make a slug from",
                "Pass `--slug <slug>`.",
            )
        })
}

fn write_design_system(
    store: &LoomStore,
    cfg: &SystemConfig,
    global: &GlobalConfig,
    file: &DesignFile,
) -> Result<common::StyleGuideWritten> {
    let css = &file.doc.tokens_css;
    let tokens = token_doc_to_json(&parse_tokens_css(css));
    let mut files = common::tokens_files(store, &cfg.slug, css, &tokens)?.to_vec();
    files.push((store.imported_design_path(&cfg.slug), file.text.clone()));
    store::atomic_write_all(&files)?;
    store.save_system_config(cfg)?;
    common::write_style_guide(store, &cfg.slug, cfg, global)
}

fn import_design_md(
    store: &LoomStore,
    source: &Path,
    slug: Option<&str>,
    name: Option<&str>,
    json: bool,
) -> Result<()> {
    let file = design_md::load(source)?;
    let slug = match slug {
        Some(slug) => slug.to_string(),
        None => design_slug(source, &file)?,
    };
    store::validate_slug(&slug)?;
    check_free(store, &slug)?;

    let name = name.or(file.doc.name.as_deref());
    let name = name.map_or_else(|| common::title_from_slug(&slug), str::to_string);
    let global = store.load_global_config()?;
    let mut cfg = SystemConfig::new(&slug, name);
    cfg.description.clone_from(&file.doc.description);
    cfg.source.source_type = SourceType::Import;
    let origin = match source.to_string_lossy() {
        stdin if stdin == "-" => "a DESIGN.md on stdin".to_string(),
        path => path.to_string(),
    };
    cfg.source.origin = Some(origin.clone());
    let now = common::now_iso();
    cfg.source.imported_at = Some(now.clone());
    cfg.source.updated_at = Some(now);
    (cfg.rules.do_rules, cfg.rules.dont_rules) =
        guidance_rules(file.doc.rules.clone(), taken_rule_ids(&global, &cfg)?);

    store.ensure_initialized()?;
    let dir = store.system_dir(&slug);
    common::claim_dir(&dir, "loom import")?;
    let guide = write_design_system(store, &cfg, &global, &file).inspect_err(|_| {
        // This run created the folder. Left behind, it would block a retry.
        let _ = fs::remove_dir_all(&dir);
    })?;

    let tokens = parse_tokens_css(&file.doc.tokens_css).count();
    let copy = store.imported_design_path(&slug).display().to_string();
    let DesignFile { doc, .. } = file;
    if json {
        return output::print_json(&ImportOutput {
            slug,
            path: dir.display().to_string(),
            copied: vec![copy],
            do_rules: cfg.rules.do_rules.len(),
            dont_rules: cfg.rules.dont_rules.len(),
            legacy_style_guide: None,
            style_guide: guide.path.display().to_string(),
            tokens,
            design_md: Some(LeftOut {
                components: doc.components,
                notes: doc.notes,
            }),
        });
    }

    println!("imported {slug} from {origin}");
    println!(
        "tokens: {tokens} · rules: {} do · {} dont",
        cfg.rules.do_rules.len(),
        cfg.rules.dont_rules.len()
    );
    println!("kept the file as {copy}, for `loom diff {slug} --fresh <next-file>`");
    println!(
        "style guide: {} {}",
        guide.path.display(),
        output::status_pill(guide.check_pass)
    );
    design_md::print_notes(&doc.notes);
    if !doc.components.is_empty() {
        println!(
            "components to build as recipes, from their entries in the kept file: {}",
            doc.components.join(", ")
        );
    }
    println!("next: run `loom open {slug}`");
    Ok(())
}

pub(crate) fn run(
    store: &LoomStore,
    path: &Path,
    slug: Option<&str>,
    name: Option<&str>,
    json: bool,
) -> Result<()> {
    if let Some(url) = path.to_str().filter(|text| design_md::is_url(text)) {
        return Err(design_md::download_first(url, "import -"));
    }
    if let Some(source) = design_md::find(path) {
        return import_design_md(store, &source, slug, name, json);
    }
    if !path.exists() {
        return Err(LoomError::not_found(
            format!("no such import source: {}", path.display()),
            "Pass a DESIGN.md, a tokens.css file, a token directory, or a legacy `~/.design-studio/<name>` directory.",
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

    check_free(store, &slug)?;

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
                "Point loom at a DESIGN.md, a legacy `design-system/` parent, a flat token directory, or a single tokens.css file.",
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
            design_md: None,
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
