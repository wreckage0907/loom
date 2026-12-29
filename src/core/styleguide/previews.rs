//! The guide's Components section: recipe previews with their own theme, or
//! labeled examples drawn from the tokens when a system ships no recipes.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{esc, is_safe_var_name, sanitize_style_payload, Themes};
use crate::core::components::{ComponentSet, Level};
use crate::core::css_lexer::lex_css;
use crate::core::tokens::{walk_tokens_css, TokenDocument, TokenStep, TokenTheme};

/// The preview theme control. It offers the themes the system defines, or says
/// that there is only one. Token examples may also use Loom's own dark colors,
/// under a label that cannot be mistaken for a system theme.
pub(super) fn render_theme_picker(doc: &TokenDocument, has_recipes: bool) -> String {
    let only = |label: &str, missing: &str| {
        format!(
            r#"<p class="sg-themes"><strong>{label} only</strong> This system defines no {missing} theme.</p>"#
        )
    };
    let themes = Themes::of(doc);
    let dark = match (themes.light, themes.dark) {
        (false, _) => return only("Dark", "light"),
        (true, true) => "Dark",
        (true, false) if has_recipes => return only("Light", "dark"),
        (true, false) => "Dark <small>Loom preview</small>",
    };
    format!(
        r#"<form class="sg-themes" autocomplete="off"><div role="radiogroup" aria-label="Preview theme"><span aria-hidden="true">Preview theme</span>
<label><input type="radio" name="sg-preview-theme" value="light" checked>Light</label>
<label><input type="radio" name="sg-preview-theme" value="dark">{dark}</label></div></form>"#
    )
}

/// An example box carries its own theme, so the rest of the guide never
/// changes with it and a dark-only system is dark in print and without scripts.
pub(super) fn open_box(class: &str, dark: bool) -> String {
    let (dark, theme) = if dark {
        (" dark", "dark")
    } else {
        ("", "light")
    };
    format!(r#"<div class="sg-frame"><div class="{class} sg-box{dark}" data-theme="{theme}">"#)
}

/// Generic parts for a system without recipes.
pub(super) fn render_examples(doc: &TokenDocument) -> String {
    let dark = if Themes::of(doc).dark {
        ""
    } else {
        " The system has no dark theme, so the dark preview uses Loom's viewer colors."
    };
    let preview = open_box("sg-preview", !Themes::of(doc).light);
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
</div></div>"#
    )
}

