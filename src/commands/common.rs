//! Shared command helpers: token loading, system resolution, rule display,
//! style-guide rendering, and small serialization utilities.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use chrono::Utc;
use serde::Serialize;

use crate::config::{
    merge_for_system, CheckMode, GlobalConfig, MergedRule, MergedRules, RuleLayer, SystemConfig,
};
use crate::core::conformance::{check_artifact, CheckOptions, CheckReport};
use crate::core::styleguide::{render_style_guide, RuleDisplay, StyleGuideInput};
use crate::core::tokens::{parse_tokens_css, token_doc_to_json, TokenDocument};
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore, ResolvedSystem};

/// Timestamp written into provenance fields (RFC 3339, UTC).
pub(crate) fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

/// The git root containing `dir`, else `dir` itself.
pub(crate) fn project_root(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find(|ancestor| ancestor.join(".git").exists())
        .unwrap_or(dir)
        .to_path_buf()
}

pub(crate) fn cwd() -> Result<PathBuf> {
    std::env::current_dir().map_err(|err| {
        LoomError::io(
            "could not determine the current directory",
            "Run the command from a directory you can read.",
            err,
        )
    })
}

pub(crate) fn read_text(path: &Path, what: &str) -> Result<String> {
    fs::read_to_string(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            LoomError::not_found(
                format!("{what} not found: {}", path.display()),
                format!("Check that `{}` exists and retry.", path.display()),
            )
        } else {
            LoomError::io(
                format!("failed to read {what} `{}`", path.display()),
                format!("Check permissions on `{}` and retry.", path.display()),
                err,
            )
        }
    })
}

pub(crate) fn read_stdin() -> Result<String> {
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).map_err(|err| {
        LoomError::io(
            "failed to read the source from stdin",
            "Pipe UTF-8 text into the command, or pass a file path.",
            err,
        )
    })?;
    Ok(text)
}

/// Create a system's folder. One that is already there may hold somebody's
/// recipes, so it is never written to.
pub(crate) fn claim_dir(dir: &Path, command: &str) -> Result<()> {
    fs::create_dir(dir).map_err(|err| {
        if err.kind() != std::io::ErrorKind::AlreadyExists {
            return create_failed(dir, err);
        }
        LoomError::usage(
            format!("`{}` already exists but has no loom.yaml", dir.display()),
            format!("Move or delete that folder, then run `{command}` again."),
        )
    })
}

pub(crate) fn create_failed(path: &Path, err: std::io::Error) -> LoomError {
    LoomError::io(
        format!("failed to create `{}`", path.display()),
        format!("Check permissions on `{}` and retry.", path.display()),
        err,
    )
}

pub(crate) fn read_optional(path: &Path, what: &str) -> Result<Option<String>> {
    if path.is_file() {
        read_text(path, what).map(Some)
    } else {
        Ok(None)
    }
}

pub(crate) fn write_json(path: &Path, value: &serde_json::Value) -> Result<()> {
    store::atomic_write(path, json_text(path, value)?.as_bytes())
}

fn json_text(path: &Path, value: &serde_json::Value) -> Result<String> {
    let mut text = serde_json::to_string_pretty(value).map_err(|err| {
        LoomError::config(
            format!("failed to serialize `{}`: {err}", path.display()),
            "This is a loom bug — please report it.",
        )
    })?;
    text.push('\n');
    Ok(text)
}

/// Tokens are the heart of every command; a missing `tokens.css` is treated as
/// an empty document so `show`/`context` still render useful metadata.
pub(crate) fn read_tokens_css(store: &LoomStore, slug: &str) -> Result<String> {
    let path = store.tokens_css_path(slug);
    if path.is_file() {
        read_text(&path, "tokens.css")
    } else {
        Ok(String::new())
    }
}

pub(crate) fn load_tokens(store: &LoomStore, slug: &str) -> Result<(String, TokenDocument)> {
    let css = read_tokens_css(store, slug)?;
    let doc = parse_tokens_css(&css);
    Ok((css, doc))
}

pub(crate) fn resolve(store: &LoomStore, explicit: Option<&str>) -> Result<ResolvedSystem> {
    store.resolve_system(explicit, &cwd()?)
}

