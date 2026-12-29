//! `loom diff [slug]` — non-destructive re-extract delta.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::json;

use crate::config::{guidance_rules, RulePolarity, SystemConfig};
use crate::core::aggregate::{build_tokens, Harvest};
use crate::core::diff::{
    diff_three_way, diff_two_way, render_diff_markdown, render_diff_summary, DiffReport,
    TokenChange, TokenMap,
};
use crate::core::tokens::{parse_tokens_css, token_doc_to_json};
use crate::error::{LoomError, Result};
use crate::harvest::{self, HarvestOptions};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;
use super::design_md::{self, DesignFile};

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

/// What the system is compared with.
enum Fresh {
    Tokens(TokenMap),
    DesignMd(DesignFile),
}

fn fresh_source(value: &str) -> Result<Fresh> {
    let path = Path::new(value);
    if let Some(source) = design_md::find(path) {
        return design_md::load(&source).map(Fresh::DesignMd);
    }
    if path.exists() {
        return fresh_from_path(path).map(Fresh::Tokens);
    }
    let markdown = |path: &str| path.to_ascii_lowercase().ends_with(".md");
    if design_md::is_url(value) {
        // `https://point.md` is a site: only the part after the host is a file.
        let page = value.split(['?', '#']).next().unwrap_or_default();
        if page.splitn(4, '/').nth(3).is_some_and(markdown) {
            return Err(design_md::download_first(value, "diff <slug> --fresh -"));
        }
    } else if markdown(value) {
        return Err(LoomError::not_found(
            format!("no such file: {value}"),
            format!("Check the path. For a site with that name, pass `https://{value}`."),
        ));
    }
    fresh_from_url(value).map(Fresh::Tokens)
}

