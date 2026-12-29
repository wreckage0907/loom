//! `~/.loom/` filesystem store: paths, atomic writes, config CRUD, and
//! repo→system resolution.

use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;

use crate::config::{deserialize_yaml, serialize_yaml, GlobalConfig, SystemConfig};
use crate::core::artifact::{validate_sidecar, Kind, Sidecar};
use crate::core::components::{validate_manifest, Component, ComponentManifest, ComponentSet};
use crate::core::names;
use crate::error::{LoomError, Result};

/// Root directory name appended to `$HOME` when `LOOM_HOME` is not set.
const DEFAULT_HOME_DIR: &str = ".loom";

/// A handle to the global loom store (normally `~/.loom/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoomStore {
    root: PathBuf,
}

/// Default store location: `$LOOM_HOME` if set, else `~/.loom`.
pub fn default_root() -> Result<PathBuf> {
    if let Some(home) = env::var_os("LOOM_HOME") {
        if !home.is_empty() {
            return Ok(PathBuf::from(home));
        }
    }
    dirs::home_dir()
        .map(|home| home.join(DEFAULT_HOME_DIR))
        .ok_or_else(|| {
            LoomError::not_found(
                "could not determine the home directory for ~/.loom",
                "Set `LOOM_HOME=/path/to/.loom` (or `HOME`) and retry.",
            )
        })
}

/// Validate a system slug: lowercase ASCII alphanumerics and hyphens only,
/// 1-64 characters. Rejects path traversal and separators by construction.
pub fn validate_slug(slug: &str) -> Result<()> {
    names::check_slug(slug.as_bytes()).map_err(|problem| {
        LoomError::usage(
            format!("invalid system slug `{slug}`: {}", problem.slug_reason()),
            "Use 1-64 lowercase ASCII letters, digits, and hyphens (for example `acme-admin`).",
        )
    })
}

/// Validate an artifact file name (no extension): alphanumerics, hyphens, and
/// underscores. Rejects path separators, `..`, and leading dots.
pub fn validate_artifact_name(name: &str) -> Result<()> {
    names::check_artifact_name(name.as_bytes()).map_err(|problem| {
        LoomError::usage(
            format!(
                "invalid artifact name `{name}`: {}",
                problem.artifact_reason()
            ),
            "Use ASCII letters, digits, hyphens, and underscores (no slashes or `..`).",
        )
    })
}

/// Write `bytes` to `path` atomically (temp file in the parent dir + rename),
/// creating parent directories as needed.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    replace(stage(path, bytes)?, path)
}

/// Write files that belong together, in this order. All of them are staged
/// before the first is replaced, so a folder that is not writable or a full
/// disk leaves every file as it was.
pub fn atomic_write_all(files: &[(PathBuf, String)]) -> Result<()> {
    let staged = files
        .iter()
        .map(|(path, text)| Ok((stage(path, text.as_bytes())?, path)))
        .collect::<Result<Vec<_>>>()?;
    for (temp, path) in staged {
        replace(temp, path)?;
    }
    Ok(())
}

fn stage(path: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile> {
    let parent = path.parent().ok_or_else(|| {
        LoomError::usage(
            format!("cannot write `{}`: no parent directory", path.display()),
            "Pass a file path with a parent directory.",
        )
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        LoomError::io(
            format!("failed to create `{}`", parent.display()),
            format!("Check permissions on `{}` and retry.", parent.display()),
            err,
        )
    })?;

    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|err| {
        LoomError::io(
            format!("failed to create a temp file in `{}`", parent.display()),
            format!("Check that `{}` is writable.", parent.display()),
            err,
        )
    })?;

    temp.write_all(bytes).map_err(|err| {
        LoomError::io(
            format!("failed to write `{}`", path.display()),
            format!("Check that `{}` is writable.", parent.display()),
            err,
        )
    })?;
    temp.as_file().sync_all().map_err(|err| {
        LoomError::io(
            format!("failed to flush `{}`", path.display()),
            format!("Check permissions on `{}` and retry.", parent.display()),
            err,
        )
    })?;
    Ok(temp)
}

fn replace(temp: tempfile::NamedTempFile, path: &Path) -> Result<()> {
    temp.persist(path).map_err(|err| {
        LoomError::io(
            format!("failed to replace `{}`", path.display()),
            format!("Check permissions on `{}` and retry.", path.display()),
            err.error,
        )
    })?;
    Ok(())
}

/// Guard returned by [`LoomStore::lock_global_config`]. The advisory lock is
/// released when this value is dropped (and by the OS on process exit).
#[derive(Debug)]
pub struct ConfigLock {
    file: File,
}

impl Drop for ConfigLock {
    fn drop(&mut self) {
        let _ = fs4::FileExt::unlock(&self.file);
    }
}

impl LoomStore {
    /// Open the default store (`$LOOM_HOME` or `~/.loom`). Does not create it.
    pub fn open_default() -> Result<Self> {
        Ok(Self {
            root: default_root()?,
        })
    }

    /// Use an explicit root (useful for tests and `LOOM_HOME` overrides).
    pub fn with_root(path: PathBuf) -> Self {
        Self { root: path }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn global_config_path(&self) -> PathBuf {
        self.root.join("loom.yaml")
    }

    pub fn harvest_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("harvests")
    }

