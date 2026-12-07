//! Bare `loom`: the artifact menu in a TTY, a compact snapshot otherwise.
//!
//! The non-TTY path never blocks and never starts the TUI, so CI and agents get
//! a deterministic workspace overview.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::Serialize;

use crate::browser;
use crate::catalog::{self, Catalog, Entry};
use crate::core::artifact::Kind;
use crate::error::Result;
use crate::output;
use crate::store::{LoomStore, SystemSummary};
use crate::tui::{self, Menu};

use super::common;
use super::{open, Outcome};

#[derive(Debug, Serialize)]
struct SnapshotSystem {
    slug: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    token_count: usize,
    age: String,
    bound: bool,
}

#[derive(Debug, Serialize)]
struct CategoryCount {
    kind: Kind,
    heading: &'static str,
    count: usize,
}

#[derive(Debug, Serialize)]
struct Snapshot {
    bound: Option<String>,
    systems: Vec<SnapshotSystem>,
    categories: Vec<CategoryCount>,
    next: Vec<String>,
}

fn category_counts(catalog: &Catalog) -> Vec<CategoryCount> {
    Kind::ALL
        .into_iter()
        .map(|kind| CategoryCount {
            kind,
            heading: kind.heading(),
            count: catalog
                .entries
                .iter()
                .filter(|entry| entry.kind == kind)
                .count(),
        })
        .collect()
}

fn to_snapshot_systems(systems: &[SystemSummary]) -> Vec<SnapshotSystem> {
    systems
        .iter()
        .map(|system| SnapshotSystem {
            slug: system.slug.clone(),
            name: system.name.clone(),
            description: system.description.clone(),
            token_count: system.token_count,
            age: output::format_age(system.updated_at.as_deref(), system.modified),
            bound: system.bound,
        })
        .collect()
}

fn next_steps(bound: Option<&str>, systems: &[SystemSummary]) -> Vec<String> {
    if systems.is_empty() {
        return vec![
            "loom init my-system".to_string(),
            "loom extract https://example.com --slug reference".to_string(),
        ];
    }
    let target = bound
        .map(str::to_string)
        .or_else(|| systems.first().map(|system| system.slug.clone()))
        .unwrap_or_default();
    let mut next = vec![
        format!("loom open {target}"),
        format!("loom context {target}"),
    ];
    if systems.len() > 1 {
        next.push("loom gallery".to_string());
    } else {
        next.push("loom extract https://example.com --slug reference".to_string());
    }
    next
}

fn print_snapshot(snapshot: &Snapshot) {
    if snapshot.systems.is_empty() {
        println!("loom · no systems yet");
    } else {
        let plural = if snapshot.systems.len() == 1 { "" } else { "s" };
        match &snapshot.bound {
            Some(bound) => println!(
                "loom · {} system{plural} · bound {bound}",
                snapshot.systems.len()
            ),
            None => println!("loom · {} system{plural}", snapshot.systems.len()),
        }
    }

    for system in &snapshot.systems {
        let marker = if system.bound { "●" } else { " " };
        let description = system.description.as_deref().unwrap_or(&system.name);
        println!(
            "  {marker} {:<18}  {} · {} tokens · {}",
            system.slug, description, system.token_count, system.age
        );
    }

    let artifacts: Vec<String> = snapshot
        .categories
        .iter()
        .filter(|category| category.kind != Kind::System && category.count > 0)
        .map(|category| format!("{} {}", category.kind.as_str(), category.count))
        .collect();
    if !artifacts.is_empty() {
        println!("artifacts · {}", artifacts.join(" · "));
    }

    println!("next:");
    for step in &snapshot.next {
        println!("  {step}");
    }
}

/// The project the menu is opened in: the git root of the cwd, else the cwd.
fn here() -> Option<PathBuf> {
    let cwd = fs::canonicalize(common::cwd().ok()?).ok()?;
    Some(common::project_root(&cwd))
}

/// `/Users/me/work/shop` as `~/work/shop`.
fn tilde(path: &Path) -> String {
    match dirs::home_dir().and_then(|home| path.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

fn open_entry(store: &LoomStore, entry: &Entry) -> Result<String> {
    let path = match entry.kind {
        Kind::System => {
            let global = store.load_global_config()?;
            open::fresh_style_guide(store, &global, &entry.name, false)?.0
        }
        _ => PathBuf::from(&entry.path),
    };
    browser::open(&path)?;
    Ok(format!("opened {}", entry.title))
}

fn snapshot(store: &LoomStore, systems: &[SystemSummary]) -> Result<Snapshot> {
    let bound = common::resolve_optional(store)?.map(|resolved| resolved.slug);
    let catalog = catalog::collect(store)?;
    Ok(Snapshot {
        bound: bound.clone(),
        systems: to_snapshot_systems(systems),
        categories: category_counts(&catalog),
        next: next_steps(bound.as_deref(), systems),
    })
}

/// `loom` with no subcommand.
pub(crate) fn run(store: &LoomStore, json: bool) -> Result<Outcome> {
    if json {
        let systems = store.list_systems()?;
        output::print_json(&snapshot(store, &systems)?)?;
        return Ok(Outcome::Success);
    }

    if output::is_tty() {
        let catalog = catalog::collect(store)?;
        let here = here();
        let location = here
            .as_deref()
            .map(tilde)
            .unwrap_or_else(|| "~".to_string());
        let menu = Menu::new(
            catalog.entries,
            here.map(|dir| dir.display().to_string()),
            location,
            Utc::now(),
        );
        tui::run_menu(menu, &mut |entry| open_entry(store, entry))?;
        return Ok(Outcome::Success);
    }

    let systems = store.list_systems()?;
    print_snapshot(&snapshot(store, &systems)?);
    Ok(Outcome::Success)
}
