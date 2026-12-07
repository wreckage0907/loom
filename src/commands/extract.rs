//! `loom extract` — harvest from a URL, a codebase, or a saved harvest JSON.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{SourceType, SystemConfig};
use crate::core::aggregate::{build_tokens, slug_for_url, Harvest};
use crate::core::code_extract::{
    extract_from_files, render_extracted_tokens_css, CodeExtractionResult,
};
use crate::core::tokens::{
    merge_dark_tokens_css, parse_tokens_css, render_tokens_css, render_tokens_json,
    token_doc_to_json,
};
use crate::error::{LoomError, Result};
use crate::harvest::{self, HarvestOptions};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

pub(crate) struct ExtractRequest {
    pub source: String,
    pub slug: Option<String>,
    pub dark: bool,
    pub code: bool,
    pub from_harvest: Option<PathBuf>,
    pub viewport: Option<String>,
    pub wait: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExtractOutput {
    slug: String,
    mode: String,
    source: String,
    tokens: usize,
    has_dark: bool,
    style_guide: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    harvest_cache: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    screenshot: Option<String>,
    formats: Vec<String>,
    sources_scanned: usize,
}

pub(crate) fn run(store: &LoomStore, request: ExtractRequest, json: bool) -> Result<()> {
    let result = if let Some(path) = &request.from_harvest {
        extract_from_harvest(store, &request, path, json)
    } else if request.code || Path::new(&request.source).exists() {
        extract_from_code(store, &request, json)
    } else {
        extract_from_url(store, &request, json)
    };
    result
}

fn read_harvest(path: &Path) -> Result<Harvest> {
    let text = common::read_text(path, "harvest JSON")?;
    serde_json::from_str::<Harvest>(&text).map_err(|err| {
        LoomError::config(
            format!("invalid harvest JSON in `{}`: {err}", path.display()),
            "Re-run the harvest, or fix the JSON so it matches the harvest schema.",
        )
    })
}

fn save_harvest_cache(store: &LoomStore, slug: &str, theme: &str, text: &str) -> Result<PathBuf> {
    let path = store
        .harvest_cache_dir()
        .join(format!("{slug}-{theme}.json"));
    store::atomic_write(&path, text.as_bytes())?;
    Ok(path)
}

#[allow(clippy::too_many_arguments)]
fn prepare_system(
    store: &LoomStore,
    slug: &str,
    source_type: SourceType,
    origin: Option<String>,
    url: Option<String>,
) -> Result<SystemConfig> {
    store::validate_slug(slug)?;
    store.ensure_initialized()?;

    let mut cfg = if store.system_exists(slug) {
        store.load_system_config(slug)?
    } else {
        SystemConfig::new(slug, common::title_from_slug(slug))
    };

    cfg.source.source_type = source_type;
    if origin.is_some() {
        cfg.source.origin = origin;
    }
    if url.is_some() {
        cfg.source.url = url;
    }
    let now = common::now_iso();
    cfg.source.extracted_at = Some(now.clone());
    cfg.source.updated_at = Some(now);
    store.save_system_config(&cfg)?;
    Ok(cfg)
}

fn write_harvest_tokens(
    store: &LoomStore,
    slug: &str,
    harvest: &Harvest,
    dark: bool,
) -> Result<()> {
    let agg = build_tokens(harvest);
    let existing = common::read_tokens_css(store, slug)?;

    if dark && !existing.trim().is_empty() {
        let merged = merge_dark_tokens_css(&existing, &agg);
        common::write_tokens_files(store, slug, &merged, None)?;
    } else if dark {
        // No light base yet: keep the harvested light set and add the dark block.
        let light = render_tokens_css(&agg);
        let merged = merge_dark_tokens_css(&light, &agg);
        common::write_tokens_files(store, slug, &merged, None)?;
    } else {
        let css = render_tokens_css(&agg);
        let json = render_tokens_json(&agg);
        common::write_tokens_files(store, slug, &css, Some(json))?;
    }
    Ok(())
}

fn extract_from_harvest(
    store: &LoomStore,
    request: &ExtractRequest,
    path: &Path,
    json: bool,
) -> Result<()> {
    let text = common::read_text(path, "harvest JSON")?;
    let harvest = read_harvest(path)?;

    let slug = request
        .slug
        .clone()
        .unwrap_or_else(|| slug_for_url(&harvest.meta.url));
    if slug.is_empty() {
        return Err(LoomError::usage(
            "could not derive a system slug from this harvest",
            "Pass `--slug <slug>` (lowercase letters, digits, hyphens).",
        ));
    }
    store::validate_slug(&slug)?;

    let theme = if request.dark { "dark" } else { "light" };
    let cache = save_harvest_cache(store, &slug, theme, &text)?;

    let source_type = if harvest.meta.url.trim().is_empty() {
        SourceType::Manual
    } else {
        SourceType::Url
    };
    let origin = if harvest.meta.url.trim().is_empty() {
        Some(path.display().to_string())
    } else {
        Some(harvest.meta.url.clone())
    };
    let url = (!harvest.meta.url.trim().is_empty()).then(|| harvest.meta.url.clone());
    prepare_system(store, &slug, source_type, origin, url)?;

    write_harvest_tokens(store, &slug, &harvest, request.dark)?;
    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    finish(
        store,
        &slug,
        "harvest",
        &path.display().to_string(),
        &guide.path,
        guide.check_pass,
        Some(cache),
        None,
        &[],
        0,
        json,
    )
}

fn is_code_candidate(path: &Path) -> bool {
    let Some(name) = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
    else {
        return false;
    };
    if name.starts_with("tailwind.config.")
        && (name.ends_with(".js")
            || name.ends_with(".ts")
            || name.ends_with(".cjs")
            || name.ends_with(".mjs"))
    {
        return true;
    }
    matches!(
        path.extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase()),
        Some(ext) if matches!(ext.as_str(), "css" | "scss" | "json" | "kt" | "dart")
    )
}

