//! `loom rename` — rename a system slug or a CSS custom property.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::core::tokens::{
    parse_tokens_css, rename_token_in_css, rename_token_in_json, token_doc_to_json, token_name,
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

/// The recipe files that name the token, with the new name in place, and how
/// often it occurred. The manifest counts too: its canvas is a token.
fn renamed_recipes(
    store: &LoomStore,
    slug: &str,
    old: &str,
    new: &str,
) -> Result<(Vec<(PathBuf, String)>, usize)> {
    let Some(set) = store.load_components(slug)? else {
        return Ok((Vec::new(), 0));
    };
    let dir = store.components_dir(slug);
    let manifest = store.components_manifest_path(slug);
    let text = common::read_text(&manifest, "components manifest")?;
    let mut files = vec![(manifest, text)];
    for recipe in set.components {
        let name = &recipe.spec.name;
        files.push((dir.join(format!("{name}.css")), recipe.css));
        files.push((dir.join(format!("{name}.html")), recipe.html));
    }
    let mut total = 0;
    files.retain_mut(|(_, text)| {
        let (renamed, count) = rename_token_in_css(text, old, new);
        *text = renamed;
        total += count;
        count > 0
    });
    Ok((files, total))
}

fn rename_token(
    store: &LoomStore,
    old: &str,
    new: &str,
    system: Option<&str>,
    json: bool,
) -> Result<()> {
    if token_name(new).is_none() {
        return Err(LoomError::usage(
            format!("`{new}` is not a token name"),
            "Use letters, digits, `-` and `_` after `--`, such as `--color-brand`.",
        ));
    }
    let resolved = common::resolve(store, system)?;
    let slug = resolved.slug.clone();
    let cfg = store.load_system_config(&slug)?;
    let global = store.load_global_config()?;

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

    // Read before anything is written, so a broken manifest changes nothing.
    let (mut files, recipe_count) = renamed_recipes(store, &slug, old, new)?;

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

    // The old name is looked up in tokens.css. It goes last, so a rename that
    // stops partway can be run again.
    files.extend(common::tokens_files(store, &slug, &new_css, &json_value)?);
    store::atomic_write_all(&files)?;
    let guide = common::write_style_guide(store, &slug, &cfg, &global)?;

    let replacements = css_count + json_count + recipe_count;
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