fn compare(baseline: Option<&TokenMap>, current: &TokenMap, fresh: &TokenMap) -> DiffReport {
    match baseline {
        Some(baseline) => diff_three_way(baseline, current, fresh),
        None => diff_two_way(current, fresh),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct GuidanceRule {
    polarity: RulePolarity,
    text: String,
}

/// The rules that a new DESIGN.md adds and takes away.
#[derive(Debug, Default, Serialize)]
struct RuleChanges {
    added: Vec<GuidanceRule>,
    removed: Vec<GuidanceRule>,
}

impl RuleChanges {
    /// As with tokens, a person's edit wins: a rule that they changed or deleted
    /// does not come back, and one that they gave a check stays.
    fn new(baseline: Option<&DesignFile>, cfg: &SystemConfig, fresh: &DesignFile) -> Self {
        let rules = |file: &DesignFile| -> Vec<GuidanceRule> {
            let rules = file.doc.rules.iter().cloned();
            rules
                .map(|(polarity, text)| GuidanceRule { polarity, text })
                .collect()
        };
        let current: Vec<(GuidanceRule, bool)> = [
            (RulePolarity::Do, &cfg.rules.do_rules),
            (RulePolarity::Dont, &cfg.rules.dont_rules),
        ]
        .into_iter()
        .flat_map(|(polarity, rules)| {
            rules.iter().map(move |rule| {
                let text = rule.text.clone();
                (GuidanceRule { polarity, text }, rule.is_guidance())
            })
        })
        .collect();
        let (before, after) = (baseline.map(rules).unwrap_or_default(), rules(fresh));
        let known = |rule: &GuidanceRule| {
            before.contains(rule) || current.iter().any(|(own, _)| own == rule)
        };
        Self {
            added: after.iter().filter(|rule| !known(rule)).cloned().collect(),
            removed: before
                .iter()
                .filter(|rule| !after.contains(rule) && current.contains(&((*rule).clone(), true)))
                .cloned()
                .collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    fn apply(&self, cfg: &mut SystemConfig) {
        let sets = [
            (RulePolarity::Do, &mut cfg.rules.do_rules),
            (RulePolarity::Dont, &mut cfg.rules.dont_rules),
        ];
        let mut used = HashSet::new();
        for (polarity, rules) in sets {
            rules.retain(|rule| {
                let gone = |old: &GuidanceRule| old.polarity == polarity && old.text == rule.text;
                rule.enforce.is_some() || !self.removed.iter().any(gone)
            });
            used.extend(rules.iter().map(|rule| rule.id.clone()));
        }
        let added = self.added.iter().cloned();
        let added = added.map(|rule| (rule.polarity, rule.text)).collect();
        let (do_rules, dont_rules) = guidance_rules(added, used);
        cfg.rules.do_rules.extend(do_rules);
        cfg.rules.dont_rules.extend(dont_rules);
    }

    fn lines(&self) -> Vec<String> {
        let line = |sign: char, rule: &GuidanceRule| {
            let side = match rule.polarity {
                RulePolarity::Do => "Do",
                RulePolarity::Dont => "Don't",
            };
            format!("{sign} {side}: {}", rule.text)
        };
        let added = self.added.iter().map(|rule| line('+', rule));
        added
            .chain(self.removed.iter().map(|rule| line('-', rule)))
            .collect()
    }
}

/// What a DESIGN.md changes besides the light tokens.
struct DesignChanges {
    file: DesignFile,
    dark: DiffReport,
    rules: RuleChanges,
}

/// The files that `--apply` writes. They belong together: the kept DESIGN.md
/// decides what counts as a change the next time.
fn applied_files(
    store: &LoomStore,
    slug: &str,
    css: &str,
    cfg: &SystemConfig,
    design: Option<&DesignChanges>,
) -> Result<Vec<(PathBuf, String)>> {
    let tokens = token_doc_to_json(&parse_tokens_css(css));
    let mut files = common::tokens_files(store, slug, css, &tokens)?.to_vec();
    if let Some(design) = design {
        if !design.rules.is_empty() {
            cfg.validate()?;
            files.push((store.system_config_path(slug), cfg.to_yaml_string()?));
        }
        files.push((store.imported_design_path(slug), design.file.text.clone()));
    }
    Ok(files)
}

fn render_merged_css(current_css: &str, merged: &TokenMap, dark: &TokenMap) -> String {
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

    if !dark.is_empty() {
        out.push_str("\n[data-theme=\"dark\"] {\n");
        for (name, value) in dark {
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
    design: Option<&DesignChanges>,
    audit: Option<&PathBuf>,
    applied: bool,
) {
    println!("diff · {slug} · {mode}");
    println!("{}", render_diff_summary(report));
    if let Some(path) = audit {
        println!("audit: {}", path.display());
    }
    if applied {
        let rules = design.is_some_and(|design| !design.rules.is_empty());
        let rules = if rules { " loom.yaml," } else { "" };
        println!("applied: tokens.css, tokens.json,{rules} and style-guide.html updated");
    }

    let dark = design.map(|design| &design.dark);
    let rules = design
        .map(|design| design.rules.lines())
        .unwrap_or_default();
    if report.change_count() + dark.map_or(0, DiffReport::change_count) + rules.len() == 0 {
        println!("no changes");
    }
    print_changes("changes", report);
    if let Some(dark) = dark {
        print_changes("changes in the dark theme", dark);
    }
    if !rules.is_empty() {
        println!("rules:");
        for line in rules {
            println!("  {line}");
        }
    }
    if let Some(design) = design {
        design_md::print_notes(&design.file.doc.notes);
    }
}

fn print_changes(heading: &str, report: &DiffReport) {
    if report.change_count() == 0 {
        return;
    }
    println!("{heading}:");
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
    let slug = common::resolve(store, slug)?.slug;
    let mut cfg = store.load_system_config(&slug)?;
    let (current_css, current_doc) = common::load_tokens(store, &slug)?;

    let fresh = if let Some(path) = from_harvest {
        Fresh::Tokens(build_tokens(&read_harvest(path)?).light_map())
    } else if let Some(value) = fresh {
        fresh_source(value)?
    } else if let Some(url) = cfg
        .source
        .url
        .as_deref()
        .filter(|url| !url.trim().is_empty())
    {
        Fresh::Tokens(fresh_from_url(url)?)
    } else {
        return Err(LoomError::usage(
            "no fresh token source",
            "Pass `--from-harvest <json>` or `--fresh <path-or-url>`, or extract this system from a URL so `source.url` is set.",
        ));
    };

    let current = current_doc.light_map();
    let (report, three_way, design) = match fresh {
        Fresh::Tokens(fresh) => {
            let path = store.harvest_cache_dir().join(format!("{slug}-light.json"));
            let baseline = if path.is_file() {
                Some(build_tokens(&read_harvest(&path)?).light_map())
            } else {
                None
            };
            let report = compare(baseline.as_ref(), &current, &fresh);
            (report, baseline.is_some(), None)
        }
        Fresh::DesignMd(file) => {
            let path = store.imported_design_path(&slug);
            let baseline = common::read_optional(&path, "imported DESIGN.md")?
                .map(|text| design_md::parse(text, &path.display().to_string()))
                .transpose()?;
            let before = baseline
                .as_ref()
                .map(|file| parse_tokens_css(&file.doc.tokens_css));
            let after = parse_tokens_css(&file.doc.tokens_css);
            let light = before.as_ref().map(|doc| doc.light_map());
            let dark = before.as_ref().map(|doc| doc.dark_map());
            let report = compare(light.as_ref(), &current, &after.light_map());
            let design = DesignChanges {
                dark: compare(dark.as_ref(), &current_doc.dark_map(), &after.dark_map()),
                rules: RuleChanges::new(baseline.as_ref(), &cfg, &file),
                file,
            };
            (report, baseline.is_some(), Some(design))
        }
    };
    let mode = if three_way { "three-way" } else { "two-way" };

    let mut audit_path = None;
    if write_audit {
        let mut markdown = render_diff_markdown(&slug, &report);
        if let Some(design) = &design {
            markdown.push_str("\n---\n\n");
            markdown.push_str(&render_diff_markdown(
                &format!("{slug}, dark theme"),
                &design.dark,
            ));
            if !design.rules.is_empty() {
                markdown.push_str("\n## Rules\n\n```diff\n");
                markdown.push_str(&design.rules.lines().join("\n"));
                markdown.push_str("\n```\n");
            }
        }
        let path = store.system_dir(&slug).join("RE-MELT.md");
        store::atomic_write(&path, markdown.as_bytes())?;
        audit_path = Some(path);
    }

    if apply {
        let dark = match &design {
            Some(design) => design.dark.merged.clone(),
            None => current_doc.dark_map(),
        };
        let css = render_merged_css(&current_css, &report.merged, &dark);
        if let Some(design) = &design {
            design.rules.apply(&mut cfg);
        }
        let files = applied_files(store, &slug, &css, &cfg, design.as_ref())?;
        store::atomic_write_all(&files)?;
        common::write_style_guide(store, &slug, &cfg, &store.load_global_config()?)?;
    }

    if json {
        let mut payload = json!({
            "slug": slug,
            "mode": mode,
            "applied": apply,
            "audit": audit_path.as_ref().map(|path| path.display().to_string()),
            "report": report,
        });
        if let Some(design) = &design {
            payload["dark"] = json!(design.dark);
            payload["rules"] = json!(design.rules);
            payload["notes"] = json!(design.file.doc.notes);
        }
        output::print_json(&payload)?;
        return Ok(());
    }

    print_human(
        &slug,
        mode,
        &report,
        design.as_ref(),
        audit_path.as_ref(),
        apply,
    );
    Ok(())
}