fn collect_code_files(path: &Path, files: &mut Vec<(String, String)>) -> Result<()> {
    if path.is_file() {
        push_code_file(path, files)?;
        return Ok(());
    }
    if !path.is_dir() {
        return Ok(());
    }

    let entries = fs::read_dir(path).map_err(|err| {
        LoomError::io(
            format!("failed to read `{}`", path.display()),
            format!("Check permissions on `{}` and retry.", path.display()),
            err,
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            LoomError::io(
                format!("failed to read an entry in `{}`", path.display()),
                "Check that the directory is readable.",
                err,
            )
        })?;
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | ".firecrawl" | "dist" | "build" | ".next"
        ) {
            continue;
        }
        let file_type = entry.file_type().map_err(|err| {
            LoomError::io(
                format!("failed to inspect `{}`", entry.path().display()),
                "Check that the directory is readable.",
                err,
            )
        })?;
        if file_type.is_dir() {
            collect_code_files(&entry.path(), files)?;
        } else if file_type.is_file() {
            push_code_file(&entry.path(), files)?;
        }
    }
    Ok(())
}

fn push_code_file(path: &Path, files: &mut Vec<(String, String)>) -> Result<()> {
    if !is_code_candidate(path) {
        return Ok(());
    }
    let Ok(metadata) = fs::metadata(path) else {
        return Ok(());
    };
    if metadata.len() > 4 * 1024 * 1024 {
        return Ok(());
    }
    let Ok(content) = fs::read_to_string(path) else {
        return Ok(());
    };
    files.push((path.display().to_string(), content));
    Ok(())
}

fn default_code_slug(root: &Path) -> String {
    let name = if root.is_dir() {
        root.file_name()
    } else {
        root.parent().and_then(|parent| parent.file_name())
    };
    let raw = name
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    common::slugify_name(&raw)
}

fn extract_from_code(store: &LoomStore, request: &ExtractRequest, json: bool) -> Result<()> {
    let root = PathBuf::from(&request.source);
    if !root.exists() {
        return Err(LoomError::not_found(
            format!("no such code path: {}", root.display()),
            "Pass an existing directory or file, or a URL for the harvest path.",
        ));
    }

    let mut files = Vec::new();
    collect_code_files(&root, &mut files)?;

    let result: CodeExtractionResult = extract_from_files(&files);
    if result.tokens.is_empty() {
        return Err(LoomError::usage(
            format!("no design tokens found under `{}`", root.display()),
            "Point loom at CSS custom properties, Style Dictionary JSON, a Tailwind config, Compose, or Flutter sources.",
        ));
    }

    let slug = request
        .slug
        .clone()
        .unwrap_or_else(|| default_code_slug(&root));
    store::validate_slug(&slug)?;

    let origin = root.display().to_string();
    prepare_system(store, &slug, SourceType::Code, Some(origin.clone()), None)?;

    let css = render_extracted_tokens_css(&result, &origin);
    let json_doc = token_doc_to_json(&parse_tokens_css(&css));
    common::write_tokens_files(store, &slug, &css, Some(json_doc))?;
    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    finish(
        store,
        &slug,
        "code",
        &origin,
        &guide.path,
        guide.check_pass,
        None,
        None,
        &result.formats_detected,
        result.sources_scanned,
        json,
    )
}

