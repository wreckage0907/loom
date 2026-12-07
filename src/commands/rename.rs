//! `loom rename` — rename a system slug or a CSS custom property.

use std::fs;

use serde::Serialize;

use crate::core::tokens::{
    parse_tokens_css, rename_token_in_css, rename_token_in_json, token_doc_to_json,
};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RenameOutput {
    mode: String,
    old: String,
    new: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    replacements: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bindings_updated: Option<usize>,
    path: String,
}

fn rename_token(
    store: &LoomStore,
    old: &str,
    new: &str,
    system: Option<&str>,
    json: bool,
) -> Result<()> {
    let resolved = common::resolve(store, system)?;
    let slug = resolved.slug.clone();
    store.load_system_config(&slug)?;

    let css = common::read_tokens_css(store, &slug)?;
    if css.trim().is_empty() {
        return Err(LoomError::not_found(
            format!("system `{slug}` has no tokens.css"),
            "Run `loom extract` or `loom init` to create tokens first.",
        ));
    }

    let (new_css, css_count) = rename_token_in_css(&css, old, new);
    if css_count == 0 {
        return Err(LoomError::usage(
            format!("token `{old}` not found in {slug}/tokens.css"),
            format!("Run `loom show {slug} --json` to inspect token names."),
        ));
    }

    let mut json_count = 0;
    let tokens_json_path = store.tokens_json_path(&slug);
    let json_value = match common::read_optional(&tokens_json_path, "tokens.json")? {
        Some(text) => {
            let mut value = serde_json::from_str::<serde_json::Value>(&text)
                .unwrap_or_else(|_| token_doc_to_json(&parse_tokens_css(&new_css)));
            json_count = rename_token_in_json(&mut value, old, new);
            value
        }
        None => token_doc_to_json(&parse_tokens_css(&new_css)),
    };

    common::write_tokens_files(store, &slug, &new_css, Some(json_value))?;
    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    let replacements = css_count + json_count;
    if json {
        output::print_json(&RenameOutput {
            mode: "token".to_string(),
            old: old.to_string(),
            new: new.to_string(),
            system: Some(slug.clone()),
            replacements: Some(replacements),
            bindings_updated: None,
            path: store.tokens_css_path(&slug).display().to_string(),
        })?;
        return Ok(());
    }

    println!("renamed `{old}` → `{new}` in {slug}");
    println!("replacements: {replacements}");
    println!(
        "style guide: {} {}",
        guide.path.display(),
        output::status_pill(guide.check_pass)
    );
    Ok(())
}

fn rename_system(store: &LoomStore, old: &str, new: &str, json: bool) -> Result<()> {
    store::validate_slug(old)?;
    store::validate_slug(new)?;

    if !store.system_exists(old) {
        return Err(LoomError::not_found(
            format!("system `{old}` not found"),
            "Run `loom list` to see installed systems.",
        ));
    }
    if store.system_exists(new) {
        return Err(LoomError::usage(
            format!("system `{new}` already exists"),
            "Pick a different slug, or remove the existing system first.",
        ));
    }

    let old_dir = store.system_dir(old);
    let new_dir = store.system_dir(new);
    let mut cfg = store.load_system_config(old)?;
    cfg.slug = new.to_string();

    fs::rename(&old_dir, &new_dir).map_err(|err| {
        LoomError::io(
            format!(
                "failed to rename `{}` to `{}`",
                old_dir.display(),
                new_dir.display()
            ),
            "Check permissions on the systems directory and retry.",
            err,
        )
    })?;
    store.save_system_config(&cfg)?;

    let bindings_updated = store.with_global_config(|global| {
        let mut updated = 0;
        for slug in global.bindings.values_mut() {
            if slug == old {
                *slug = new.to_string();
                updated += 1;
            }
        }
        Ok(updated)
    })?;

    let guide = common::write_style_guide(
        store,
        new,
        &store.load_system_config(new)?,
        &store.load_global_config()?,
    )?;

    if json {
        output::print_json(&RenameOutput {
            mode: "system".to_string(),
            old: old.to_string(),
            new: new.to_string(),
            system: None,
            replacements: None,
            bindings_updated: Some(bindings_updated),
            path: new_dir.display().to_string(),
        })?;
        return Ok(());
    }

    println!("renamed system `{old}` → `{new}`");
    println!(
        "bindings updated: {bindings_updated} · path: {}",
        new_dir.display()
    );
    println!(
        "style guide: {} {}",
        guide.path.display(),
        output::status_pill(guide.check_pass)
    );
    Ok(())
}

pub(crate) fn run(
    store: &LoomStore,
    old: &str,
    new: &str,
    system: Option<&str>,
    token: bool,
    json: bool,
) -> Result<()> {
    if token || old.starts_with("--") {
        rename_token(store, old, new, system, json)
    } else {
        rename_system(store, old, new, json)
    }
}
