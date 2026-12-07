//! `loom diff [slug]` — non-destructive re-extract delta.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::core::aggregate::{build_tokens, Harvest};
use crate::core::diff::{
    diff_three_way, diff_two_way, render_diff_markdown, render_diff_summary, DiffReport,
    TokenChange, TokenMap,
};
use crate::core::tokens::{parse_tokens_css, token_doc_to_json, TokenDocument};
use crate::error::{LoomError, Result};
use crate::harvest::{self, HarvestOptions};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

fn read_harvest(path: &Path) -> Result<Harvest> {
    let text = common::read_text(path, "harvest JSON")?;
    serde_json::from_str::<Harvest>(&text).map_err(|err| {
        LoomError::config(
            format!("invalid harvest JSON in `{}`: {err}", path.display()),
            "Fix the JSON so it matches the harvest schema.",
        )
    })
}

fn normalize_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn fresh_from_url(url: &str) -> Result<TokenMap> {
    let options = HarvestOptions::new(normalize_url(url));
    let raw = harvest::harvest_url(&options)?.json;
    let harvest: Harvest = serde_json::from_str(&raw).map_err(|err| {
        LoomError::external_tool(
            "agent-browser",
            format!("the harvester returned invalid JSON: {err}"),
            "Try again, or pass `--from-harvest <json>`.",
        )
    })?;
    Ok(build_tokens(&harvest).light_map())
}

fn fresh_from_path(path: &Path) -> Result<TokenMap> {
    let target = if path.is_dir() {
        let candidate = path.join("tokens.css");
        if !candidate.is_file() {
            return Err(LoomError::not_found(
                format!("no tokens.css in `{}`", path.display()),
                "Pass a directory containing tokens.css, a tokens.css file, or a harvest JSON.",
            ));
        }
        candidate
    } else {
        path.to_path_buf()
    };

    let is_json = target
        .extension()
        .map(|ext| ext.eq_ignore_ascii_case("json"))
        .unwrap_or(false);
    if is_json {
        return Ok(build_tokens(&read_harvest(&target)?).light_map());
    }

    let css = common::read_text(&target, "tokens file")?;
    Ok(parse_tokens_css(&css).light_map())
}

fn fresh_tokens(fresh: Option<&str>, from_harvest: Option<&Path>) -> Result<TokenMap> {
    if let Some(path) = from_harvest {
        return Ok(build_tokens(&read_harvest(path)?).light_map());
    }
    if let Some(value) = fresh {
        let candidate = Path::new(value);
        if candidate.exists() {
            return fresh_from_path(candidate);
        }
        return fresh_from_url(value);
    }
    Err(LoomError::usage(
        "no fresh token source",
        "Pass `--from-harvest <json>`, `--fresh <path-or-url>`, or extract the system from a URL so `source.url` is set.",
    ))
}

fn render_merged_css(current_css: &str, merged: &TokenMap, doc: &TokenDocument) -> String {
    let mut out = String::new();
    let header = current_css
        .trim_start()
        .starts_with("/*")
        .then(|| {
            let end = current_css.find("*/")?;
            Some(current_css[..end + 2].to_string())
        })
        .flatten();
    if let Some(header) = header {
        out.push_str(&header);
        out.push('\n');
    } else {
        out.push_str("/* tokens.css — merged by loom diff (human overrides preserved) */\n");
    }
    out.push_str("\n:root {\n");
    for (name, value) in merged {
        if name.starts_with("--") {
            out.push_str(&format!("  {name}: {value};\n"));
        }
    }
    out.push_str("}\n");

    if !doc.dark.is_empty() {
        out.push_str("\n[data-theme=\"dark\"] {\n");
        for (name, value) in doc.dark_map() {
            out.push_str(&format!("  {name}: {value};\n"));
        }
        out.push_str("}\n");
    }
    out
}

