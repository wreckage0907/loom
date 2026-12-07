//! `loom open [slug|kind/name|file]`: generate-if-stale and launch the visual
//! truth.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::browser;
use crate::config::GlobalConfig;
use crate::core::artifact::parse_artifact_id;
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::LoomStore;

use super::common;

#[derive(Debug, Serialize)]
struct OpenOutput {
    /// System slug or file path that was opened.
    target: String,
    kind: String,
    path: String,
    generated: bool,
    check_pass: Option<bool>,
    viewer: String,
    opened: bool,
}

fn launch(path: &Path, no_open: bool) -> Result<bool> {
    if no_open {
        return Ok(false);
    }
    browser::open(path)?;
    Ok(true)
}

/// The style guide's path, rendered first when it is stale or `regenerate`
/// is set. The check result is `Some` only when the page was rendered.
pub(crate) fn fresh_style_guide(
    store: &LoomStore,
    global: &GlobalConfig,
    slug: &str,
    regenerate: bool,
) -> Result<(PathBuf, Option<bool>)> {
    let path = store.style_guide_path(slug);
    if !regenerate && !store.style_guide_is_stale(slug) {
        return Ok((path, None));
    }
    let cfg = store.load_system_config(slug)?;
    let written = common::write_style_guide(store, slug, &cfg, global)?;
    Ok((path, Some(written.check_pass)))
}

pub(crate) fn run(
    store: &LoomStore,
    target: Option<&str>,
    no_open: bool,
    regenerate: bool,
    json: bool,
) -> Result<()> {
    let global = store.load_global_config()?;

    if let Some(target) = target {
        let stored =
            parse_artifact_id(target).map(|(kind, name)| store.artifact_page_path(kind, name));
        if let Some(page) = &stored {
            if !page.is_file() && !Path::new(target).is_file() {
                return Err(LoomError::not_found(
                    format!("no stored artifact `{target}`"),
                    "Run `loom list --kind all` to see artifact ids.",
                ));
            }
        }
        let (path, kind) = match &stored {
            Some(page) if page.is_file() => (page.as_path(), "artifact"),
            _ => (Path::new(target), "file"),
        };
        if path.is_file() {
            let viewer = "browser";
            let opened = launch(path, no_open)?;
            if json {
                output::print_json(&OpenOutput {
                    target: target.to_string(),
                    kind: kind.to_string(),
                    path: path.display().to_string(),
                    generated: false,
                    check_pass: None,
                    viewer: viewer.to_string(),
                    opened,
                })?;
            } else if opened {
                println!("opened {} in the {viewer}", path.display());
            } else {
                println!("{}", path.display());
            }
            return Ok(());
        }
        if target.contains('/') || target.ends_with(".html") || target.ends_with(".htm") {
            return Err(LoomError::not_found(
                format!("no such file: {target}"),
                "Pass an existing `.html` artifact or a system slug.",
            ));
        }
    }

    let resolved = common::resolve(store, target)?;
    // Loaded for its validation: a broken system config fails here, not later.
    resolved.load_config()?;
    let slug = resolved.slug.clone();

    let (guide_path, check_pass) = fresh_style_guide(store, &global, &slug, regenerate)?;
    let generated = check_pass.is_some();

    let viewer = "browser";
    let opened = launch(&guide_path, no_open)?;

    if json {
        output::print_json(&OpenOutput {
            target: slug,
            kind: "system".to_string(),
            path: guide_path.display().to_string(),
            generated,
            check_pass,
            viewer: viewer.to_string(),
            opened,
        })?;
        return Ok(());
    }

    if generated {
        match check_pass {
            Some(true) => println!(
                "rendered {} {}",
                guide_path.display(),
                output::status_pill(true)
            ),
            Some(false) => println!(
                "rendered {} {}",
                guide_path.display(),
                output::status_pill(false)
            ),
            None => println!("rendered {}", guide_path.display()),
        }
    }
    if opened {
        println!("opened in the {viewer}");
    } else {
        println!("{}", guide_path.display());
        println!("next: run `loom open {slug}` without --no-open to launch it");
    }
    Ok(())
}
