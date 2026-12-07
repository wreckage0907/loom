//! `loom new <kind> <name>`: create a stored artifact and its sidecar.

use std::fs;
use std::io::Read;
use std::path::Path;

use chrono::{SecondsFormat, Utc};
use serde::Serialize;

use crate::browser;
use crate::cli::NewArgs;
use crate::core::artifact::{artifact_id, page_title, render_blank, render_doc, Kind, Sidecar};
use crate::core::styleguide::render_artboard;
use crate::error::{LoomError, Result};
use crate::output;
use crate::store::{self, LoomStore};

use super::common;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NewOutput {
    id: String,
    kind: Kind,
    name: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    path: String,
    sidecar: String,
    opened: bool,
}

/// Read `--from`: a file, or stdin for `-`.
fn read_source(path: &Path) -> Result<String> {
    if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map_err(|err| {
            LoomError::io(
                "failed to read the source from stdin",
                "Pipe UTF-8 text into `--from -`, or pass a file path.",
                err,
            )
        })?;
        return Ok(text);
    }
    common::read_text(path, "artifact source")
}

fn resolve_project(args: &NewArgs) -> Result<Option<String>> {
    if args.no_project {
        return Ok(None);
    }
    let (dir, explicit) = match &args.project {
        Some(dir) => (dir.clone(), true),
        None => (common::cwd()?, false),
    };
    let canonical = fs::canonicalize(&dir).map_err(|err| {
        LoomError::io(
            format!("project directory `{}` is not readable", dir.display()),
            "Pass an existing directory to `--project`, or use `--no-project`.",
            err,
        )
    })?;
    let root = if explicit {
        canonical
    } else {
        common::project_root(&canonical)
    };
    Ok(Some(root.display().to_string()))
}

fn first_heading(markdown: &str) -> Option<String> {
    markdown
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .map(str::trim)
        .filter(|heading| !heading.is_empty())
        .map(str::to_string)
}

fn check_label(kind: Kind, label: Option<&str>) -> Result<()> {
    match (kind, label) {
        (Kind::Other, None) => Err(LoomError::usage(
            "`other` artifacts need a category label",
            "Pass `--label <word>`, for example `--label moodboard`.",
        )),
        (kind, Some(_)) if kind != Kind::Other => Err(LoomError::usage(
            format!("`--label` only applies to `other`, not `{}`", kind.as_str()),
            "Drop `--label`, or create the artifact as `loom new other`.",
        )),
        _ => Ok(()),
    }
}

fn resolve_system(store: &LoomStore, args: &NewArgs) -> Result<Option<String>> {
    match args.kind {
        Kind::Artboard => Ok(Some(common::resolve(store, args.system.as_deref())?.slug)),
        Kind::Doc if args.system.is_some() => Err(LoomError::usage(
            "docs are rendered by loom and are not gated against a system",
            "Drop `--system`; it applies to artboard, diagram, and other.",
        )),
        _ => match args.system.as_deref() {
            Some(slug) => Ok(Some(
                store.resolve_system(Some(slug), &common::cwd()?)?.slug,
            )),
            None => Ok(None),
        },
    }
}

fn render(
    store: &LoomStore,
    kind: Kind,
    title: &str,
    system: Option<&str>,
    source: Option<String>,
) -> Result<String> {
    if kind == Kind::Doc {
        let markdown = source.unwrap_or_else(|| format!("# {title}\n"));
        return Ok(render_doc(title, &markdown));
    }
    if let Some(page) = source {
        return Ok(page);
    }
    let tokens = match system {
        Some(slug) => Some(common::read_tokens_css(store, slug)?),
        None => None,
    };
    match (kind, system, tokens.as_deref()) {
        (Kind::Artboard, Some(slug), Some(tokens_css)) => {
            let components_css = store
                .load_components(slug)?
                .map(|set| set.bundle_css())
                .unwrap_or_default();
            Ok(render_artboard(title, slug, tokens_css, &components_css))
        }
        (_, Some(slug), Some(tokens_css)) => {
            Ok(render_blank(title, kind, Some((slug, tokens_css))))
        }
        _ => Ok(render_blank(title, kind, None)),
    }
}

pub(crate) fn run(store: &LoomStore, args: &NewArgs, json: bool) -> Result<()> {
    let kind = args.kind;
    store::validate_artifact_name(&args.name)?;
    check_label(kind, args.label.as_deref())?;
    let system = resolve_system(store, args)?;
    let source = args.from.as_deref().map(read_source).transpose()?;

    let derived = source.as_deref().and_then(|text| match kind {
        Kind::Doc => first_heading(text),
        _ => page_title(text),
    });
    let title = args
        .title
        .clone()
        .or(derived)
        .unwrap_or_else(|| common::title_from_slug(&args.name));

    let html = render(store, kind, &title, system.as_deref(), source)?;
    let sidecar = Sidecar {
        title,
        kind,
        label: args.label.clone(),
        project: resolve_project(args)?,
        system,
        created: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
    };
    let page = store.write_artifact(&args.name, &html, &sidecar, args.force)?;

    let opened = if args.open {
        browser::open(&page)?;
        true
    } else {
        false
    };

    let id = artifact_id(kind, &args.name);
    let gated = sidecar.system.is_some();
    if json {
        output::print_json(&NewOutput {
            id,
            kind,
            name: args.name.clone(),
            title: sidecar.title,
            label: sidecar.label,
            system: sidecar.system,
            project: sidecar.project,
            path: page.display().to_string(),
            sidecar: store
                .artifact_sidecar_path(kind, &args.name)
                .display()
                .to_string(),
            opened,
        })?;
        return Ok(());
    }

    println!("created {id} · {}", page.display());
    if opened {
        println!("opened in the browser");
    }
    if gated {
        println!("next: edit the page, then `loom check {id}`");
    } else {
        println!("next: edit the page, then `loom open {id}`");
    }
    Ok(())
}
