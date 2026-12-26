//! The guide's Components section: recipe previews with their own theme, or
//! labeled examples drawn from the tokens when a system ships no recipes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{esc, is_safe_var_name, sanitize_style_payload};
use crate::core::components::ComponentSet;
use crate::core::css_lexer::lex_css;
use crate::core::tokens::{parse_page_tokens, TokenDocument};

/// The preview theme control. It offers the themes the system defines, or says
/// that there is only one. Token examples may also use Loom's own dark colors,
/// under a label that cannot be mistaken for a system theme.
pub(super) fn render_theme_picker(doc: &TokenDocument, has_recipes: bool) -> String {
    let only = |theme: &str, label: &str, missing: &str| {
        format!(
            r#"<p class="sg-themes" data-only="{theme}"><strong>{label} only</strong> This system defines no {missing} theme.</p>"#
        )
    };
    let dark = match (doc.light.is_empty(), doc.has_dark()) {
        (true, true) => return only("dark", "Dark", "light"),
        (false, true) => "Dark",
        (_, false) if has_recipes => return only("light", "Light", "dark"),
        (_, false) => "Dark <small>Loom preview</small>",
    };
    format!(
        r#"<form class="sg-themes" autocomplete="off"><div role="radiogroup" aria-label="Preview theme"><span aria-hidden="true">Preview theme</span>
<label><input type="radio" name="sg-preview-theme" value="light" checked>Light</label>
<label><input type="radio" name="sg-preview-theme" value="dark">{dark}</label></div></form>"#
    )
}

