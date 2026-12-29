//! `loom component [name]` — list a system's component recipes or print one.

use serde::Serialize;

use crate::core::components::{first_sentence, Component, ComponentSet, Level};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::LoomStore;

use super::common;

/// Which part of a recipe to print.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    All,
    Css,
    Html,
}

impl Part {
    pub(crate) fn from_flags(css: bool, html: bool) -> Self {
        if css {
            Self::Css
        } else if html {
            Self::Html
        } else {
            Self::All
        }
    }
}

/// One recipe as `context` and `component --json` report it (no file bodies).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComponentEntry {
    name: String,
    level: Level,
    title: String,
    /// First sentence of the summary: the rule to read before use.
    rule: String,
    summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    import: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    variants: Vec<String>,
    sizes: Vec<String>,
    states: Vec<String>,
    notes: Vec<String>,
    css_path: String,
    html_path: String,
}

pub(crate) fn entry(store: &LoomStore, slug: &str, component: &Component) -> ComponentEntry {
    let spec = &component.spec;
    let dir = store.components_dir(slug);
    ComponentEntry {
        name: spec.name.clone(),
        level: spec.level,
        title: spec.title.clone(),
        rule: first_sentence(&spec.summary).to_string(),
        summary: spec.summary.clone(),
        root: spec.root.clone(),
        import: spec.import.clone(),
        code: spec.code.clone(),
        source: spec.source.clone(),
        variants: spec.variants.clone(),
        sizes: spec.sizes.clone(),
        states: spec.states.clone(),
        notes: spec.notes.clone(),
        css_path: dir.join(format!("{}.css", spec.name)).display().to_string(),
        html_path: dir
            .join(format!("{}.html", spec.name))
            .display()
            .to_string(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListOutput {
    slug: String,
    components_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<crate::core::components::ComponentSource>,
    components: Vec<ComponentEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailOutput {
    slug: String,
    #[serde(flatten)]
    entry: ComponentEntry,
    css: String,
    html: String,
}

pub(crate) fn run(
    store: &LoomStore,
    name: Option<&str>,
    system: Option<&str>,
    part: Part,
    json: bool,
) -> Result<()> {
    let resolved = common::resolve(store, system)?;
    let slug = resolved.slug.clone();
    store.load_system_config(&slug)?;
    let set = store.load_components(&slug)?;

    let Some(name) = name else {
        return list(store, &slug, set.as_ref(), part, json);
    };

    let Some(set) = set else {
        return Err(no_components(store, &slug));
    };
    let Some(component) = set.get(name) else {
        return Err(LoomError::not_found(
            format!("system `{slug}` has no component `{name}`"),
            format!(
                "Run `loom component --system {slug}` to list them: {}.",
                set.names().join(", ")
            ),
        ));
    };

    match part {
        Part::Css if json => output::print_json(&serde_json::json!({
            "slug": slug, "name": name, "css": component.css,
        }))?,
        Part::Html if json => output::print_json(&serde_json::json!({
            "slug": slug, "name": name, "html": component.html,
        }))?,
        Part::Css => print_raw(&component.css),
        Part::Html => print_raw(&component.html),
        Part::All if json => output::print_json(&DetailOutput {
            slug: slug.clone(),
            entry: entry(store, &slug, component),
            css: component.css.clone(),
            html: component.html.clone(),
        })?,
        Part::All => print_detail(store, &slug, component),
    }
    Ok(())
}

fn list(
    store: &LoomStore,
    slug: &str,
    set: Option<&ComponentSet>,
    part: Part,
    json: bool,
) -> Result<()> {
    if part == Part::Css {
        let Some(set) = set else {
            return Err(no_components(store, slug));
        };
        if json {
            return output::print_json(&serde_json::json!({
                "slug": slug, "names": set.names(), "css": set.bundle_css(),
            }));
        }
        print_raw(&set.bundle_css());
        return Ok(());
    }

    if json {
        return output::print_json(&ListOutput {
            slug: slug.to_string(),
            components_dir: store.components_dir(slug).display().to_string(),
            source: set.and_then(|s| s.manifest.source.clone()),
            components: set
                .map(|s| s.components.iter().map(|c| entry(store, slug, c)).collect())
                .unwrap_or_default(),
        });
    }

    let Some(set) = set.filter(|s| !s.components.is_empty()) else {
        println!("{slug} ships no component recipes");
        println!(
            "add them under {} (see `loom component --help`)",
            store.components_dir(slug).display()
        );
        return Ok(());
    };
    let width = set
        .components
        .iter()
        .map(|c| c.spec.name.len())
        .max()
        .unwrap_or(0);
    for (title, level) in [("pages", Level::Page), ("components", Level::Component)] {
        let count = set.at(level).count();
        if count == 0 {
            continue;
        }
        println!("{title} · {slug} · {count}");
        for component in set.at(level) {
            println!(
                "  {:width$}  {}",
                component.spec.name,
                first_sentence(&component.spec.summary)
            );
        }
    }
    println!(
        "next: `loom component <name>` for one recipe · `loom component --css` for the bundle"
    );
    Ok(())
}

fn print_detail(store: &LoomStore, slug: &str, component: &Component) {
    let e = entry(store, slug, component);
    println!("# {} · {}", e.title, e.name);
    println!("{}", e.summary);
    println!("level:    {}", e.level.as_str());
    if let Some(root) = &e.root {
        println!("root:     .{root}");
    }
    if let Some(import) = &e.import {
        println!("import:   {import}");
    }
    if let Some(code) = &e.code {
        println!("app code: {code}");
    }
    if let Some(source) = &e.source {
        println!("source:   {source}");
    }
    for (label, values) in [
        ("variants", &e.variants),
        ("sizes", &e.sizes),
        ("states", &e.states),
    ] {
        if !values.is_empty() {
            println!("{label}: {}", values.join(", "));
        }
    }
    if !e.notes.is_empty() {
        println!("## Notes");
        for note in &e.notes {
            println!("- {note}");
        }
    }
    println!("## CSS  ({})", e.css_path);
    println!("{}", component.css.trim_end());
    println!("## HTML  ({})", e.html_path);
    println!("{}", component.html.trim_end());
}

fn print_raw(text: &str) {
    print!("{text}");
    if !text.ends_with('\n') {
        println!();
    }
}

fn no_components(store: &LoomStore, slug: &str) -> LoomError {
    LoomError::not_found(
        format!("system `{slug}` ships no component recipes"),
        format!(
            "Add `components.yaml` plus `<name>.css`/`<name>.html` under {}.",
            store.components_dir(slug).display()
        ),
    )
}
