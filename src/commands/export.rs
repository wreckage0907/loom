//! `loom export [slug] --format design-md`: a system in a format that other
//! tools read, on stdout.

use serde::Serialize;

use crate::cli::ExportFormat;
use crate::config::{merge_for_system, RuleLayer};
use crate::core::design_md::{write, Note, Source};
use crate::error::Result;
use crate::output;
use crate::store::LoomStore;

use super::{common, design_md};

#[derive(Debug, Serialize)]
struct ExportOutput {
    slug: String,
    format: &'static str,
    content: String,
    notes: Vec<Note>,
}

pub(crate) fn run(
    store: &LoomStore,
    slug: Option<&str>,
    format: ExportFormat,
    json: bool,
) -> Result<()> {
    let slug = common::resolve(store, slug)?.slug;
    let cfg = store.load_system_config(&slug)?;
    let tokens_css = common::read_tokens_css(store, &slug)?;
    let components = store.load_components(&slug)?;
    let merged = merge_for_system(&store.load_global_config()?, &cfg)?;
    // The rules of Loom itself and of this machine are not part of the system.
    let rules: Vec<_> = merged
        .iter()
        .filter(|rule| rule.source_layer == RuleLayer::System)
        .collect();
    let recipes: Vec<_> = components
        .iter()
        .flat_map(|set| &set.components)
        .map(|component| &component.spec)
        .collect();

    let ExportFormat::DesignMd = format;
    let written = write(&Source {
        name: &cfg.name,
        description: cfg.description.as_deref(),
        tokens_css: &tokens_css,
        rules: &rules,
        recipes: &recipes,
    });
    if json {
        return output::print_json(&ExportOutput {
            slug,
            format: "design-md",
            content: written.markdown,
            notes: written.notes,
        });
    }
    print!("{}", written.markdown);
    design_md::print_notes(&written.notes);
    Ok(())
}
