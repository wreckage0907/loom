//! `loom context [slug]` — what an agent reads before it writes a page: a short
//! index by default, the values of some token groups with `--tokens`, or
//! everything in one payload with `--full`.

use serde::Serialize;
use serde_json::json;

use crate::config::{merge_for_system, SystemConfig};
use crate::core::components::{first_sentence, ComponentSet, Level};
use crate::core::styleguide::RuleDisplay;
use crate::core::token_index::{compact, GroupValues, TokenGroup, TokenIndex};
use crate::core::tokens::token_doc_to_json;
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::LoomStore;

use super::common;

/// How much of the system to print.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum View {
    Index,
    Tokens(Vec<String>),
    Full,
}

impl View {
    pub(crate) fn from_flags(tokens: Vec<String>, full: bool) -> Self {
        match (tokens.is_empty(), full) {
            (_, true) => Self::Full,
            (true, false) => Self::Index,
            (false, false) => Self::Tokens(tokens),
        }
    }
}

/// How the index shortens names, for a reader who has only the index.
const NOTATION: &str = "--a-{b,c} stands for --a-b and --a-c";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexOutput<'a> {
    slug: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    system_dir: String,
    rules: Rules,
    tokens: Tokens<'a>,
    /// Page layouts. A screen starts from one of them.
    pages: Vec<Recipe<'a>>,
    /// The parts that go inside a page.
    components: Vec<Recipe<'a>>,
    commands: Commands,
}

#[derive(Debug, Serialize)]
struct Rules {
    #[serde(rename = "do")]
    do_rules: Vec<RuleDisplay>,
    #[serde(rename = "dont")]
    dont_rules: Vec<RuleDisplay>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Tokens<'a> {
    count: usize,
    dark_overrides: usize,
    notation: &'static str,
    groups: Vec<GroupNames<'a>>,
}

#[derive(Debug, Serialize)]
struct GroupNames<'a> {
    group: &'a str,
    count: usize,
    names: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Recipe<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    root: Option<&'a str>,
    /// First sentence of the summary: when to use it.
    rule: &'a str,
}

impl<'a> Recipe<'a> {
    fn at(level: Level, recipes: Option<&'a ComponentSet>) -> Vec<Self> {
        recipes
            .into_iter()
            .flat_map(|set| set.at(level))
            .map(|recipe| Self {
                name: &recipe.spec.name,
                root: recipe.spec.root.as_deref(),
                rule: first_sentence(&recipe.spec.summary),
            })
            .collect()
    }
}

/// The commands that fetch the rest. They name the system, so they work from
/// any directory.
#[derive(Debug, Serialize)]
struct Commands {
    tokens: String,
    component: String,
    rules: String,
    full: String,
    check: String,
}