/// The system's own component recipes: an index, then one row per recipe with
/// its name, its frozen specimen and everything needed to reuse it. Specimen
/// HTML is the system's own file, inserted as-is (it is the thing being shown).
pub(super) fn render_recipes(set: &ComponentSet, doc: &TokenDocument, slug: &str) -> String {
    let mut html = String::new();
    let preview = open_box("sg-specimen", !Themes::of(doc).light);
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

        // Beside its name, a page would be too narrow for its desktop layout.
        let (class, tag) = match spec.level {
            Level::Page => (
                "sg-comp sg-comp-page",
                "<span class=\"sg-meta\">Page</span>",
            ),
            Level::Component => ("sg-comp", ""),
        };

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
            r#"<article class="{class}" id="component-{name}" tabindex="-1"><div class="sg-comp-head"><h3 class="sg-comp-title">{title}</h3>{tag}{root}</div>
{preview}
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
        bundle.replace_range(span.start..span.end, ".sg-box");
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

/// Token rules inside one at-rule, or at the top of the sheet.
#[derive(Default)]
struct Group {
    prelude: String,
    /// The theme this at-rule asks the reader's OS for.
    os: Option<&'static str>,
    rules: String,
    /// The rules for a dark theme that has its own selector.
    named_dark: String,
}

impl Group {
    fn new(prelude: &str, parent: Option<&'static str>) -> Self {
        let scheme = static_regex!(r"(?i)\(\s*prefers-color-scheme\s*:\s*(dark|light)\s*\)");
        let negated = static_regex!(r"(?i)\bnot\b").is_match(prelude);
        let asked = scheme.captures(prelude).filter(|_| !negated);
        let os = asked.map(|asked| {
            if asked[1].eq_ignore_ascii_case("dark") {
                "dark"
            } else {
                "light"
            }
        });
        // The box's theme decides instead, so this condition always holds.
        let prelude = match os {
            Some(_) => scheme.replace_all(prelude, "(min-width: 0)").into_owned(),
            None => prelude.to_owned(),
        };
        Self {
            prelude,
            os: os.or(parent),
            ..Self::default()
        }
    }

    fn close_into(self, parent: &mut Self) {
        let conditional = static_regex!(r"(?i)^@(?:media|supports|layer|container)\b");
        if !conditional.is_match(&self.prelude) {
            return;
        }
        for (rules, outer) in [
            (self.rules, &mut parent.rules),
            (self.named_dark, &mut parent.named_dark),
        ] {
            if !rules.is_empty() {
                let _ = write!(outer, "{} {{\n{rules}}}\n", self.prelude);
            }
        }
    }
}

/// The system's token rules again, with an example box in place of the page.
/// The browser then applies the preview theme with the same conditions, order
/// and precedence as in an app. Names that depend on a theme are cleared
/// first, so the page's own theme does not reach the box. The guide declares
/// `sg-reset` before the system's CSS, which makes it the lowest layer.
pub(super) fn preview_tokens_css(tokens_css: &str) -> String {
    let mut themed = BTreeSet::new();
    let mut os_dark = false;
    let mut groups = vec![Group::default()];
    walk_tokens_css(tokens_css, &mut |step| match step {
        TokenStep::Enter(prelude) => {
            let group = Group::new(prelude, groups.last().and_then(|group| group.os));
            os_dark |= group.os == Some("dark");
            groups.push(group);
        }
        TokenStep::Leave => {
            if let (Some(group), Some(parent)) = (groups.pop(), groups.last_mut()) {
                group.close_into(parent);
            }
        }
        TokenStep::Rule(selector, tokens) => {
            let Some(group) = groups.last_mut() else {
                return;
            };
            let boxed = box_selector(selector, group.os);
            // A rule for one part of the page still follows the reader's OS.
            if group.os.is_some() && boxed == selector {
                return;
            }
            let mut rule = String::new();
            let names_theme = static_regex!(r"(?i)\.(?:dark|light)\b|\[data-theme");
            let depends = group.os.is_some() || names_theme.is_match(selector);
            for token in tokens.iter().filter(|token| is_safe_var_name(&token.name)) {
                let _ = writeln!(rule, "  {}: {};", token.name, token.value);
                if depends {
                    themed.insert(token.name.clone());
                }
            }
            if rule.is_empty() {
                return;
            }
            let rule = format!("{boxed} {{\n{rule}}}\n");
            group.rules.push_str(&rule);
            let dark = tokens.iter().any(|token| token.theme == TokenTheme::Dark);
            if dark && group.os.is_none() {
                group.named_dark.push_str(&rule);
            }
        }
    });
    if themed.is_empty() {
        return String::new();
    }
    let sheet = groups.pop().unwrap_or_default();
    let mut css = String::from("@layer sg-reset {\n@scope (.sg-frame) {\n.sg-box {\n");
    for name in themed {
        let _ = writeln!(css, "  {name}: initial;");
    }
    let _ = write!(css, "}}\n}}\n}}\n@scope (.sg-frame) {{\n{}", sheet.rules);
    // In an app only one of them applies: a dark theme that is chosen by name
    // replaces the one for the OS, so it has to come last.
    if os_dark {
        css.push_str(&sheet.named_dark);
    }
    css.push_str("}\n");
    sanitize_style_payload(&css)
}

/// Point the parts of a selector that mean the page at the example box, which
/// stands for both `html` and `body`. On a page, a token set on `body` always
/// covers one from the root, so the box gives it the weight of an ID.
fn box_selector(selector: &str, os: Option<&str>) -> String {
    let within = static_regex!(r"(?i)([^\s,()>][^,()>]*?)(?:\s*>\s*|\s+)body\b([^\s,>+~]*)");
    let page = static_regex!(r"(?i)(^|[\s,(>+~])(html|body)\b|:root\b");
    let theme = os.map_or_else(String::new, |theme| {
        format!(":where([data-theme=\"{theme}\"])")
    });
    let selector = within.replace_all(selector, "body$2:is($1)");
    let boxed = page.replace_all(&selector, |part: &regex::Captures<'_>| {
        let before = part.get(1).map_or("", |before| before.as_str());
        let stand_in = match part.get(2) {
            None => ".sg-box",
            Some(element) if element.as_str().eq_ignore_ascii_case("html") => "div:where(.sg-box)",
            Some(_) => ":is(.sg-box, #sg-body)",
        };
        format!("{before}{stand_in}{theme}")
    });
    boxed.into_owned()
}

#[cfg(test)]
mod tests {
    use super::box_selector;

    #[test]
    fn page_selectors_point_at_the_box() {
        for (selector, boxed) in [
            (":root", ".sg-box"),
            (":ROOT.dark", ".sg-box.dark"),
            (".dark .card", ".dark .card"),
            (".body, .html-note", ".body, .html-note"),
            ("html, body", "div:where(.sg-box), :is(.sg-box, #sg-body)"),
            (
                "html body.dark",
                ":is(.sg-box, #sg-body).dark:is(div:where(.sg-box))",
            ),
            (
                ".x, .dark body .y",
                ".x, :is(.sg-box, #sg-body):is(.dark) .y",
            ),
            (":not(:root)", ":not(.sg-box)"),
        ] {
            assert_eq!(box_selector(selector, None), boxed);
        }
        assert_eq!(
            box_selector(":root:not(.light), html", Some("dark")),
            ".sg-box:where([data-theme=\"dark\"]):not(.light), div:where(.sg-box):where([data-theme=\"dark\"])"
        );
    }
}