/// Resolve without an explicit slug, returning `None` when nothing is bound.
pub(crate) fn resolve_optional(store: &LoomStore) -> Result<Option<ResolvedSystem>> {
    match store.resolve_system(None, &cwd()?) {
        Ok(resolved) => Ok(Some(resolved)),
        Err(LoomError::NotFound { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn rule_displays(merged: &MergedRules) -> (Vec<RuleDisplay>, Vec<RuleDisplay>) {
    let convert = |rule: &MergedRule| RuleDisplay {
        id: rule.id.clone(),
        text: rule.text.clone(),
        enforced: rule.is_deterministic(),
    };
    (
        merged.do_rules.iter().map(convert).collect(),
        merged.dont_rules.iter().map(convert).collect(),
    )
}

pub(crate) fn provenance_text(cfg: &SystemConfig) -> String {
    let source = &cfg.source;
    let stamp = source
        .updated_at
        .as_deref()
        .or(source.extracted_at.as_deref())
        .or(source.imported_at.as_deref());
    let age = output::format_age(stamp, None);
    match source.source_type {
        crate::config::SourceType::Url => {
            let origin = source
                .url
                .as_deref()
                .or(source.origin.as_deref())
                .unwrap_or("a live site");
            format!("extracted {age} · {origin}")
        }
        crate::config::SourceType::Code => {
            let origin = source.origin.as_deref().unwrap_or("a codebase");
            format!("extracted {age} · {origin}")
        }
        crate::config::SourceType::Import => {
            let origin = source.origin.as_deref().unwrap_or("a legacy directory");
            format!("imported {age} from {origin}")
        }
        crate::config::SourceType::Manual => format!("created {age} by hand"),
    }
}

pub(crate) fn check_options_for(
    cfg: &SystemConfig,
    global: &GlobalConfig,
    merged: &MergedRules,
) -> CheckOptions {
    CheckOptions {
        mode: cfg.check_mode(global),
        root_em_px: cfg.root_em_px(global),
        rules: merged.iter().cloned().collect(),
    }
}

/// A system's pages: the legacy `systems/<slug>/artifacts/*.html`, then every
/// stored artifact whose sidecar names the system.
pub(crate) fn artifact_files(store: &LoomStore, slug: &str) -> Vec<PathBuf> {
    let dir = store.artifacts_dir(slug);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        })
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .map(|ext| ext.eq_ignore_ascii_case("html"))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    if let Ok(listing) = store.list_stored_artifacts() {
        files.extend(
            listing
                .artifacts
                .into_iter()
                .filter(|artifact| artifact.sidecar.system.as_deref() == Some(slug))
                .map(|artifact| artifact.page),
        );
    }
    files
}

pub(crate) fn check_file(
    path: &Path,
    tokens_css: &str,
    opts: &CheckOptions,
) -> Result<CheckReport> {
    let text = read_text(path, "artifact")?;
    Ok(check_artifact(&text, tokens_css, opts))
}

/// Gate one component recipe: its CSS and specimen in a minimal page.
pub(crate) fn check_component(
    component: &crate::core::components::Component,
    tokens_css: &str,
    opts: &CheckOptions,
) -> CheckReport {
    let page = format!(
        "<!doctype html>\n<html>\n<head>\n<style>\n{}\n</style>\n</head>\n<body>\n{}\n</body>\n</html>\n",
        crate::core::styleguide::sanitize_style_payload(&component.css),
        component.html
    );
    check_artifact(&page, tokens_css, opts)
}

/// `(name, ok, violation count)` for every recipe a system ships.
pub(crate) fn component_statuses(
    store: &LoomStore,
    slug: &str,
    cfg: &SystemConfig,
    global: &GlobalConfig,
    tokens_css: &str,
) -> Result<Vec<(String, bool, usize)>> {
    let Some(set) = store.load_components(slug)? else {
        return Ok(Vec::new());
    };
    let merged = merge_for_system(global, cfg)?;
    let opts = check_options_for(cfg, global, &merged);
    Ok(set
        .components
        .iter()
        .map(|component| {
            let report = check_component(component, tokens_css, &opts);
            (
                component.spec.name.clone(),
                report.ok,
                report.violations.len(),
            )
        })
        .collect())
}

fn all_artifacts_pass(
    store: &LoomStore,
    slug: &str,
    tokens_css: &str,
    opts: &CheckOptions,
) -> Result<bool> {
    for path in artifact_files(store, slug) {
        let report = check_file(&path, tokens_css, opts)?;
        if !report.ok {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn font_weights_for(doc: &TokenDocument) -> Vec<(String, usize)> {
    doc.light
        .iter()
        .filter_map(|token| {
            let name = token.name.to_ascii_lowercase();
            let weightish =
                name.contains("weight") || name.starts_with("--font") || name.starts_with("--type");
            if !weightish {
                return None;
            }
            let weight = token.value.trim().parse::<usize>().ok()?;
            (100..=900)
                .contains(&weight)
                .then(|| (token.name.clone(), weight))
        })
        .collect()
}

/// Result of regenerating a system's style guide.
#[derive(Debug, Clone)]
pub(crate) struct StyleGuideWritten {
    pub path: PathBuf,
    pub check_pass: bool,
}

/// Render the style guide, verify it against the system's own tokens, then write
/// it atomically. The verification step keeps the header pill honest.
pub(crate) fn write_style_guide(
    store: &LoomStore,
    slug: &str,
    cfg: &SystemConfig,
    global: &GlobalConfig,
) -> Result<StyleGuideWritten> {
    let tokens_css = read_tokens_css(store, slug)?;
    let (html, check_pass) = style_guide_html(store, slug, cfg, global, &tokens_css)?;
    let path = store.style_guide_path(slug);
    store::atomic_write(&path, html.as_bytes())?;
    Ok(StyleGuideWritten { path, check_pass })
}

/// The style guide for these tokens, which need not be in the store yet, and
/// whether everything in it passes.
pub(crate) fn style_guide_html(
    store: &LoomStore,
    slug: &str,
    cfg: &SystemConfig,
    global: &GlobalConfig,
    tokens_css: &str,
) -> Result<(String, bool)> {
    let token_doc = parse_tokens_css(tokens_css);
    let merged = merge_for_system(global, cfg)?;
    let (do_rules, dont_rules) = rule_displays(&merged);
    let font_weights = font_weights_for(&token_doc);
    let provenance = provenance_text(cfg);
    let opts = check_options_for(cfg, global, &merged);
    let artifacts_pass = all_artifacts_pass(store, slug, tokens_css, &opts)?;
    let components = store.load_components(slug)?;

    let build = |pass: Option<bool>| {
        render_style_guide(&StyleGuideInput {
            slug,
            name: &cfg.name,
            description: cfg.description.as_deref(),
            provenance: &provenance,
            tokens_css,
            token_doc: &token_doc,
            check_pass: pass,
            do_rules: &do_rules,
            dont_rules: &dont_rules,
            font_weights: &font_weights,
            components: components.as_ref(),
        })
    };

    // The page mixes loom's own chrome with the system's content. Value pools
    // and builtin rules gate the whole page (chrome is gap-declared); rules a
    // person wrote (global/system layers) are about the system's content, so
    // they gate the recipes shown on the page, never loom's chrome.
    let page_opts = CheckOptions {
        mode: opts.mode,
        root_em_px: opts.root_em_px,
        rules: opts
            .rules
            .iter()
            .filter(|rule| rule.source_layer == RuleLayer::BuiltIn)
            .cloned()
            .collect(),
    };
    let recipes_pass = components.as_ref().is_none_or(|set| {
        set.components
            .iter()
            .all(|component| check_component(component, tokens_css, &opts).ok)
    });

    let initial = build(Some(artifacts_pass && recipes_pass));
    let verification = check_artifact(&initial, tokens_css, &page_opts);
    let check_pass = artifacts_pass && recipes_pass && verification.ok;
    let html = if verification.ok {
        initial
    } else {
        build(Some(false))
    };
    Ok((html, check_pass))
}

pub(crate) fn write_tokens_files(
    store: &LoomStore,
    slug: &str,
    css: &str,
    json_override: Option<serde_json::Value>,
) -> Result<()> {
    let json = json_override.unwrap_or_else(|| {
        let doc = parse_tokens_css(css);
        token_doc_to_json(&doc)
    });
    store::atomic_write_all(&tokens_files(store, slug, css, &json)?)
}

/// `tokens.json` and then `tokens.css`, ready to write.
pub(crate) fn tokens_files(
    store: &LoomStore,
    slug: &str,
    css: &str,
    json: &serde_json::Value,
) -> Result<[(PathBuf, String); 2]> {
    let path = store.tokens_json_path(slug);
    let text = json_text(&path, json)?;
    Ok([(path, text), (store.tokens_css_path(slug), css.to_string())])
}

pub(crate) fn title_from_slug(slug: &str) -> String {
    let mut out = String::with_capacity(slug.len());
    let mut capitalize = true;
    for ch in slug.chars() {
        if ch == '-' || ch == '_' {
            out.push(' ');
            capitalize = true;
        } else if capitalize {
            out.extend(ch.to_uppercase());
            capitalize = false;
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        slug.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Turn an arbitrary directory/file name into a valid loom slug.
pub(crate) fn slugify_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut pending_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            pending_dash = true;
        }
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "my-system".to_string()
    } else {
        out
    }
}

pub(crate) fn parse_viewport(raw: &str) -> Result<(u32, u32)> {
    let cleaned = raw.trim().replace('X', "x");
    let mut parts = cleaned.split(['x', ',']).map(str::trim);
    let width = parts.next().unwrap_or("");
    let height = parts.next().unwrap_or("");
    let parse = |value: &str, label: &str| -> Result<u32> {
        value.parse::<u32>().map_err(|_| {
            LoomError::usage(
                format!("invalid viewport `{raw}`: {label} `{value}` is not a number"),
                "Pass a viewport like `--viewport 1440x900`.",
            )
        })
    };
    if width.is_empty() || height.is_empty() {
        return Err(LoomError::usage(
            format!("invalid viewport `{raw}`"),
            "Pass a viewport like `--viewport 1440x900`.",
        ));
    }
    let width = parse(width, "width")?;
    let height = parse(height, "height")?;
    if width == 0 || height == 0 {
        return Err(LoomError::usage(
            format!("invalid viewport `{raw}`"),
            "Width and height must both be greater than zero.",
        ));
    }
    Ok((width, height))
}

/// JSON-friendly snapshot of the effective settings for `show`/`context`.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct CheckSettings {
    pub mode: CheckMode,
    pub root_em_px: f64,
}

/// Canonical stored path for a system.
pub(crate) fn system_dir_string(store: &LoomStore, slug: &str) -> String {
    store.system_dir(slug).display().to_string()
}

/// In-memory lookup of bindings that point at a given system slug.
pub(crate) fn bound_dirs(global: &GlobalConfig, slug: &str) -> Vec<String> {
    global
        .bindings
        .iter()
        .filter(|(_, value)| value.as_str() == slug)
        .map(|(dir, _)| dir.clone())
        .collect()
}
