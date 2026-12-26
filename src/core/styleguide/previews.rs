//! The guide's Components section: recipe previews with their own theme, or
//! labeled examples drawn from the tokens when a system ships no recipes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{esc, is_safe_var_name, sanitize_style_payload};
use crate::core::components::ComponentSet;
use crate::core::css_lexer::lex_css;
use crate::core::tokens::TokenDocument;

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
        r#"<div class="sg-themes" role="radiogroup" aria-label="Preview theme"><span aria-hidden="true">Preview theme</span>
<label><input type="radio" name="sg-preview-theme" value="light" checked>Light</label>
<label><input type="radio" name="sg-preview-theme" value="dark">{dark}</label></div>"#
    )
}

/// Generic parts for a system without recipes.
pub(super) fn render_examples(doc: &TokenDocument) -> String {
    let dark = if doc.has_dark() {
        ""
    } else {
        " The system has no dark theme, so the dark preview uses Loom's viewer colors."
    };
    format!(
        r#"<span class="sg-section-note">Illustrative examples · this system has no component recipes</span>
<p class="sg-comp-summary">Loom drew these from the system's tokens to show them working together. They are not components you can import.{dark}</p>
<div class="sg-preview">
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
pub(super) fn render_recipes(set: &ComponentSet, slug: &str) -> String {
    let mut html = String::new();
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
<div class="sg-specimen">
{specimen}
</div>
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
    // The document root is outside @scope. Put recipe aliases on each specimen instead.
    let mut bundle = set.bundle_css();
    for span in lex_css(&bundle).root_selectors.iter().rev() {
        bundle.replace_range(span.start..span.end, ":scope");
    }
    let mut css = format!(
        "@scope (.sg-specimen) {{\n{}\n}}\n",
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

/// A dark theme declared with `prefers-color-scheme` follows the reader's OS,
/// so no attribute can select it. Repeat what it changes, for both themes,
/// under the attribute the guide sets.
pub(super) fn os_theme_css(doc: &TokenDocument, tokens_css: &str) -> String {
    if !doc.has_dark()
        || !tokens_css
            .to_ascii_lowercase()
            .contains("prefers-color-scheme")
    {
        return String::new();
    }
    let changed: BTreeSet<&str> = doc.dark.iter().map(|token| token.name.as_str()).collect();
    let mut css = String::new();
    for (theme, tokens) in [("light", &doc.light), ("dark", &doc.dark)] {
        let _ = writeln!(css, ":root[data-theme=\"{theme}\"] {{");
        for token in tokens {
            if changed.contains(token.name.as_str()) && is_safe_var_name(&token.name) {
                let _ = writeln!(css, "  {}: {};", token.name, token.value);
            }
        }
        css.push_str("}\n");
    }
    sanitize_style_payload(&css)
}
