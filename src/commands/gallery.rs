//! `loom gallery [slugs…]` — one side-by-side candidate comparison page.

use std::path::Path;

use serde::Serialize;

use crate::browser;
use crate::config::SystemConfig;
use crate::core::gallery::{render_gallery, GalleryCandidate};
use crate::core::tokens::{parse_tokens_css, TokenDocument};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

#[derive(Debug, Serialize)]
struct GalleryOutput {
    slugs: Vec<String>,
    path: String,
    opened: bool,
}

struct LoadedCandidate {
    cfg: SystemConfig,
    doc: TokenDocument,
    provenance: String,
    is_bound: bool,
}

pub(crate) fn run(
    store: &LoomStore,
    slugs: &[String],
    no_open: bool,
    output_path: Option<&Path>,
    json: bool,
) -> Result<()> {
    let global = store.load_global_config()?;

    let slugs: Vec<String> = if slugs.is_empty() {
        let systems = store.list_systems()?;
        if systems.is_empty() {
            return Err(LoomError::not_found(
                "no systems to compare",
                "Create candidates with `loom init <slug>` or `loom extract <url> --slug <slug>`.",
            ));
        }
        systems.into_iter().map(|system| system.slug).collect()
    } else {
        slugs.to_vec()
    };

    let mut loaded = Vec::with_capacity(slugs.len());
    for slug in &slugs {
        let cfg = store.load_system_config(slug)?;
        let css = common::read_tokens_css(store, slug)?;
        let doc = parse_tokens_css(&css);
        let provenance = common::provenance_text(&cfg);
        let is_bound = global.bindings.values().any(|value| value == slug);
        loaded.push(LoadedCandidate {
            cfg,
            doc,
            provenance,
            is_bound,
        });
    }

    let candidates: Vec<GalleryCandidate<'_>> = slugs
        .iter()
        .zip(loaded.iter())
        .map(|(slug, candidate)| GalleryCandidate {
            slug,
            name: &candidate.cfg.name,
            provenance: &candidate.provenance,
            token_doc: &candidate.doc,
            token_count: candidate.doc.count(),
            is_bound: candidate.is_bound,
        })
        .collect();

    let html = render_gallery(&candidates);

    let path = match output_path {
        Some(path) => path.to_path_buf(),
        None => store
            .gallery_cache_dir()
            .join(format!("gallery-{}.html", slugs.join("-"))),
    };
    store::atomic_write(&path, html.as_bytes())?;

    let opened = if no_open {
        false
    } else {
        browser::open(&path)?;
        true
    };

    if json {
        output::print_json(&GalleryOutput {
            slugs,
            path: path.display().to_string(),
            opened,
        })?;
        return Ok(());
    }

    println!(
        "gallery · {} candidate{}{}",
        candidates.len(),
        if candidates.len() == 1 { "" } else { "s" },
        if opened { " · opened in browser" } else { "" }
    );
    println!("{}", path.display());
    if !opened {
        println!("next: open the file above, then bind a winner with `loom use <slug>`");
    }
    Ok(())
}
