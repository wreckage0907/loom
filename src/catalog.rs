//! The artifact menu: design systems, stored artifacts, and the artboards
//! that predate `artifacts/` (they stay in `systems/<slug>/artifacts/`).
//!
//! `loom list --kind` prints it and the bare `loom` TUI renders it. Order is
//! deterministic: menu kind order, then title (case-insensitive), then id.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;

use crate::commands::common::title_from_slug;
use crate::core::artifact::{artifact_id, page_title, Kind};
use crate::error::Result;
use crate::store::LoomStore;

/// One row of the menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// What `loom open` accepts: `<kind>/<name>`, a system slug, or a page path.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The page that opens in the browser.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// Last modification of the page (RFC 3339, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// True for artboards still stored inside their system directory.
    pub legacy: bool,
    /// Projects bound to the system (systems only).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bound_dirs: Vec<String>,
}

/// The whole menu plus anything that was skipped while reading it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}

impl Catalog {
    /// Entries that belong to `project`: artifacts made for it, systems bound
    /// to it, and legacy artboards of those systems.
    pub fn for_project(&self, project: &str) -> Vec<&Entry> {
        let bound: Vec<&str> = self
            .entries
            .iter()
            .filter(|entry| entry.kind == Kind::System)
            .filter(|entry| entry.bound_dirs.iter().any(|dir| dir == project))
            .map(|entry| entry.name.as_str())
            .collect();
        self.entries
            .iter()
            .filter(|entry| match entry.kind {
                Kind::System => bound.contains(&entry.name.as_str()),
                _ if entry.legacy => entry
                    .system
                    .as_deref()
                    .is_some_and(|system| bound.contains(&system)),
                _ => entry.project.as_deref() == Some(project),
            })
            .collect()
    }
}

fn rfc3339(time: Option<SystemTime>) -> Option<String> {
    time.map(|time| DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Secs, true))
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

fn legacy_pages(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut pages: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("html"))
        })
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| !name.starts_with('.'))
        })
        .collect();
    pages.sort();
    pages
}

/// Build the menu from the store.
pub fn collect(store: &LoomStore) -> Result<Catalog> {
    let mut catalog = Catalog::default();

    for system in store.list_systems()? {
        let guide = store.style_guide_path(&system.slug);
        catalog.entries.push(Entry {
            id: system.slug.clone(),
            kind: Kind::System,
            name: system.slug.clone(),
            title: system.name.clone(),
            label: None,
            system: None,
            project: None,
            path: guide.display().to_string(),
            created: None,
            updated: system
                .updated_at
                .clone()
                .or_else(|| rfc3339(system.modified)),
            legacy: false,
            bound_dirs: system.bound_dirs.clone(),
        });

        for page in legacy_pages(&store.artifacts_dir(&system.slug)) {
            let stem = page
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_string();
            let title = fs::read_to_string(&page)
                .ok()
                .and_then(|html| page_title(&html))
                .unwrap_or_else(|| title_from_slug(&stem));
            catalog.entries.push(Entry {
                id: page.display().to_string(),
                kind: Kind::Artboard,
                name: stem,
                title,
                label: None,
                system: Some(system.slug.clone()),
                project: None,
                path: page.display().to_string(),
                created: None,
                updated: rfc3339(modified(&page)),
                legacy: true,
                bound_dirs: Vec::new(),
            });
        }
    }

    let listing = store.list_stored_artifacts()?;
    catalog.warnings = listing.warnings;
    for artifact in listing.artifacts {
        let sidecar = artifact.sidecar;
        catalog.entries.push(Entry {
            id: artifact_id(sidecar.kind, &artifact.name),
            kind: sidecar.kind,
            name: artifact.name,
            title: sidecar.title,
            label: sidecar.label,
            system: sidecar.system,
            project: sidecar.project,
            path: artifact.page.display().to_string(),
            created: Some(sidecar.created),
            updated: rfc3339(artifact.modified),
            legacy: false,
            bound_dirs: Vec::new(),
        });
    }

    catalog.entries.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(catalog)
}
