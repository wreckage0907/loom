//! `loom context [slug]` — the agent hero command: tokens, merged rules, and
//! artifact paths in one deterministic payload.

use serde_json::json;

use crate::config::merge_for_system;
use crate::core::tokens::token_doc_to_json;
use crate::error::Result;
use crate::output;
use crate::store::LoomStore;

use super::common;

pub(crate) fn run(store: &LoomStore, slug: Option<&str>, json: bool) -> Result<()> {
    let resolved = common::resolve(store, slug)?;
    let cfg = resolved.load_config()?;
    let global = store.load_global_config()?;
    let (tokens_css, token_doc) = common::load_tokens(store, &resolved.slug)?;
    let merged = merge_for_system(&global, &cfg)?;

    let tokens_json =
        match common::read_optional(&store.tokens_json_path(&resolved.slug), "tokens.json")? {
            Some(text) => serde_json::from_str::<serde_json::Value>(&text)
                .unwrap_or_else(|_| token_doc_to_json(&token_doc)),
            None => token_doc_to_json(&token_doc),
        };

    let artifacts: Vec<serde_json::Value> = common::artifact_files(store, &resolved.slug)
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            json!({ "name": name, "path": path.display().to_string() })
        })
        .collect();

    let component_set = store.load_components(&resolved.slug)?;
    let components: Vec<super::component::ComponentEntry> = component_set
        .as_ref()
        .map(|set| {
            set.components
                .iter()
                .map(|c| super::component::entry(store, &resolved.slug, c))
                .collect()
        })
        .unwrap_or_default();

    let rules = json!({
        "do": merged.do_rules,
        "dont": merged.dont_rules,
        "guidanceChecklist": merged.guidance().collect::<Vec<_>>(),
    });

    let viewer = cfg.viewer_mode(&global);
    let check_mode = cfg.check_mode(&global);
    let root_em_px = cfg.root_em_px(&global);
    let bound_dirs = common::bound_dirs(&global, &resolved.slug);

    if json {
        let payload = json!({
            "slug": resolved.slug,
            "name": cfg.name,
            "description": cfg.description,
            "systemDir": common::system_dir_string(store, &resolved.slug),
            "provenance": cfg.source,
            "viewer": viewer,
            "check": { "mode": check_mode, "rootEmPx": root_em_px },
            "tokens": tokens_json,
            "tokensCss": tokens_css,
            "tokensCssPath": store.tokens_css_path(&resolved.slug).display().to_string(),
            "tokensJsonPath": store.tokens_json_path(&resolved.slug).display().to_string(),
            "rules": rules,
            "components": components,
            "componentsDir": store.components_dir(&resolved.slug).display().to_string(),
            "artifacts": artifacts,
            "boundDirs": bound_dirs,
        });
        output::print_json(&payload)?;
        return Ok(());
    }

    println!("# {} · {}", resolved.slug, cfg.name);
    if let Some(description) = &cfg.description {
        println!("{description}");
    }
    println!(
        "system: {}",
        common::system_dir_string(store, &resolved.slug)
    );
    println!("provenance: {}", common::provenance_text(&cfg));
    println!(
        "viewer: {} · check: {} · root {}px",
        viewer.as_str(),
        check_mode.as_str(),
        root_em_px
    );
    println!(
        "tokens: {} light · {} dark",
        token_doc.light.len(),
        token_doc.dark.len()
    );
    println!(
        "tokens.css: {}",
        store.tokens_css_path(&resolved.slug).display()
    );
    println!(
        "tokens.json: {}",
        store.tokens_json_path(&resolved.slug).display()
    );

    render_rules_human("Do", &merged.do_rules);
    render_rules_human("Don't", &merged.dont_rules);

    println!("## Components ({})", components.len());
    if let Some(set) = component_set.as_ref().filter(|s| !s.components.is_empty()) {
        println!(
            "Reuse these recipes; don't rebuild them. `loom component <name>` prints one, \
             `loom component --css` the whole CSS bundle."
        );
        for component in &set.components {
            let spec = &component.spec;
            let root = spec
                .root
                .as_deref()
                .map(|r| format!(" `.{r}`"))
                .unwrap_or_default();
            println!(
                "- {}{root} — {}",
                spec.name,
                crate::core::components::first_sentence(&spec.summary)
            );
        }
    } else {
        println!("- none — tokens only");
    }

    println!("## Artifacts");
    if artifacts.is_empty() {
        println!("- none — run `loom new <name>` to scaffold one");
    } else {
        for artifact in &artifacts {
            println!(
                "- {} — {}",
                artifact["name"].as_str().unwrap_or(""),
                artifact["path"].as_str().unwrap_or("")
            );
        }
    }

    if !bound_dirs.is_empty() {
        println!("## Bindings");
        for dir in bound_dirs {
            println!("- {dir}");
        }
    }

    Ok(())
}

fn render_rules_human(title: &str, rules: &[crate::config::MergedRule]) {
    println!("## {title} ({})", rules.len());
    if rules.is_empty() {
        println!("- none");
        return;
    }
    for rule in rules {
        let badge = if rule.is_deterministic() {
            "enforced"
        } else {
            "guidance"
        };
        println!("- [{badge}] {}  ({})", rule.text, rule.id);
    }
}