fn print_human(
    slug: &str,
    mode: &str,
    report: &DiffReport,
    audit: Option<&PathBuf>,
    applied: bool,
) {
    println!("diff · {slug} · {mode}");
    println!("{}", render_diff_summary(report));
    if let Some(path) = audit {
        println!("audit: {}", path.display());
    }
    if applied {
        println!("applied: tokens.css, tokens.json, and style-guide.html updated");
    }

    if report.change_count() == 0 {
        println!("no changes");
        return;
    }

    println!("changes:");
    for change in report.changes() {
        match change {
            TokenChange::Added { name, value } => println!("  + {name} = {value}"),
            TokenChange::Removed { name, old_value } => println!("  - {name} (was {old_value})"),
            TokenChange::Changed {
                name,
                old_value,
                new_value,
            } => println!("  ~ {name}: {old_value} → {new_value}"),
            TokenChange::Renamed {
                old_name,
                new_name,
                value,
            } => println!("  → {old_name} → {new_name} = {value}"),
            TokenChange::HumanOverridePreserved {
                name,
                human_value,
                fresh_value,
                ..
            } => println!("  = {name}: kept {human_value} (fresh {fresh_value})"),
            TokenChange::Conflict {
                name,
                human_value,
                fresh_value,
                ..
            } => println!("  ! {name}: kept {human_value} (fresh {fresh_value})"),
        }
    }
}

pub(crate) fn run(
    store: &LoomStore,
    slug: Option<&str>,
    fresh: Option<&str>,
    from_harvest: Option<&Path>,
    apply: bool,
    write_audit: bool,
    json: bool,
) -> Result<()> {
    let resolved = common::resolve(store, slug)?;
    let slug = resolved.slug.clone();
    let cfg = store.load_system_config(&slug)?;
    let (current_css, current_doc) = common::load_tokens(store, &slug)?;
    let current = current_doc.light_map();

    let baseline_path = store.harvest_cache_dir().join(format!("{slug}-light.json"));
    let baseline = if baseline_path.is_file() {
        Some(build_tokens(&read_harvest(&baseline_path)?).light_map())
    } else {
        None
    };

    let fresh_map = if let Some(value) = from_harvest {
        build_tokens(&read_harvest(value)?).light_map()
    } else if let Some(value) = fresh {
        fresh_tokens(Some(value), None)?
    } else if let Some(url) = cfg
        .source
        .url
        .as_deref()
        .filter(|url| !url.trim().is_empty())
    {
        fresh_from_url(url)?
    } else {
        return Err(LoomError::usage(
            "no fresh token source",
            "Pass `--from-harvest <json>` or `--fresh <path-or-url>`, or extract this system from a URL so `source.url` is set.",
        ));
    };

    let (report, mode) = match &baseline {
        Some(baseline) => (diff_three_way(baseline, &current, &fresh_map), "three-way"),
        None => (diff_two_way(&current, &fresh_map), "two-way"),
    };

    let mut audit_path = None;
    if write_audit {
        let markdown = render_diff_markdown(&slug, &report);
        let path = store.system_dir(&slug).join("RE-MELT.md");
        store::atomic_write(&path, markdown.as_bytes())?;
        audit_path = Some(path);
    }

    let mut applied = false;
    if apply {
        let css = render_merged_css(&current_css, &report.merged, &current_doc);
        let json_doc = token_doc_to_json(&parse_tokens_css(&css));
        common::write_tokens_files(store, &slug, &css, Some(json_doc))?;
        common::write_style_guide(store, &slug, &cfg, &store.load_global_config()?)?;
        applied = true;
    }

    if json {
        let payload = json!({
            "slug": slug,
            "mode": mode,
            "applied": applied,
            "audit": audit_path.as_ref().map(|path| path.display().to_string()),
            "report": report,
        });
        output::print_json(&payload)?;
        return Ok(());
    }

    print_human(&slug, mode, &report, audit_path.as_ref(), applied);
    Ok(())
}
