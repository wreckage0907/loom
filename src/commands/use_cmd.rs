//! `loom use <slug>` — bind a directory to a system in the global config.

use std::path::Path;

use serde::Serialize;

use crate::error::Result;
use crate::output;
use crate::store::LoomStore;

use super::common;

#[derive(Debug, Serialize)]
struct UseOutput {
    slug: String,
    directory: String,
}

pub(crate) fn run(store: &LoomStore, slug: &str, dir: Option<&Path>, json: bool) -> Result<()> {
    let directory = match dir {
        Some(dir) => dir.to_path_buf(),
        None => common::cwd()?,
    };
    let canonical = store.bind_directory(&directory, slug)?;

    if json {
        output::print_json(&UseOutput {
            slug: slug.to_string(),
            directory: canonical.display().to_string(),
        })?;
        return Ok(());
    }

    println!("bound {} → {}", canonical.display(), slug);
    println!("next: run `loom open {slug}` or `loom context {slug} --json`");
    Ok(())
}