    pub fn gallery_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("gallery")
    }

    pub fn systems_dir(&self) -> PathBuf {
        self.root.join("systems")
    }

    pub fn system_dir(&self, slug: &str) -> PathBuf {
        self.systems_dir().join(slug)
    }

    pub fn system_config_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("loom.yaml")
    }

    pub fn tokens_css_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("tokens.css")
    }

    /// The DESIGN.md that the system was last imported or updated from.
    pub fn imported_design_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("DESIGN.imported.md")
    }

    pub fn tokens_json_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("tokens.json")
    }

    pub fn style_guide_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("style-guide.html")
    }

    pub fn screenshot_path(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("screenshot.png")
    }

    pub fn artifacts_dir(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("artifacts")
    }

    pub fn components_dir(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("components")
    }

    pub fn components_manifest_path(&self, slug: &str) -> PathBuf {
        self.components_dir(slug).join("components.yaml")
    }

    /// Root of every stored artifact (all kinds but `system`).
    pub fn artifacts_root(&self) -> PathBuf {
        self.root.join("artifacts")
    }

    pub fn artifact_kind_dir(&self, kind: Kind) -> PathBuf {
        self.artifacts_root().join(kind.as_str())
    }

    pub fn artifact_page_path(&self, kind: Kind, name: &str) -> PathBuf {
        self.artifact_kind_dir(kind).join(format!("{name}.html"))
    }

    pub fn artifact_sidecar_path(&self, kind: Kind, name: &str) -> PathBuf {
        self.artifact_kind_dir(kind).join(format!("{name}.yaml"))
    }

    /// Write a stored artifact's page, then its sidecar. Refuses to replace an
    /// existing artifact unless `force` is set.
    pub fn write_artifact(
        &self,
        name: &str,
        html: &str,
        sidecar: &Sidecar,
        force: bool,
    ) -> Result<PathBuf> {
        validate_artifact_name(name)?;
        let kind = sidecar.kind;
        validate_sidecar(sidecar, kind).map_err(|problem| {
            LoomError::usage(
                format!(
                    "invalid {} artifact `{name}`: {}",
                    kind.as_str(),
                    problem.message()
                ),
                "Fix the flag that set that field and run the command again.",
            )
        })?;
        let page = self.artifact_page_path(kind, name);
        let sidecar_path = self.artifact_sidecar_path(kind, name);
        if !force && (page.exists() || sidecar_path.exists()) {
            return Err(LoomError::usage(
                format!("{} artifact `{name}` already exists", kind.as_str()),
                format!(
                    "Edit `{}` directly, or pass `--force` to replace it.",
                    page.display()
                ),
            ));
        }
        let yaml = serialize_yaml(sidecar, "artifact sidecar")?;
        atomic_write(&page, html.as_bytes())?;
        atomic_write(&sidecar_path, yaml.as_bytes())?;
        Ok(page)
    }

    /// Read and validate a stored artifact's sidecar.
    pub fn load_sidecar(&self, kind: Kind, name: &str) -> Result<Sidecar> {
        let path = self.artifact_sidecar_path(kind, name);
        let text = fs::read_to_string(&path).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LoomError::not_found(
                    format!("{kind} artifact `{name}` not found", kind = kind.as_str()),
                    "Run `loom list --kind all` to see stored artifacts.",
                )
            } else {
                LoomError::io(
                    format!("failed to read `{}`", path.display()),
                    format!("Check permissions on `{}`.", path.display()),
                    err,
                )
            }
        })?;
        let source = path.display().to_string();
        let sidecar: Sidecar = deserialize_yaml(&text, &source)?;
        validate_sidecar(&sidecar, kind).map_err(|problem| {
            LoomError::config(
                format!("invalid sidecar `{source}`: {}", problem.message()),
                format!("Fix `{source}` (see docs/storage.md for the schema)."),
            )
        })?;
        Ok(sidecar)
    }

    /// When `page` is a stored artifact's HTML file, its kind and name.
    pub fn stored_artifact_of(&self, page: &Path) -> Option<(Kind, String)> {
        let page = fs::canonicalize(page).ok()?;
        let root = fs::canonicalize(self.artifacts_root()).ok()?;
        let relative = page.strip_prefix(&root).ok()?;
        let mut parts = relative.components();
        let kind = Kind::parse(parts.next()?.as_os_str().to_str()?)?;
        let file = parts.next()?.as_os_str().to_str()?;
        if parts.next().is_some() {
            return None;
        }
        let name = file.strip_suffix(".html")?;
        validate_artifact_name(name).ok()?;
        Some((kind, name.to_string()))
    }

    /// Every stored artifact with a valid sidecar and page, sorted by kind
    /// then name. Problems are returned as warnings so one bad file never
    /// hides the rest of the menu.
    pub fn list_stored_artifacts(&self) -> Result<StoredListing> {
        let mut listing = StoredListing::default();
        for kind in Kind::STORED {
            let dir = self.artifact_kind_dir(kind);
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut names: Vec<String> = entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| {
                    let file = entry.file_name().to_str()?.to_string();
                    file.strip_suffix(".yaml").map(str::to_string)
                })
                .filter(|name| !name.starts_with('.'))
                .collect();
            names.sort();
            for name in names {
                if validate_artifact_name(&name).is_err() {
                    listing.warnings.push(format!(
                        "skipped `{}`: not a valid artifact name",
                        dir.join(format!("{name}.yaml")).display()
                    ));
                    continue;
                }
                let page = self.artifact_page_path(kind, &name);
                if !page.is_file() {
                    listing.warnings.push(format!(
                        "skipped {}/{name}: `{}` is missing",
                        kind.as_str(),
                        page.display()
                    ));
                    continue;
                }
                match self.load_sidecar(kind, &name) {
                    Ok(sidecar) => {
                        let modified = fs::metadata(&page).and_then(|meta| meta.modified()).ok();
                        listing.artifacts.push(StoredArtifact {
                            name,
                            page,
                            sidecar,
                            modified,
                        });
                    }
                    Err(error) => listing
                        .warnings
                        .push(format!("skipped {}/{name}: {error}", kind.as_str())),
                }
            }
        }
        Ok(listing)
    }

    /// Load a system's component recipes. `Ok(None)` when it ships none.
    ///
    /// Errors are config errors (exit 2): an invalid manifest, or a manifest
    /// entry whose `<name>.css` / `<name>.html` is missing.
    pub fn load_components(&self, slug: &str) -> Result<Option<ComponentSet>> {
        validate_slug(slug)?;
        let path = self.components_manifest_path(slug);
        if !path.exists() {
            return Ok(None);
        }
        let shown = path.display().to_string();
        let read = |file: &Path| {
            fs::read_to_string(file).map_err(|err| {
                LoomError::io(
                    format!("failed to read `{}`", file.display()),
                    format!("Check permissions on `{}` and retry.", file.display()),
                    err,
                )
            })
        };
        let manifest: ComponentManifest =
            crate::config::schema::deserialize_yaml(&read(&path)?, &shown)?;
        let problems = validate_manifest(&manifest);
        if !problems.is_empty() {
            return Err(LoomError::config(
                format!(
                    "invalid components manifest {shown}: {}",
                    problems.join("; ")
                ),
                format!("Fix {shown} and run `loom doctor`."),
            ));
        }
        let dir = self.components_dir(slug);
        let mut components = Vec::with_capacity(manifest.components.len());
        for spec in &manifest.components {
            let mut files = Vec::with_capacity(2);
            for ext in ["css", "html"] {
                let file = dir.join(format!("{}.{ext}", spec.name));
                if !file.is_file() {
                    return Err(LoomError::config(
                        format!(
                            "component `{}` is in {shown} but `{}` is missing",
                            spec.name,
                            file.display()
                        ),
                        format!(
                            "Add `{}` or remove `{}` from the manifest.",
                            file.display(),
                            spec.name
                        ),
                    ));
                }
                files.push(read(&file)?);
            }
            let html = files.pop().unwrap_or_default();
            let css = files.pop().unwrap_or_default();
            components.push(Component {
                spec: spec.clone(),
                css,
                html,
            });
        }
        Ok(Some(ComponentSet {
            manifest,
            components,
        }))
    }

    pub fn critic_dir(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("critic")
    }

    pub fn evaluations_dir(&self, slug: &str) -> PathBuf {
        self.system_dir(slug).join("evaluations")
    }

    fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            self.root.clone(),
            self.harvest_cache_dir(),
            self.gallery_cache_dir(),
            self.systems_dir(),
        ] {
            fs::create_dir_all(&dir).map_err(|err| {
                LoomError::io(
                    format!("failed to create `{}`", dir.display()),
                    format!("Check permissions on `{}` and retry.", dir.display()),
                    err,
                )
            })?;
        }
        Ok(())
    }

    /// Create the store skeleton and a default global `loom.yaml` if missing.
    pub fn ensure_initialized(&self) -> Result<()> {
        self.ensure_dirs()?;
        if !self.global_config_path().exists() {
            let _lock = self.lock_global_config()?;
            if !self.global_config_path().exists() {
                let cfg = GlobalConfig::default();
                self.write_global_config(&cfg)?;
            }
        }
        Ok(())
    }

    /// Acquire the advisory lock protecting global `loom.yaml` updates.
    ///
    /// The lock lives in a sibling `loom.yaml.lock` file so atomic replaces of
    /// `loom.yaml` itself do not invalidate it.
    pub fn lock_global_config(&self) -> Result<ConfigLock> {
        fs::create_dir_all(&self.root).map_err(|err| {
            LoomError::io(
                format!("failed to create `{}`", self.root.display()),
                format!("Check permissions on `{}` and retry.", self.root.display()),
                err,
            )
        })?;
        let lock_path = self.global_config_path().with_extension("yaml.lock");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|err| {
                LoomError::io(
                    format!("failed to open lock file `{}`", lock_path.display()),
                    format!("Check permissions on `{}` and retry.", lock_path.display()),
                    err,
                )
            })?;
        fs4::FileExt::lock(&file).map_err(|err| {
            LoomError::io(
                format!("failed to lock `{}`", lock_path.display()),
                "Close other loom processes and retry.",
                err,
            )
        })?;
        Ok(ConfigLock { file })
    }

    /// Load `~/.loom/loom.yaml`. Returns defaults when the file does not exist
    /// yet; validates the file when it does.
    pub fn load_global_config(&self) -> Result<GlobalConfig> {
        let path = self.global_config_path();
        if !path.exists() {
            return Ok(GlobalConfig::default());
        }
        let text = fs::read_to_string(&path).map_err(|err| {
            LoomError::io(
                format!("failed to read `{}`", path.display()),
                format!("Check permissions on `{}` and retry.", path.display()),
                err,
            )
        })?;
        GlobalConfig::from_yaml_str(&text, &path.display().to_string())
    }

    fn write_global_config(&self, cfg: &GlobalConfig) -> Result<()> {
        cfg.validate()?;
        let yaml = cfg.to_yaml_string()?;
        atomic_write(&self.global_config_path(), yaml.as_bytes())
    }

    /// Validate and atomically save the global config under an advisory lock.
    pub fn save_global_config(&self, cfg: &GlobalConfig) -> Result<()> {
        cfg.validate()?;
        self.ensure_dirs()?;
        let _lock = self.lock_global_config()?;
        self.write_global_config(cfg)
    }

    /// Read-modify-write the global config while holding the lock.
    ///
    /// The closure must not call [`Self::save_global_config`] (that would try
    /// to take the same lock); mutate the provided config and return a value.
    pub fn with_global_config<T>(
        &self,
        f: impl FnOnce(&mut GlobalConfig) -> Result<T>,
    ) -> Result<T> {
        self.ensure_dirs()?;
        let _lock = self.lock_global_config()?;
        let mut cfg = self.load_global_config()?;
        let out = f(&mut cfg)?;
        self.write_global_config(&cfg)?;
        Ok(out)
    }

    pub fn system_exists(&self, slug: &str) -> bool {
        validate_slug(slug).is_ok() && self.system_config_path(slug).is_file()
    }

    /// Load a system's `loom.yaml`. Missing systems are exit code 3.
    pub fn load_system_config(&self, slug: &str) -> Result<SystemConfig> {
        validate_slug(slug)?;
        let path = self.system_config_path(slug);
        if !path.exists() {
            return Err(LoomError::not_found(
                format!("system `{slug}` not found"),
                format!(
                    "Run `loom list` to see installed systems, or `loom init {slug}` to create one."
                ),
            ));
        }
        let text = fs::read_to_string(&path).map_err(|err| {
            LoomError::io(
                format!("failed to read `{}`", path.display()),
                format!("Check permissions on `{}` and retry.", path.display()),
                err,
            )
        })?;
        let cfg = SystemConfig::from_yaml_str(&text, &path.display().to_string())?;
        if cfg.slug != slug {
            return Err(LoomError::config(
                format!(
                    "system config `{}` declares slug `{}` but lives in `{}`",
                    path.display(),
                    cfg.slug,
                    slug
                ),
                format!("Change the `slug:` field to `{slug}` or move the directory."),
            ));
        }
        Ok(cfg)
    }

    /// Validate and atomically save a system's `loom.yaml`.
    pub fn save_system_config(&self, cfg: &SystemConfig) -> Result<()> {
        cfg.validate()?;
        let dir = self.system_dir(&cfg.slug);
        fs::create_dir_all(&dir).map_err(|err| {
            LoomError::io(
                format!("failed to create `{}`", dir.display()),
                format!("Check permissions on `{}` and retry.", dir.display()),
                err,
            )
        })?;
        let yaml = cfg.to_yaml_string()?;
        atomic_write(&self.system_config_path(&cfg.slug), yaml.as_bytes())
    }

    /// Summaries for every installed system, sorted by name.
    pub fn list_systems(&self) -> Result<Vec<SystemSummary>> {
        let systems_dir = self.systems_dir();
        if !systems_dir.exists() {
            return Ok(Vec::new());
        }
        let global = self.load_global_config()?;
        let mut bound_dirs: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (dir, slug) in &global.bindings {
            bound_dirs
                .entry(slug.as_str())
                .or_default()
                .push(dir.clone());
        }

        let mut summaries = Vec::new();
        let entries = fs::read_dir(&systems_dir).map_err(|err| {
            LoomError::io(
                format!("failed to read `{}`", systems_dir.display()),
                format!(
                    "Check permissions on `{}` and retry.",
                    systems_dir.display()
                ),
                err,
            )
        })?;

        for entry in entries {
            let entry = entry.map_err(|err| {
                LoomError::io(
                    format!("failed to read an entry in `{}`", systems_dir.display()),
                    format!(
                        "Check permissions on `{}` and retry.",
                        systems_dir.display()
                    ),
                    err,
                )
            })?;
            let file_type = entry.file_type().map_err(|err| {
                LoomError::io(
                    format!("failed to inspect `{}`", entry.path().display()),
                    "Check that the systems directory is readable.",
                    err,
                )
            })?;
            if !file_type.is_dir() {
                continue;
            }
            let slug = entry.file_name().to_string_lossy().to_string();
            if !self.system_config_path(&slug).is_file() {
                continue;
            }
            let cfg = self.load_system_config(&slug)?;
            let artifacts = self.artifact_names(&slug);
            let bound = bound_dirs.contains_key(slug.as_str());
            summaries.push(SystemSummary {
                slug: slug.clone(),
                name: cfg.name.clone(),
                description: cfg.description.clone(),
                token_count: self.token_count(&slug),
                artifact_count: artifacts.len(),
                artifacts,
                updated_at: cfg.source.updated_at.clone(),
                modified: self.last_modified(&slug),
                bound,
                bound_dirs: bound_dirs.get(slug.as_str()).cloned().unwrap_or_default(),
            });
        }

        summaries.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
                .then_with(|| a.slug.cmp(&b.slug))
        });
        Ok(summaries)
    }

    fn token_count(&self, slug: &str) -> usize {
        let css_path = self.tokens_css_path(slug);
        if let Ok(css) = fs::read_to_string(&css_path) {
            let count = count_css_tokens(&css);
            if count > 0 {
                return count;
            }
        }
        if let Ok(text) = fs::read_to_string(self.tokens_json_path(slug)) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
                return count_json_leaves(&json);
            }
        }
        0
    }

    fn artifact_names(&self, slug: &str) -> Vec<String> {
        let dir = self.artifacts_dir(slug);
        let Ok(entries) = fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().map(|t| t.is_file()).unwrap_or(false))
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    return None;
                }
                Some(
                    entry
                        .path()
                        .file_stem()
                        .map(|stem| stem.to_string_lossy().to_string())
                        .unwrap_or(name),
                )
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }

    fn last_modified(&self, slug: &str) -> Option<SystemTime> {
        let mut newest: Option<SystemTime> = None;
        let mut consider = |path: &Path| {
            if let Ok(meta) = fs::metadata(path) {
                if let Ok(modified) = meta.modified() {
                    newest = Some(match newest {
                        Some(current) if current >= modified => current,
                        _ => modified,
                    });
                }
            }
        };

        consider(&self.system_config_path(slug));
        consider(&self.tokens_css_path(slug));
        consider(&self.tokens_json_path(slug));
        consider(&self.style_guide_path(slug));
        for dir in [self.artifacts_dir(slug), self.components_dir(slug)] {
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    consider(&entry.path());
                }
            }
        }
        newest
    }

    /// Resolve which system a working directory refers to.
    ///
    /// Order: explicit `--system` slug → `LOOM_SYSTEM` env → longest-prefix
    /// match of `cwd` against `bindings`.
    pub fn resolve_system(&self, explicit: Option<&str>, cwd: &Path) -> Result<ResolvedSystem> {
        if let Some(slug) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
            return self.finish_resolution(slug, ResolutionSource::Explicit);
        }

        if let Some(slug) = env::var("LOOM_SYSTEM")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            return self.finish_resolution(&slug, ResolutionSource::Env);
        }

        let global = self.load_global_config()?;
        let cwds = cwd_variants(cwd);
        if let Some((slug, binding)) = best_binding(&global.bindings, &cwds) {
            return self.finish_resolution(&slug, ResolutionSource::Binding { dir: binding });
        }

        Err(LoomError::not_found(
            format!("no system selected for `{}`", cwd.display()),
            "Run `loom use <slug>` in this project, or pass `--system <slug>`.".to_string(),
        ))
    }

    fn finish_resolution(&self, slug: &str, source: ResolutionSource) -> Result<ResolvedSystem> {
        validate_slug(slug)?;
        if !self.system_exists(slug) {
            let fix = match &source {
                ResolutionSource::Explicit => {
                    format!("Run `loom list` to see systems, or `loom init {slug}` to create one.")
                }
                ResolutionSource::Env => {
                    format!("Unset `LOOM_SYSTEM` or run `loom init {slug}` to create that system.")
                }
                ResolutionSource::Binding { dir } => format!(
                    "Rebind this project with `loom use <slug>` (binding `{dir}` is stale)."
                ),
            };
            return Err(LoomError::not_found(
                format!("system `{slug}` not found"),
                fix,
            ));
        }
        Ok(ResolvedSystem {
            slug: slug.to_string(),
            source,
            system_dir: self.system_dir(slug),
        })
    }

    /// Bind `dir` to `slug` in the global config, returning the canonical path
    /// that was stored.
    pub fn bind_directory(&self, dir: &Path, slug: &str) -> Result<PathBuf> {
        validate_slug(slug)?;
        if !self.system_exists(slug) {
            return Err(LoomError::not_found(
                format!("system `{slug}` not found"),
                format!("Run `loom list` to see systems, or `loom init {slug}` to create one."),
            ));
        }
        if dir.exists() && !dir.is_dir() {
            return Err(LoomError::usage(
                format!("cannot bind `{}`: not a directory", dir.display()),
                "Pass a directory path.",
            ));
        }
        let canonical = fs::canonicalize(dir).map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                LoomError::not_found(
                    format!("cannot bind `{}`: directory does not exist", dir.display()),
                    "Create the directory first, then run `loom use <slug>` from inside it.",
                )
            } else {
                LoomError::io(
                    format!("failed to resolve `{}`", dir.display()),
                    format!("Check permissions on `{}` and retry.", dir.display()),
                    err,
                )
            }
        })?;

        self.ensure_initialized()?;
        let _lock = self.lock_global_config()?;
        let mut cfg = self.load_global_config()?;
        cfg.bindings
            .insert(canonical.display().to_string(), slug.to_string());
        self.write_global_config(&cfg)?;
        Ok(canonical)
    }

    /// True when the rendered style guide is missing or older than the tokens
    /// or `loom.yaml` it was generated from.
    pub fn style_guide_is_stale(&self, slug: &str) -> bool {
        let guide = self.style_guide_path(slug);
        let Ok(guide_meta) = fs::metadata(&guide) else {
            return true;
        };
        let Ok(guide_mtime) = guide_meta.modified() else {
            return true;
        };
        let mut dependencies = vec![
            self.tokens_css_path(slug),
            self.tokens_json_path(slug),
            self.system_config_path(slug),
        ];
        // Recipes render into the guide, so an edited recipe makes it stale.
        if let Ok(entries) = fs::read_dir(self.components_dir(slug)) {
            dependencies.extend(entries.flatten().map(|entry| entry.path()));
        }
        for dependency in dependencies {
            if let Ok(meta) = fs::metadata(&dependency) {
                if let Ok(mtime) = meta.modified() {
                    if mtime > guide_mtime {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Where a resolved system came from (useful for `--json` diagnostics).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResolutionSource {
    Explicit,
    Env,
    Binding { dir: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedSystem {
    pub slug: String,
    pub source: ResolutionSource,
    pub system_dir: PathBuf,
}

impl ResolvedSystem {
    pub fn config_path(&self) -> PathBuf {
        self.system_dir.join("loom.yaml")
    }

    pub fn load_config(&self) -> Result<SystemConfig> {
        SystemConfig::from_yaml_str(
            &fs::read_to_string(self.config_path()).map_err(|err| {
                LoomError::io(
                    format!("failed to read `{}`", self.config_path().display()),
                    "Run `loom doctor` to check the store.",
                    err,
                )
            })?,
            &self.config_path().display().to_string(),
        )
    }
}

/// Row used by `loom list` / the picker / `loom context`.
/// A stored artifact as found on disk.
#[derive(Debug, Clone)]
pub struct StoredArtifact {
    pub name: String,
    pub page: PathBuf,
    pub sidecar: Sidecar,
    pub modified: Option<SystemTime>,
}

/// Result of scanning `artifacts/`.
#[derive(Debug, Clone, Default)]
pub struct StoredListing {
    pub artifacts: Vec<StoredArtifact>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SystemSummary {
    pub slug: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub token_count: usize,
    pub artifact_count: usize,
    pub artifacts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified: Option<SystemTime>,
    pub bound: bool,
    pub bound_dirs: Vec<String>,
}

fn cwd_variants(cwd: &Path) -> Vec<PathBuf> {
    let mut variants = Vec::with_capacity(2);
    if let Ok(canonical) = fs::canonicalize(cwd) {
        variants.push(canonical);
    }
    if !variants.iter().any(|p| p == cwd) {
        variants.push(cwd.to_path_buf());
    }
    variants
}

fn best_binding(bindings: &BTreeMap<String, String>, cwds: &[PathBuf]) -> Option<(String, String)> {
    let mut best: Option<(String, String, usize, usize)> = None; // slug, dir, depth, len
    for cwd in cwds {
        for (dir, slug) in bindings {
            let candidate = Path::new(dir);
            if !cwd.starts_with(candidate) {
                continue;
            }
            let depth = candidate.components().count();
            let len = dir.len();
            let better = match &best {
                None => true,
                Some((_, _, best_depth, best_len)) => {
                    depth > *best_depth || (depth == *best_depth && len > *best_len)
                }
            };
            if better {
                best = Some((slug.clone(), dir.clone(), depth, len));
            }
        }
    }
    best.map(|(slug, dir, _, _)| (slug, dir))
}

fn count_css_tokens(css: &str) -> usize {
    let mut names = HashSet::new();
    for line in css.lines() {
        let trimmed = line.trim_start();
        let Some(rest) = trimmed.strip_prefix("--") else {
            continue;
        };
        let Some((name, _)) = rest.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if !name.is_empty() && !name.contains(|c: char| c.is_whitespace()) {
            names.insert(name.to_string());
        }
    }
    names.len()
}

fn count_json_leaves(value: &serde_json::Value) -> usize {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .filter(|(key, _)| !key.starts_with('$'))
            .map(|(_, value)| count_json_leaves(value))
            .sum(),
        serde_json::Value::Array(values) => values.iter().map(count_json_leaves).sum(),
        serde_json::Value::Null => 0,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Rule, SystemConfig};
    use crate::error::exit_code;
    use std::sync::{Mutex, MutexGuard};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_guard() -> MutexGuard<'static, ()> {
        ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn store() -> (tempfile::TempDir, LoomStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = LoomStore::with_root(dir.path().join(".loom"));
        (dir, store)
    }

    fn add_system(store: &LoomStore, slug: &str) -> SystemConfig {
        let mut cfg = SystemConfig::new(slug, format!("{slug} system"));
        cfg.rules.do_rules.push(Rule::new("rule-a", "be nice"));
        store.save_system_config(&cfg).unwrap();
        cfg
    }

    #[test]
    fn slug_validation() {
        for ok in ["penny", "acme-admin", "a1", "x", &"a".repeat(64)] {
            validate_slug(ok).unwrap_or_else(|_| panic!("{ok} should be valid"));
        }
        for bad in [
            "",
            "Penny",
            "two words",
            "../escape",
            "a/b",
            "a\\b",
            "..",
            ".",
            "under_score",
            "trail-",
            &"a".repeat(65),
        ] {
            if bad == "trail-" {
                // Spec allows hyphens anywhere; only length/charset/traversal
                // are forbidden.
                validate_slug(bad).unwrap();
                continue;
            }
            assert!(validate_slug(bad).is_err(), "{bad:?} should be invalid");
        }
    }

    #[test]
    fn artifact_name_validation() {
        for ok in ["artboard", "landing-v2", "critic_notes", "A1"] {
            validate_artifact_name(ok).unwrap();
        }
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "with space",
            "dot.name",
            "-",
        ] {
            if bad == "-" {
                validate_artifact_name(bad).unwrap();
                continue;
            }
            assert!(
                validate_artifact_name(bad).is_err(),
                "{bad:?} should be invalid"
            );
        }
    }

    #[test]
    fn atomic_write_creates_parents_and_overwrites() {
        let (dir, store) = store();
        let path = store.root().join("nested/deep/file.txt");
        atomic_write(&path, b"hello").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "hello");
        atomic_write(&path, b"replaced").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "replaced");
        assert!(dir.path().exists());
        // No stray temp files left behind.
        let leftovers: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn atomic_write_all_changes_nothing_when_one_file_cannot_be_written() {
        let (_dir, store) = store();
        let first = store.root().join("first.txt");
        atomic_write(&first, b"before").unwrap();
        let mut files = [
            (first.clone(), "after".to_string()),
            (first.join("inside-a-file.txt"), "after".to_string()),
        ];
        assert!(atomic_write_all(&files).is_err());
        assert_eq!(fs::read_to_string(&first).unwrap(), "before");

        files[1].0 = store.root().join("second.txt");
        atomic_write_all(&files).unwrap();
        for (path, text) in &files {
            assert_eq!(&fs::read_to_string(path).unwrap(), text);
        }
    }

    #[test]
    fn ensure_initialized_creates_layout_and_default_config() {
        let (_dir, store) = store();
        store.ensure_initialized().unwrap();
        assert!(store.global_config_path().is_file());
        assert!(store.systems_dir().is_dir());
        assert!(store.harvest_cache_dir().is_dir());
        assert!(store.gallery_cache_dir().is_dir());
        let cfg = store.load_global_config().unwrap();
        assert_eq!(cfg.version, 1);
        assert_eq!(cfg.check.mode, crate::config::CheckMode::Strict);
        // Idempotent.
        store.ensure_initialized().unwrap();
    }

    #[test]
    fn load_global_config_defaults_when_missing() {
        let (_dir, store) = store();
        assert!(!store.global_config_path().exists());
        let cfg = store.load_global_config().unwrap();
        assert_eq!(cfg, GlobalConfig::default());
    }

    #[test]
    fn global_config_roundtrip_through_store() {
        let (_dir, store) = store();
        let mut cfg = GlobalConfig::default();
        cfg.bindings.insert("/tmp/project".into(), "penny".into());
        cfg.check.mode = crate::config::CheckMode::Lenient;
        store.save_global_config(&cfg).unwrap();
        let loaded = store.load_global_config().unwrap();
        assert_eq!(loaded, cfg);
    }

    #[test]
    fn system_config_roundtrip_and_missing_is_not_found() {
        let (_dir, store) = store();
        assert!(!store.system_exists("penny"));
        let err = store.load_system_config("penny").unwrap_err();
        assert!(matches!(err, LoomError::NotFound { .. }));
        assert_eq!(err.exit_code(), exit_code::NOT_FOUND);

        let cfg = add_system(&store, "penny");
        assert!(store.system_exists("penny"));
        assert_eq!(store.load_system_config("penny").unwrap(), cfg);
        assert!(store
            .tokens_css_path("penny")
            .ends_with("systems/penny/tokens.css"));
        assert!(store
            .style_guide_path("penny")
            .ends_with("systems/penny/style-guide.html"));
        assert!(store.critic_dir("penny").ends_with("systems/penny/critic"));
    }

    #[test]
    fn invalid_slug_cannot_escape_the_store() {
        let (_dir, store) = store();
        let err = store.load_system_config("../escape").unwrap_err();
        assert!(matches!(err, LoomError::Usage { .. }));
        assert_eq!(err.exit_code(), exit_code::USAGE_OR_CONFIG);
        assert!(!store.system_exists("../escape"));
    }

    #[test]
    fn bind_and_resolve_longest_prefix() {
        let _guard = env_guard();
        let (dir, store) = store();
        add_system(&store, "root-sys");
        add_system(&store, "nested-sys");

        let root = fs::canonicalize(dir.path()).unwrap();
        let nested = root.join("work/project");
        fs::create_dir_all(&nested).unwrap();

        let canonical_root = store.bind_directory(&root, "root-sys").unwrap();
        let canonical_nested = store.bind_directory(&nested, "nested-sys").unwrap();
        assert_eq!(canonical_root, root);
        assert_eq!(canonical_nested, nested);

        let resolved = store.resolve_system(None, &nested).unwrap();
        assert_eq!(resolved.slug, "nested-sys");
        assert_eq!(
            resolved.source,
            ResolutionSource::Binding {
                dir: nested.display().to_string()
            }
        );

        let other = root.join("elsewhere");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(store.resolve_system(None, &other).unwrap().slug, "root-sys");

        // A raw (non-canonical) cwd still resolves through the raw fallback.
        let raw = PathBuf::from(format!("{}/work/project", dir.path().display()));
        assert_eq!(store.resolve_system(None, &raw).unwrap().slug, "nested-sys");
    }

    #[test]
    fn explicit_beats_env_beats_binding() {
        let _guard = env_guard();
        let (dir, store) = store();
        add_system(&store, "bound-sys");
        add_system(&store, "env-sys");
        add_system(&store, "explicit-sys");
        let root = fs::canonicalize(dir.path()).unwrap();
        store.bind_directory(&root, "bound-sys").unwrap();

        let previous = env::var_os("LOOM_SYSTEM");
        env::set_var("LOOM_SYSTEM", "env-sys");
        let resolved = store.resolve_system(None, &root).unwrap();
        assert_eq!(resolved.slug, "env-sys");
        assert_eq!(resolved.source, ResolutionSource::Env);

        let resolved = store.resolve_system(Some("explicit-sys"), &root).unwrap();
        assert_eq!(resolved.slug, "explicit-sys");
        assert_eq!(resolved.source, ResolutionSource::Explicit);

        // Empty env var is ignored, falling back to binding.
        env::set_var("LOOM_SYSTEM", "   ");
        assert_eq!(store.resolve_system(None, &root).unwrap().slug, "bound-sys");

        match previous {
            Some(value) => env::set_var("LOOM_SYSTEM", value),
            None => env::remove_var("LOOM_SYSTEM"),
        }
    }

    #[test]
    fn missing_system_resolution_is_exit_3() {
        let _guard = env_guard();
        let (dir, store) = store();
        let root = fs::canonicalize(dir.path()).unwrap();
        let err = store.resolve_system(Some("ghost"), &root).unwrap_err();
        assert!(matches!(err, LoomError::NotFound { .. }));
        assert_eq!(err.exit_code(), exit_code::NOT_FOUND);
        assert!(err.fix_hint().contains("loom list") || err.fix_hint().contains("loom init"));

        let err = store.resolve_system(None, &root).unwrap_err();
        assert_eq!(err.exit_code(), exit_code::NOT_FOUND);
        assert!(err.fix_hint().contains("loom use"));
        assert!(err.fix_hint().contains("--system"));
    }

    #[test]
    fn binding_a_missing_directory_is_not_found() {
        let (_dir, store) = store();
        add_system(&store, "penny");
        let err = store.bind_directory(Path::new("/definitely/not/here/loom"), "penny");
        assert!(err.is_err());
        assert_eq!(err.unwrap_err().exit_code(), exit_code::NOT_FOUND);
    }

    #[test]
    fn binding_unknown_system_fails() {
        let (dir, store) = store();
        let root = fs::canonicalize(dir.path()).unwrap();
        let err = store.bind_directory(&root, "ghost").unwrap_err();
        assert!(matches!(err, LoomError::NotFound { .. }));
    }

    #[test]
    fn list_systems_counts_tokens_artifacts_and_bindings() {
        let _guard = env_guard();
        let (dir, store) = store();
        add_system(&store, "penny");
        add_system(&store, "stripe-ref");

        fs::write(
            store.tokens_css_path("penny"),
            ":root {\n  --color-text: #35333a;\n  --color-bg: #f9f5f2;\n  --space-1: 4px;\n  --color-text: #35333a;\n}\n",
        )
        .unwrap();
        fs::create_dir_all(store.artifacts_dir("penny")).unwrap();
        fs::write(
            store.artifacts_dir("penny").join("dashboard.html"),
            "<html>",
        )
        .unwrap();
        fs::write(store.artifacts_dir("penny").join("landing.html"), "<html>").unwrap();

        let root = fs::canonicalize(dir.path()).unwrap();
        store.bind_directory(&root, "penny").unwrap();

        let systems = store.list_systems().unwrap();
        assert_eq!(systems.len(), 2);
        let penny = systems.iter().find(|s| s.slug == "penny").unwrap();
        assert_eq!(penny.token_count, 3);
        assert_eq!(penny.artifact_count, 2);
        assert_eq!(penny.artifacts, vec!["dashboard", "landing"]);
        assert!(penny.bound);
        assert_eq!(penny.bound_dirs.len(), 1);
        assert!(penny.modified.is_some());

        let stripe = systems.iter().find(|s| s.slug == "stripe-ref").unwrap();
        assert!(!stripe.bound);
        assert_eq!(stripe.token_count, 0);
    }

    #[test]
    fn list_systems_without_store_is_empty() {
        let (_dir, store) = store();
        assert!(store.list_systems().unwrap().is_empty());
    }

    #[test]
    fn style_guide_staleness() {
        let (_dir, store) = store();
        add_system(&store, "penny");
        assert!(store.style_guide_is_stale("penny"));

        fs::write(store.style_guide_path("penny"), "<html></html>").unwrap();
        assert!(!store.style_guide_is_stale("penny"));
    }

    #[test]
    fn concurrent_global_config_updates_are_serialized() {
        let (_dir, store) = store();
        add_system(&store, "a");
        add_system(&store, "b");
        store.ensure_initialized().unwrap();

        let store_a = store.clone();
        let store_b = store.clone();
        let handle_a = std::thread::spawn(move || {
            store_a
                .with_global_config(|cfg| {
                    cfg.bindings.insert("/tmp/a".into(), "a".into());
                    Ok(())
                })
                .unwrap();
        });
        let handle_b = std::thread::spawn(move || {
            store_b
                .with_global_config(|cfg| {
                    cfg.bindings.insert("/tmp/b".into(), "b".into());
                    Ok(())
                })
                .unwrap();
        });
        handle_a.join().unwrap();
        handle_b.join().unwrap();

        let cfg = store.load_global_config().unwrap();
        assert_eq!(cfg.bindings.len(), 2);
        assert_eq!(cfg.bindings.get("/tmp/a").map(String::as_str), Some("a"));
        assert_eq!(cfg.bindings.get("/tmp/b").map(String::as_str), Some("b"));
    }
}
