//! `loom init [slug]` — create a clean starter system.

use std::fs;

use serde::Serialize;

use crate::config::{SourceType, SystemConfig};
use crate::core::tokens::{parse_tokens_css, token_doc_to_json};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

const STARTER_TOKENS_CSS: &str = include_str!("../../templates/starter/tokens.css");

macro_rules! starter_files {
    ($($name:literal),* $(,)?) => {
        [$((
            $name,
            include_str!(concat!("../../templates/starter/components/", $name)),
        )),*]
    };
}

/// The starter's recipes, written to `components/` as they are.
const STARTER_COMPONENTS: [(&str, &str); 15] = starter_files![
    "components.yaml",
    "page-shell.css",
    "page-shell.html",
    "page-header.css",
    "page-header.html",
    "list.css",
    "list.html",
    "form.css",
    "form.html",
    "empty-state.css",
    "empty-state.html",
    "button.css",
    "button.html",
    "text-field.css",
    "text-field.html",
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitOutput {
    slug: String,
    path: String,
    tokens: usize,
    style_guide: String,
}

fn create_dir(path: &std::path::Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|err| {
        LoomError::io(
            format!("failed to create `{}`", path.display()),
            format!("Check permissions on `{}` and retry.", path.display()),
            err,
        )
    })
}

pub(crate) fn run(
    store: &LoomStore,
    slug: Option<&str>,
    name: Option<&str>,
    description: Option<&str>,
    json: bool,
) -> Result<()> {
    let slug = match slug {
        Some(slug) => slug.to_string(),
        None => {
            let dir = common::cwd()?;
            let raw = dir
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            common::slugify_name(&raw)
        }
    };
    store::validate_slug(&slug)?;

    if store.system_exists(&slug) {
        return Err(LoomError::usage(
            format!("system `{slug}` already exists"),
            format!("Pick a new slug, or run `loom open {slug}` to view it."),
        ));
    }

    store.ensure_initialized()?;

    let mut cfg = SystemConfig::new(
        &slug,
        name.map(str::to_string)
            .unwrap_or_else(|| common::title_from_slug(&slug)),
    );
    cfg.description = description.map(str::to_string);
    cfg.source.source_type = SourceType::Manual;
    let now = common::now_iso();
    cfg.source.imported_at = Some(now.clone());
    cfg.source.updated_at = Some(now);
    store.save_system_config(&cfg)?;

    create_dir(&store.artifacts_dir(&slug))?;
    create_dir(&store.critic_dir(&slug))?;
    create_dir(&store.evaluations_dir(&slug))?;
    let components_dir = store.components_dir(&slug);
    for (name, text) in STARTER_COMPONENTS {
        store::atomic_write(&components_dir.join(name), text.as_bytes())?;
    }

    let doc = parse_tokens_css(STARTER_TOKENS_CSS);
    common::write_tokens_files(
        store,
        &slug,
        STARTER_TOKENS_CSS,
        Some(token_doc_to_json(&doc)),
    )?;

    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    if json {
        output::print_json(&InitOutput {
            slug: slug.clone(),
            path: store.system_dir(&slug).display().to_string(),
            tokens: doc.count(),
            style_guide: guide.path.display().to_string(),
        })?;
        return Ok(());
    }

    println!("created {} at {}", slug, store.system_dir(&slug).display());
    println!(
        "tokens: {} · style guide: {} {}",
        doc.count(),
        guide.path.display(),
        output::status_pill(guide.check_pass)
    );
    println!("next: run `loom use {slug}` to bind this project, or `loom open {slug}`");
    Ok(())
}