impl Commands {
    fn new(slug: &str) -> Self {
        Self {
            tokens: format!("loom context {slug} --tokens <group>[,<group>] --json"),
            component: format!("loom component <name> --system {slug} --json"),
            rules: format!("loom rules {slug} --json"),
            full: format!("loom context {slug} --full --json"),
            check: format!("loom check <file> --system {slug} --json"),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ValuesOutput<'a> {
    slug: &'a str,
    tokens_css_path: String,
    groups: Vec<GroupValues<'a>>,
}

pub(crate) fn run(store: &LoomStore, slug: Option<&str>, view: &View, json: bool) -> Result<()> {
    let resolved = common::resolve(store, slug)?;
    let cfg = resolved.load_config()?;
    match view {
        View::Index => index(store, &resolved.slug, &cfg, json),
        View::Tokens(groups) => values(store, &resolved.slug, groups, json),
        View::Full => full(store, &resolved.slug, &cfg, json),
    }
}

fn index(store: &LoomStore, slug: &str, cfg: &SystemConfig, json: bool) -> Result<()> {
    let merged = merge_for_system(&store.load_global_config()?, cfg)?;
    let (do_rules, dont_rules) = common::rule_displays(&merged);
    let tokens = TokenIndex::new(&common::read_tokens_css(store, slug)?);
    let groups = tokens.groups();
    let recipes = store.load_components(slug)?;
    let out = IndexOutput {
        slug,
        name: &cfg.name,
        description: cfg.description.as_deref(),
        system_dir: common::system_dir_string(store, slug),
        rules: Rules {
            do_rules,
            dont_rules,
        },
        tokens: Tokens {
            count: groups.iter().map(|group| group.names.len()).sum(),
            dark_overrides: tokens.dark_overrides(),
            notation: NOTATION,
            groups: groups
                .iter()
                .map(|group| GroupNames {
                    group: &group.id,
                    count: group.names.len(),
                    names: compact(&group.names),
                })
                .collect(),
        },
        pages: Recipe::at(Level::Page, recipes.as_ref()),
        components: Recipe::at(Level::Component, recipes.as_ref()),
        commands: Commands::new(slug),
    };
    if json {
        return output::print_json(&out);
    }
    print_index(&out);
    Ok(())
}

fn print_index(out: &IndexOutput<'_>) {
    println!("# {} · {}", out.slug, out.name);
    if let Some(description) = out.description {
        println!("{description}");
    }
    println!("system: {}", out.system_dir);
    render_rules_human("Do", &out.rules.do_rules);
    render_rules_human("Don't", &out.rules.dont_rules);

    let tokens = &out.tokens;
    println!("## Tokens ({})", tokens.count);
    if tokens.groups.is_empty() {
        println!("- none");
    } else {
        let dark = tokens.dark_overrides;
        println!("{NOTATION}. Tokens with a dark override: {dark}.");
    }
    for group in &tokens.groups {
        let names = group.names.join(" ");
        println!("- {} ({}): {names}", group.group, group.count);
    }

    for (title, recipes) in [("Pages", &out.pages), ("Components", &out.components)] {
        println!("## {title} ({})", recipes.len());
        if recipes.is_empty() {
            println!("- none");
        }
        print_recipes(recipes);
    }

    println!("## Next");
    let commands = &out.commands;
    for (label, command) in [
        ("token values", &commands.tokens),
        ("one recipe", &commands.component),
        ("rules in full", &commands.rules),
        ("everything", &commands.full),
        ("gate a page", &commands.check),
    ] {
        println!("- {label}: `{command}`");
    }
}

fn print_recipes(recipes: &[Recipe<'_>]) {
    for Recipe { name, root, rule } in recipes {
        let root = root.map(|root| format!(" `.{root}`")).unwrap_or_default();
        println!("- {name}{root} — {rule}");
    }
}

fn values(store: &LoomStore, slug: &str, wanted: &[String], json: bool) -> Result<()> {
    let tokens = TokenIndex::new(&common::read_tokens_css(store, slug)?);
    let groups = tokens.groups();
    let mut found: Vec<&TokenGroup<'_>> = Vec::new();
    // A trailing comma adds an empty name.
    for id in wanted
        .iter()
        .map(|id| id.trim())
        .filter(|id| !id.is_empty())
    {
        let Some(group) = groups.iter().find(|group| group.id == id) else {
            return Err(LoomError::not_found(
                format!("system `{slug}` has no token group `{id}`"),
                known_groups(store, slug, &groups),
            ));
        };
        if !found.contains(&group) {
            found.push(group);
        }
    }
    if found.is_empty() {
        return Err(LoomError::usage(
            "`--tokens` needs the name of a token group",
            known_groups(store, slug, &groups),
        ));
    }
    let out = ValuesOutput {
        slug,
        tokens_css_path: store.tokens_css_path(slug).display().to_string(),
        groups: found.iter().map(|group| tokens.values(group)).collect(),
    };
    if json {
        return output::print_json(&out);
    }
    for group in &out.groups {
        print_values(slug, group);
    }
    Ok(())
}

fn print_values(slug: &str, group: &GroupValues<'_>) {
    println!("# {slug} · {}", group.group);
    for (name, value) in &group.light {
        println!("{name}: {value}");
    }
    for (scope, values) in std::iter::once(("dark", &group.dark))
        .chain(group.scoped.iter().map(|s| (s.scope, &s.values)))
        .chain(std::iter::once(("notes", &group.notes)))
        .filter(|(_, values)| !values.is_empty())
    {
        println!("## {scope}");
        for (name, value) in values {
            println!("{name}: {value}");
        }
    }
}

/// The fix for a `--tokens` value that names no group.
fn known_groups(store: &LoomStore, slug: &str, groups: &[TokenGroup<'_>]) -> String {
    if groups.is_empty() {
        return format!(
            "The system has no tokens yet. Add them to {}.",
            store.tokens_css_path(slug).display()
        );
    }
    let ids: Vec<&str> = groups.iter().map(|group| group.id.as_str()).collect();
    format!("Use one or more of: {}.", ids.join(", "))
}

fn full(store: &LoomStore, slug: &str, cfg: &SystemConfig, json: bool) -> Result<()> {
    let global = store.load_global_config()?;
    let (tokens_css, token_doc) = common::load_tokens(store, slug)?;
    let merged = merge_for_system(&global, cfg)?;

    let tokens_json = match common::read_optional(&store.tokens_json_path(slug), "tokens.json")? {
        Some(text) => serde_json::from_str::<serde_json::Value>(&text)
            .unwrap_or_else(|_| token_doc_to_json(&token_doc)),
        None => token_doc_to_json(&token_doc),
    };

    let artifacts: Vec<serde_json::Value> = common::artifact_files(store, slug)
        .into_iter()
        .map(|path| {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| path.display().to_string());
            json!({ "name": name, "path": path.display().to_string() })
        })
        .collect();

    let component_set = store.load_components(slug)?;
    let components: Vec<super::component::ComponentEntry> = component_set
        .as_ref()
        .map(|set| {
            set.components
                .iter()
                .map(|c| super::component::entry(store, slug, c))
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
    let bound_dirs = common::bound_dirs(&global, slug);

    if json {
        let payload = json!({
            "slug": slug,
            "name": cfg.name,
            "description": cfg.description,
            "systemDir": common::system_dir_string(store, slug),
            "provenance": cfg.source,
            "viewer": viewer,
            "check": { "mode": check_mode, "rootEmPx": root_em_px },
            "tokens": tokens_json,
            "tokensCss": tokens_css,
            "tokensCssPath": store.tokens_css_path(slug).display().to_string(),
            "tokensJsonPath": store.tokens_json_path(slug).display().to_string(),
            "rules": rules,
            "components": components,
            "componentsDir": store.components_dir(slug).display().to_string(),
            "artifacts": artifacts,
            "boundDirs": bound_dirs,
        });
        output::print_json(&payload)?;
        return Ok(());
    }

    println!("# {} · {}", slug, cfg.name);
    if let Some(description) = &cfg.description {
        println!("{description}");
    }
    println!("system: {}", common::system_dir_string(store, slug));
    println!("provenance: {}", common::provenance_text(cfg));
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
    println!("tokens.css: {}", store.tokens_css_path(slug).display());
    println!("tokens.json: {}", store.tokens_json_path(slug).display());

    let (do_rules, dont_rules) = common::rule_displays(&merged);
    render_rules_human("Do", &do_rules);
    render_rules_human("Don't", &dont_rules);

    let pages = Recipe::at(Level::Page, component_set.as_ref());
    if !pages.is_empty() {
        println!("## Pages ({})", pages.len());
        println!("Start a screen from one of these layouts.");
        print_recipes(&pages);
    }
    let parts = Recipe::at(Level::Component, component_set.as_ref());
    println!("## Components ({})", parts.len());
    if components.is_empty() {
        println!("- none — tokens only");
    } else {
        println!(
            "Reuse these recipes; don't rebuild them. `loom component <name>` prints one, \
             `loom component --css` the whole CSS bundle."
        );
        print_recipes(&parts);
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

fn render_rules_human(title: &str, rules: &[RuleDisplay]) {
    println!("## {title} ({})", rules.len());
    if rules.is_empty() {
        println!("- none");
        return;
    }
    for rule in rules {
        let badge = if rule.enforced {
            "enforced"
        } else {
            "guidance"
        };
        println!("- [{badge}] {}  ({})", rule.text, rule.id);
    }
}