fn normalize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn extract_from_url(store: &LoomStore, request: &ExtractRequest, json: bool) -> Result<()> {
    let url = normalize_url(&request.source);

    let slug = request.slug.clone().unwrap_or_else(|| slug_for_url(&url));
    if slug.is_empty() {
        return Err(LoomError::usage(
            format!("could not derive a system slug from `{}`", request.source),
            "Pass `--slug <slug>` (lowercase letters, digits, hyphens).",
        ));
    }
    store::validate_slug(&slug)?;

    let viewport = match &request.viewport {
        Some(raw) => Some(common::parse_viewport(raw)?),
        None => None,
    };

    let screenshot_path = store.screenshot_path(&slug);
    let mut options = HarvestOptions::new(&url);
    options.dark = request.dark;
    options.viewport = viewport;
    options.wait_ms = request.wait;
    options.screenshot_path = Some(screenshot_path.clone());

    let raw_json = harvest::harvest_url(&options)?;
    let harvest: Harvest = serde_json::from_str(&raw_json).map_err(|err| {
        LoomError::external_tool(
            "agent-browser",
            format!("the harvester returned invalid JSON: {err}"),
            "Try `loom extract <url>` again, or use `--from-harvest <json>` with a saved harvest.",
        )
    })?;

    let theme = if request.dark { "dark" } else { "light" };
    let cache = save_harvest_cache(store, &slug, theme, &raw_json)?;

    prepare_system(
        store,
        &slug,
        SourceType::Url,
        Some(url.clone()),
        Some(url.clone()),
    )?;

    write_harvest_tokens(store, &slug, &harvest, request.dark)?;
    let guide = common::write_style_guide(
        store,
        &slug,
        &store.load_system_config(&slug)?,
        &store.load_global_config()?,
    )?;

    let screenshot = screenshot_path
        .is_file()
        .then(|| screenshot_path.display().to_string());

    finish(
        store,
        &slug,
        "url",
        &url,
        &guide.path,
        guide.check_pass,
        Some(cache),
        screenshot,
        &[],
        1,
        json,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish(
    store: &LoomStore,
    slug: &str,
    mode: &str,
    source: &str,
    guide_path: &Path,
    check_pass: bool,
    harvest_cache: Option<PathBuf>,
    screenshot: Option<String>,
    formats: &[String],
    sources_scanned: usize,
    json: bool,
) -> Result<()> {
    let (_, doc) = common::load_tokens(store, slug)?;

    if json {
        output::print_json(&ExtractOutput {
            slug: slug.to_string(),
            mode: mode.to_string(),
            source: source.to_string(),
            tokens: doc.count(),
            has_dark: doc.has_dark(),
            style_guide: guide_path.display().to_string(),
            harvest_cache: harvest_cache.map(|path| path.display().to_string()),
            screenshot,
            formats: formats.to_vec(),
            sources_scanned,
        })?;
        return Ok(());
    }

    println!("extracted {slug} from {source} ({mode})");
    println!(
        "tokens: {} light · {} dark",
        doc.light.len(),
        doc.dark.len()
    );
    println!(
        "style guide: {} {}",
        guide_path.display(),
        output::status_pill(check_pass)
    );
    if let Some(cache) = &harvest_cache {
        println!("harvest: {}", cache.display());
    }
    if let Some(screenshot) = &screenshot {
        println!("screenshot: {screenshot}");
    }
    if !formats.is_empty() {
        println!(
            "formats: {} · {} file(s) scanned",
            formats.join(", "),
            sources_scanned
        );
    }
    println!("next: run `loom open {slug}`");
    Ok(())
}