/// An example box carries its own theme, so the rest of the guide never
/// changes with it and a dark-only system is dark in print and without scripts.
fn open_box(class: &str, doc: &TokenDocument) -> String {
    let (dark, theme) = if doc.light.is_empty() && doc.has_dark() {
        (" dark", "dark")
    } else {
        ("", "light")
    };
    format!(r#"<div class="{class}{dark}" data-theme="{theme}">"#)
}

/// Generic parts for a system without recipes.
pub(super) fn render_examples(doc: &TokenDocument) -> String {
    let dark = if doc.has_dark() {
        ""
    } else {
        " The system has no dark theme, so the dark preview uses Loom's viewer colors."
    };
    let preview = open_box("sg-preview", doc);
    format!(
        r#"<span class="sg-section-note">Illustrative examples · this system has no component recipes</span>
<p class="sg-comp-summary">Loom drew these from the system's tokens to show them working together. They are not components you can import.{dark}</p>
{preview}
  <div class="pv-row">
    <button class="pv-btn pv-btn-primary" type="button">Primary action</button>
    <button class="pv-btn pv-btn-secondary" type="button">Secondary</button>
    <button class="pv-btn pv-btn-ghost" type="button">Ghost</button>
  </div>
  <div class="pv-row">
    <span class="pv-badge pv-badge-success">+ 2.4%</span>
    <span class="pv-badge pv-badge-danger">− 1.1%</span>
    <span class="pv-badge pv-badge-warning">Pending</span>
  </div>
  <label class="pv-label">Label / email
    <input class="pv-input" type="email" placeholder="you@example.com" value="">
  </label>
  <div class="pv-card">
    <div class="pv-card-label">Total balance</div>
    <div class="pv-card-value">$12,480.55</div>
    <div class="pv-card-meta">+ $320.10 this month</div>
  </div>
</div>"#
    )
}

/// The system's own component recipes: an index, then one row per recipe with
/// its name, its frozen specimen and everything needed to reuse it. Specimen
/// HTML is the system's own file, inserted as-is (it is the thing being shown).
pub(super) fn render_recipes(set: &ComponentSet, doc: &TokenDocument, slug: &str) -> String {
    let mut html = String::new();
    let preview = open_box("sg-specimen", doc);
    let source = set
        .manifest
        .source
        .as_ref()
        .map(|s| {
            let mut parts = Vec::new();
            if let Some(p) = &s.package {
                parts.push(p.clone());
            }
            if let Some(r) = &s.git_ref {
                parts.push(format!("@ {r}"));
            }
            parts.join(" ")
        })
        .filter(|s| !s.is_empty())
        .map(|s| format!(" · from {}", esc(&s)))
        .unwrap_or_default();
    let count = set.components.len();
    let unit = if count == 1 { "recipe" } else { "recipes" };
    let _ = write!(
        html,
        r#"<span class="sg-section-note">{count} {unit}{source} · reuse, don't rebuild</span>
<nav class="sg-comp-index" aria-label="Recipes">"#
    );
    for component in &set.components {
        let _ = write!(
            html,
            r##"<a href="#component-{}">{}</a>"##,
            esc(&component.spec.name),
            esc(&component.spec.title)
        );
    }
    html.push_str("</nav>\n<div class=\"sg-comp-cols\" aria-hidden=\"true\"><span>Name</span><span>Preview</span></div>\n");

    for component in &set.components {
        let spec = &component.spec;
        let title = esc(&spec.title);
        let root = spec
            .root
            .as_deref()
            .map(|root| format!(r#"<code class="sg-comp-root">.{}</code>"#, esc(root)))
            .unwrap_or_default();

        let mut facts = String::new();
        for (label, values) in [
            ("variants", &spec.variants),
            ("sizes", &spec.sizes),
            ("states", &spec.states),
        ] {
            if !values.is_empty() {
                let _ = write!(
                    facts,
                    "<dt>{label}</dt><dd>{}</dd>",
                    esc(&values.join(", "))
                );
            }
        }
        let recipe = format!("loom component {} --system {slug}", spec.name);
        for (label, value) in [
            ("app code", spec.code.as_deref()),
            ("import", spec.import.as_deref()),
            ("source", spec.source.as_deref()),
            ("recipe", Some(recipe.as_str())),
        ] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                let value = esc(value);
                let _ = write!(
                    facts,
                    r#"<dt>{label}</dt><dd><button class="sg-copy sg-copy-value" type="button" data-copy="{value}" title="Copy {label}">{value}</button></dd>"#
                );
            }
        }
        let mut notes = String::new();
        if !spec.notes.is_empty() {
            notes.push_str(r#"<ul class="sg-comp-notes">"#);
            for note in &spec.notes {
                let _ = write!(notes, "<li>{}</li>", esc(note));
            }
            notes.push_str("</ul>");
        }

        let _ = writeln!(
            html,
            r#"<article class="sg-comp" id="component-{name}" tabindex="-1"><div class="sg-comp-head"><h3 class="sg-comp-title">{title}</h3>{root}</div>
<div class="sg-frame">{preview}
{specimen}
</div></div>
<details class="sg-comp-details"><summary aria-label="Guidance and code for {title}">Guidance and code</summary>
<p class="sg-comp-summary">{summary}</p>{notes}
<dl class="sg-comp-facts">{facts}</dl></details></article>"#,
            name = esc(&spec.name),
            specimen = component.html.trim(),
            summary = esc(&spec.summary),
        );
    }
    html
}

/// Recipe CSS plus the optional specimen canvas (a token, never a literal).
pub(super) fn recipes_css(set: &ComponentSet) -> String {
    // The document root is outside @scope, so recipe aliases go on the box that
    // has the theme. It sits inside the scope for `.dark .button` to match.
    let mut bundle = set.bundle_css();
    for span in lex_css(&bundle).root_selectors.iter().rev() {
        bundle.replace_range(span.start..span.end, ".sg-specimen");
    }
    let mut css = format!(
        "@scope (.sg-frame) {{\n{}\n}}\n",
        sanitize_style_payload(&bundle)
    );
    if let Some(canvas) = set
        .manifest
        .canvas
        .as_deref()
        .filter(|c| is_safe_var_name(c))
    {
        let _ = writeln!(css, ".sg-specimen {{ background: var({canvas}); }}");
    }
    css
}

/// What each theme changes, repeated on the example boxes. The system's own
/// selectors may only match the page root or follow the reader's OS.
pub(super) fn preview_tokens_css(tokens_css: &str) -> String {
    let page = parse_page_tokens(tokens_css);
    let (light, dark) = (page.light_map(), page.dark_map());
    let mut themed: BTreeSet<&str> = dark.keys().map(String::as_str).collect();
    if themed.is_empty() {
        return String::new();
    }
    // An alias is resolved where it is declared. Repeat the ones that lead to
    // a themed token, or they would keep the page's value.
    loop {
        let known = themed.len();
        for (name, value) in &light {
            if var_names(value).any(|read| themed.contains(read)) {
                themed.insert(name);
            }
        }
        if themed.len() == known {
            break;
        }
    }
    let mut css = String::new();
    for theme in ["light", "dark"] {
        let _ = writeln!(
            css,
            ".sg-specimen[data-theme=\"{theme}\"], .sg-preview[data-theme=\"{theme}\"] {{"
        );
        for name in themed.iter().filter(|name| is_safe_var_name(name)) {
            let own = dark.get(*name).filter(|_| theme == "dark");
            let value = own.or_else(|| light.get(*name));
            let value = value.map_or("initial", String::as_str);
            let _ = writeln!(css, "  {name}: {value};");
        }
        css.push_str("}\n");
    }
    sanitize_style_payload(&css)
}

/// The custom properties a value reads.
fn var_names(value: &str) -> impl Iterator<Item = &str> {
    let calls = value.split("var(").skip(1);
    calls.filter_map(|call| {
        call.trim_start()
            .split(|c: char| c == ',' || c == ')' || c.is_whitespace())
            .next()
    })
}
