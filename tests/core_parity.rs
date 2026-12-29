//! Cross-module parity and self-purity suite for `loom::core`.
//!
//! Every test here is hermetic: fixtures live in `tests/fixtures/`, no
//! environment variables or `$HOME` reads, no network, no clock. The goal is
//! to prove that the pure pipeline is self-consistent:
//!
//! ```text
//! harvest → aggregate → tokens.css/json → style-guide → strict check
//! code    → extract   → tokens.css      → artboard     → strict check
//! tokens  → merge     → style-guide     → strict check
//! ```
//!
//! A failure in the strict gate here means one of the HTML generators emits
//! chrome that its own gap manifest / visible legend does not cover.

// Test helpers fail loudly by design; the no-panic lints guard shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use loom::core::aggregate::{build_tokens, AggregatedTokens, Harvest};
use loom::core::code_extract::{extract_from_files, render_extracted_tokens_css};
use loom::core::components::{Component, ComponentManifest, ComponentSet, ComponentSpec, Level};
use loom::core::conformance::{check_artifact_strict, CheckReport};
use loom::core::gallery::{render_gallery, GalleryCandidate};
use loom::core::normalize::{parse_color_string, Rgba};
use loom::core::styleguide::{render_artboard, render_style_guide, RuleDisplay, StyleGuideInput};
use loom::core::tokens::{
    merge_dark_tokens_css, parse_tokens_css, render_tokens_css, render_tokens_json, TokenDocument,
};

/// Hermetic copy of `test/fixtures/harvest.sample.json` (kept under `tests/` so
/// the Node `test/` directory can be deleted without losing the oracle).
fn harvest_fixture() -> Harvest {
    serde_json::from_str(include_str!("fixtures/harvest.sample.json"))
        .expect("harvest fixture deserializes")
}

/// Hermetic, sanitized copy of the real Penny design system tokens.
fn penny_css() -> &'static str {
    include_str!("fixtures/penny.tokens.css")
}

fn weights_from(agg: &AggregatedTokens) -> Vec<(String, usize)> {
    agg.font_weights
        .iter()
        .filter_map(|entry| {
            entry
                .value
                .trim()
                .parse::<usize>()
                .ok()
                .map(|weight| (entry.value.clone(), weight))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn guide_html<'a>(
    slug: &'a str,
    name: &'a str,
    provenance: &'a str,
    tokens_css: &'a str,
    token_doc: &'a TokenDocument,
    do_rules: &'a [RuleDisplay],
    dont_rules: &'a [RuleDisplay],
    font_weights: &'a [(String, usize)],
) -> String {
    render_style_guide(&StyleGuideInput {
        slug,
        name,
        description: None,
        provenance,
        tokens_css,
        token_doc,
        check_pass: Some(true),
        do_rules,
        dont_rules,
        font_weights,
        components: None,
    })
}

fn violation_summary(report: &CheckReport) -> String {
    if report.violations.is_empty() {
        return "no violations".to_string();
    }
    report
        .violations
        .iter()
        .enumerate()
        .map(|(index, violation)| {
            format!(
                "  {}. [{}] line {} · {}: {} — {}\n     fix: {}",
                index + 1,
                violation.rule,
                violation.line,
                if violation.prop.is_empty() {
                    "<file>"
                } else {
                    &violation.prop
                },
                violation.value,
                violation.message,
                violation.fix
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Strict gate helper with a failure message that names every violation.
fn assert_strict_clean(label: &str, report: &CheckReport) {
    assert!(
        report.ok && report.violations.is_empty(),
        "{label} failed strict conformance ({} violation(s)):\n{}",
        report.violations.len(),
        violation_summary(report)
    );
}

/// The custom-property scope block for one gallery candidate.
fn scope_block<'a>(html: &'a str, slug: &str) -> &'a str {
    let marker = format!("[data-candidate=\"{slug}\"] {{");
    let start = html
        .find(&marker)
        .unwrap_or_else(|| panic!("missing gallery scope for `{slug}`"));
    let rest = &html[start..];
    let end = rest[1..]
        .find("\n[data-")
        .map(|offset| offset + 1)
        .unwrap_or(rest.len());
    &rest[..end]
}

fn midnight_system() -> (String, TokenDocument) {
    let mut light = build_tokens(&Harvest {
        colors: vec![
            ("rgb(12, 14, 20)".into(), 120),
            ("rgb(240, 243, 250)".into(), 90),
            ("rgb(120, 140, 255)".into(), 31),
        ],
        fonts: vec![("Sora, system-ui".into(), 40)],
        font_sizes: vec![("14px".into(), 30), ("18px".into(), 40), ("32px".into(), 8)],
        font_weights: vec![("400".into(), 50), ("700".into(), 20)],
        spacing: vec![("4px".into(), 20), ("12px".into(), 40), ("24px".into(), 20)],
        radii: vec![("10px".into(), 12)],
        shadows: vec![("rgba(0, 0, 0, 0.4) 0px 8px 24px".into(), 9)],
        ..Harvest::default()
    });
    light.meta.url = "https://midnight.example".into();
    light.meta.title = "Midnight".into();
    light.meta.harvested_at = "2026-03-01T00:00:00.000Z".into();

    let mut dark = build_tokens(&Harvest {
        colors: vec![
            ("rgb(4, 6, 12)".into(), 140),
            ("rgb(230, 234, 245)".into(), 80),
            ("rgb(140, 120, 255)".into(), 22),
        ],
        ..Harvest::default()
    });
    dark.meta.url = light.meta.url.clone();
    light.dark = Some(Box::new(dark));

    let css = render_tokens_css(&light);
    let doc = parse_tokens_css(&css);
    (css, doc)
}

#[test]
fn harvest_pipeline_style_guide_is_strict_clean() {
    let harvest = harvest_fixture();
    let agg = build_tokens(&harvest);

    // Aggregate sanity: observed values, not idealized ones.
    assert_eq!(
        agg.accents.first().map(|token| token.value.as_str()),
        Some("#635bff")
    );
    assert_eq!(
        agg.neutrals.first().map(|token| token.value.as_str()),
        Some("#ffffff")
    );
    assert!(agg
        .structural
        .iter()
        .any(|token| token.name == "--space-0" && token.value == "0px"));

    let tokens_css = render_tokens_css(&agg);
    let tokens_json = render_tokens_json(&agg);

    // tokens.css is self-describing and carries the structural zeros.
    assert!(tokens_css.contains(":root {"));
    assert!(tokens_css.contains("--color-accent-1: #635bff; /* 87 uses */"));
    assert!(tokens_css.contains("--space-0: 0px;"));
    assert!(tokens_css.contains("--color-transparent: transparent;"));
    assert!(!tokens_css.contains("[data-theme=\"dark\"]"));

    // tokens.json indexes the same values.
    assert_eq!(
        tokens_json["colors"][0]["name"].as_str(),
        Some("--color-accent-1")
    );
    assert_eq!(tokens_json["colors"][0]["uses"].as_u64(), Some(87));
    assert_eq!(
        tokens_json["structural"][0]["name"].as_str(),
        Some("--space-0")
    );
    assert!(tokens_json["dark"].is_null());

    let doc = parse_tokens_css(&tokens_css);
    assert!(!doc.has_dark());
    assert_eq!(
        doc.light_map().get("--color-accent-1").map(String::as_str),
        Some("#635bff")
    );

    let do_rules = [RuleDisplay {
        id: "observed-scale".into(),
        text: "Use the observed spacing scale; don't invent new steps.".into(),
        enforced: false,
    }];
    let dont_rules = [RuleDisplay {
        id: "no-ad-hoc-hex".into(),
        text: "Don't add ad-hoc hex values outside tokens.css.".into(),
        enforced: true,
    }];
    let weights = weights_from(&agg);

    let html = guide_html(
        "wallet",
        "Wallet — Dashboard",
        "extracted from https://wallet.example.com/dashboard",
        &tokens_css,
        &doc,
        &do_rules,
        &dont_rules,
        &weights,
    );

    // Structure: self-contained, one page, one script (loom's own toggle).
    assert!(html.starts_with("<!doctype html>"));
    assert!(
        html.contains("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">")
    );
    assert!(html.contains("Wallet — Dashboard"));
    assert!(html.contains("sg-theme-toggle"));
    assert!(html.contains("check: PASS"));
    assert!(html.contains("--color-accent-1"));
    assert!(html.contains("#635bff"));
    assert!(html.contains("no-ad-hoc-hex"));
    assert!(html.contains("sg-badge-enforced"));
    assert!(html.contains("sg-badge-guidance"));
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(!html.contains("<link "));
    assert!(!html.contains(" src="));
    assert!(html.trim_end().ends_with("</html>"));

    // The star assertion: the generator's own output passes its own gate.
    let report = check_artifact_strict(&html, &tokens_css);
    assert_strict_clean("harvest style guide", &report);
    assert!(report.stats.declarations_checked > 0);
    assert!(report.stats.colors_checked > 0);
    assert!(report.stats.lengths_checked > 0);
}

#[test]
fn multibyte_prose_does_not_hide_later_legend_values() {
    use loom::core::normalize::{extract_colors, extract_lengths};

    // Rendered style guides carry em-dashes, bullets, and theme glyphs before
    // the visible legend. Those multibyte characters shift byte offsets past
    // char offsets; mixing the two indexes (a latent bug in the original
    // normalizer) inspected the wrong trailing character and silently skipped
    // the legend's colors/lengths, producing phantom `gap-not-in-legend`
    // violations even though the legend listed them.
    let colors = extract_colors("··#faf7f2 #2c2a26", true);
    assert_eq!(colors.len(), 2, "extracted: {colors:?}");
    assert_eq!(colors[0].1.hex_of(), "#faf7f2");
    assert_eq!(colors[1].1.hex_of(), "#2c2a26");

    let lengths = extract_lengths("··12px 48px", 16.0);
    assert_eq!(
        lengths,
        vec![("12px".to_string(), 12.0), ("48px".to_string(), 48.0)]
    );
}

#[test]
fn penny_style_guide_and_artboard_are_strict_clean() {
    let css = penny_css();
    let doc = parse_tokens_css(css);

    assert!(doc.light.len() > 20, "penny fixture should be substantial");
    assert!(!doc.has_dark());
    for name in [
        "--color-text",
        "--color-bg",
        "--color-card",
        "--color-primary",
        "--space-5",
        "--radius-card",
        "--elevation-1dp",
    ] {
        assert!(
            doc.light_map().contains_key(name),
            "penny fixture missing {name}"
        );
    }

    let do_rules = [
        RuleDisplay {
            id: "tabular-figures".into(),
            text: "font-variant-numeric: tabular-nums on all currency amounts.".into(),
            enforced: true,
        },
        RuleDisplay {
            id: "sign-plus-glyph".into(),
            text: "Carry +/- deltas by BOTH color and an explicit glyph.".into(),
            enforced: false,
        },
    ];
    let dont_rules = [RuleDisplay {
        id: "no-status-rainbow".into(),
        text: "Don't invent status badge colors; use --ink-primary + --surface-subtle.".into(),
        enforced: true,
    }];
    let weights = vec![
        ("regular".to_string(), 400usize),
        ("bold".to_string(), 700usize),
    ];

    let html = guide_html(
        "penny",
        "Penny Personal Finance",
        "imported from ~/.design-studio/penny",
        css,
        &doc,
        &do_rules,
        &dont_rules,
        &weights,
    );

    assert!(html.contains("Penny Personal Finance"));
    assert!(html.contains("imported from ~/.design-studio/penny"));
    assert!(html.contains("check: PASS"));
    assert!(html.contains("tabular-figures"));
    assert!(html.contains("sign-plus-glyph"));
    assert!(html.contains("no-status-rainbow"));
    assert!(html.contains("sg-badge-enforced"));
    assert!(html.contains("sg-badge-guidance"));
    assert!(html.contains("--color-primary"));
    assert!(html.contains("--radius-card"));
    assert_eq!(html.matches("<script>").count(), 1);

    let report = check_artifact_strict(&html, css);
    assert_strict_clean("penny style guide", &report);

    // Artboard: hostile title must be escaped, output must stay pure.
    let artboard = render_artboard("Penny <Test>", "penny", css, "");
    assert!(
        artboard.contains("&lt;Test&gt;"),
        "artboard title must be HTML-escaped"
    );
    assert!(
        !artboard.contains("<Test>"),
        "raw <Test> leaked into the artboard"
    );
    assert!(artboard.contains("--color-primary: #a35555;"));
    assert!(artboard.contains("Penny &lt;Test&gt;"));

    let report = check_artifact_strict(&artboard, css);
    assert_strict_clean("penny artboard", &report);
}

/// A guide for two recipes: one with every manifest field and a wide example,
/// one with only the required fields.
fn recipe_guide(css: &str, with_recipes: bool) -> String {
    let button = ComponentSpec {
        name: "button".into(),
        level: Level::Component,
        title: "Button".into(),
        summary: "Use one primary action per view.".into(),
        source: Some("src/Button.vue".into()),
        import: Some("import { Button } from 'demo-ui'".into()),
        code: Some("<Button variant=\"solid\">Save</Button>".into()),
        root: Some("demo-button".into()),
        variants: vec!["solid".into(), "ghost".into()],
        sizes: vec!["sm".into(), "lg".into()],
        states: vec!["hover".into(), "disabled".into()],
        notes: vec!["Never two primaries.".into()],
    };
    let tab_bar = ComponentSpec {
        name: "tab-bar".into(),
        title: "Tabs".into(),
        summary: "Switch between panels.".into(),
        ..Default::default()
    };
    let wide = "<a class=\"demo-tab\" href=\"#\">Quarterly report</a>\n".repeat(40);
    let set = ComponentSet {
        manifest: ComponentManifest {
            version: 1,
            prefix: None,
            canvas: Some("--color-bg".into()),
            source: None,
            components: vec![button.clone(), tab_bar.clone()],
        },
        components: vec![
            Component {
                spec: button,
                css: ".demo-button { background: var(--color-primary); }".into(),
                html: "<button class=\"demo-button\">Save</button>\n<button class=\"demo-button is-hover\">Save</button>".into(),
            },
            Component {
                spec: tab_bar,
                css: ".demo-tab { color: var(--color-text); white-space: nowrap; }".into(),
                html: wide,
            },
        ],
    };
    let doc = parse_tokens_css(css);
    let html = render_style_guide(&StyleGuideInput {
        slug: "demo",
        name: "Demo",
        description: None,
        provenance: "",
        tokens_css: css,
        token_doc: &doc,
        check_pass: None,
        do_rules: &[],
        dont_rules: &[],
        font_weights: &[],
        components: with_recipes.then_some(&set),
    });
    assert_strict_clean("component previews", &check_artifact_strict(&html, css));
    html
}

const LIGHT: &str = ":root { --color-bg: #fff; --color-text: #123; --color-primary: #369; }";
const DARK: &str = "--color-bg: #111; --color-text: #eee;";

/// The Components section's markup.
fn components_section(html: &str) -> &str {
    let (_, rest) = html.split_once("id=\"components\"").expect("section");
    rest.split_once("<section").expect("next section").0
}

#[test]
fn recipe_rows_show_the_specimen_first_and_keep_every_fact() {
    let html = recipe_guide(LIGHT, true);
    let section = components_section(&html);
    assert_eq!(section.matches("<article class=\"sg-comp\"").count(), 2);
    assert!(section.contains("id=\"component-tab-bar\""));
    assert_eq!(section.matches("Quarterly report").count(), 40);
    let row = section
        .split_once("id=\"component-button\"")
        .unwrap()
        .1
        .split_once("</article>")
        .unwrap()
        .0;
    let (visible, details) = row.split_once("<details").expect("details");
    let title = visible.find(">Button</h3>").expect("title");
    assert!(title < visible.find("demo-button is-hover").expect("specimen"));
    assert!(visible.contains(".demo-button</code>"));
    for fact in [
        "Use one primary action per view.",
        "Never two primaries.",
        "solid, ghost",
        "sm, lg",
        "hover, disabled",
    ] {
        assert!(!visible.contains(fact) && details.contains(fact), "{fact}");
    }
    for copied in [
        "import { Button } from &#39;demo-ui&#39;",
        "&lt;Button variant=&quot;solid&quot;&gt;Save&lt;/Button&gt;",
        "src/Button.vue",
        "loom component button --system demo",
    ] {
        assert!(
            details.contains(&format!("data-copy=\"{copied}\"")),
            "{copied}"
        );
    }
}

#[test]
fn preview_themes_are_labeled_by_what_the_system_defines() {
    let both = format!("{LIGHT} [data-theme=\"dark\"] {{ {DARK} }}");
    let dark_only = format!(".dark {{ {DARK} --color-primary: #69c; }}");
    // Spacing shared by every theme is not a light theme.
    let dark_and_shared = format!(":root {{ --space-4: 16px; }} {dark_only}");
    // Neither is a keyword that looks the same in every theme. Loom's extractor
    // writes the first of these for every system.
    let dark_and_keywords = format!(
        ":root {{ --color-transparent: transparent; --color-current: currentColor; }} {dark_only}"
    );
    // A value the Colors table cannot draw is still a light value.
    let bare_channels =
        ":root { --action: 120 100% 50%; } .dark { --action: 0 100% 50%; --color-bg: #111; --color-text: #eee; --color-primary: #69c; }";
    // Naming the dark theme to exclude it declares the light one.
    let not_dark = both.replacen(":root", ":root:not([data-theme=dark])", 1);
    // One value can hold both themes, without a dark rule for tokens.
    let one_value = LIGHT.replace("#fff", "light-dark(#fff, #111)");
    let picker = "role=\"radiogroup\" aria-label=\"Preview theme\"";
    for (css, recipes, choices, label) in [
        (both.as_str(), true, 2, None),
        (both.as_str(), false, 2, None),
        (LIGHT, true, 0, Some("Light only")),
        (LIGHT, false, 2, Some("Loom preview")),
        (dark_only.as_str(), true, 0, Some("Dark only")),
        (dark_only.as_str(), false, 0, Some("Dark only")),
        (dark_and_shared.as_str(), true, 0, Some("Dark only")),
        (dark_and_shared.as_str(), false, 0, Some("Dark only")),
        (dark_and_keywords.as_str(), true, 0, Some("Dark only")),
        (dark_and_keywords.as_str(), false, 0, Some("Dark only")),
        (bare_channels, true, 2, None),
        (not_dark.as_str(), true, 2, None),
        (one_value.as_str(), true, 2, None),
        (one_value.as_str(), false, 2, None),
    ] {
        let html = recipe_guide(css, recipes);
        let section = components_section(&html);
        let case = format!("{css} recipes={recipes}");
        assert_eq!(section.contains(picker), choices > 0, "{case}");
        assert_eq!(
            section.matches("name=\"sg-preview-theme\"").count(),
            choices
        );
        let overview = match (choices, label) {
            (0, Some(label)) => label,
            (_, Some(_)) => "Light only",
            _ => "Light and dark",
        };
        assert!(html.contains(&format!("<dd>{overview}</dd>")), "{case}");
        assert_eq!(
            html.contains("No dark theme"),
            overview == "Light only",
            "{case}"
        );
        for text in ["Light only", "Dark only", "Loom preview"] {
            assert_eq!(
                section.contains(text),
                label == Some(text),
                "{case}: {text}"
            );
        }
    }
}

/// The example that ships with the skill shows the starter system, so it has to
/// change with it.
#[test]
fn the_example_artboard_uses_the_current_starter() {
    let board = include_str!("../skills/loom/examples/tasks-artboard.html");
    let tokens = include_str!("../templates/starter/tokens.css");
    assert_strict_clean("example artboard", &check_artifact_strict(board, tokens));
    assert!(board.contains(tokens), "rebuild the example's tokens");

    let starter = concat!(env!("CARGO_MANIFEST_DIR"), "/templates/starter/components");
    let mut recipes = 0;
    for entry in std::fs::read_dir(starter).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "css") {
            let css = std::fs::read_to_string(&path).unwrap();
            assert!(board.contains(css.trim_end()), "{}", path.display());
            recipes += 1;
        }
    }
    assert_eq!(recipes, 7);
    for frame in ["phone", "phone dark", "desktop"] {
        assert!(
            board.contains(&format!("<div class=\"{frame}\">")),
            "{frame}"
        );
    }
}

#[test]
fn starter_text_is_readable_in_both_themes() {
    let doc = parse_tokens_css(include_str!("../templates/starter/tokens.css"));
    let luminance = |color: Rgba| {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    for (theme, tokens) in [("light", &doc.light), ("dark", &doc.dark)] {
        let color = |name: &str| {
            let name = format!("--color-{name}");
            let token = tokens.iter().find(|token| token.name == name);
            let token = token.unwrap_or_else(|| panic!("no {theme} {name}"));
            luminance(parse_color_string(&token.value).expect("a color"))
        };
        for (text, behind) in [
            ("text", "bg"),
            ("text", "surface"),
            ("muted", "bg"),
            ("muted", "surface"),
            ("primary", "surface"),
            ("primary-text", "primary"),
        ] {
            let (a, b) = (color(text), color(behind));
            let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(contrast >= 4.5, "{theme} {text} on {behind}: {contrast:.2}");
        }
    }
}

#[test]
fn a_page_recipe_gets_the_full_width_and_says_what_it_is() {
    let guide = |level| {
        let spec = ComponentSpec {
            name: "shell".into(),
            level,
            title: "Shell".into(),
            summary: "Start here.".into(),
            ..Default::default()
        };
        let set = ComponentSet {
            manifest: ComponentManifest {
                version: 1,
                prefix: None,
                canvas: None,
                source: None,
                components: vec![spec.clone()],
            },
            components: vec![Component {
                spec,
                css: String::new(),
                html: "<p>Shell</p>".into(),
            }],
        };
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo",
            name: "Demo",
            description: None,
            provenance: "",
            tokens_css: LIGHT,
            token_doc: &parse_tokens_css(LIGHT),
            check_pass: None,
            do_rules: &[],
            dont_rules: &[],
            font_weights: &[],
            components: Some(&set),
        });
        assert_strict_clean("page recipe", &check_artifact_strict(&html, LIGHT));
        components_section(&html).to_string()
    };
    let page = guide(Level::Page);
    assert!(page.contains("<article class=\"sg-comp sg-comp-page\" id=\"component-shell\""));
    assert!(page.contains("<span class=\"sg-meta\">Page</span>"));
    let part = guide(Level::Component);
    assert!(part.contains("<article class=\"sg-comp\" id=\"component-shell\""));
    assert!(!part.contains(">Page<"));
}

#[test]
fn a_tokens_only_system_is_shown_as_examples_not_components() {
    let html = recipe_guide(LIGHT, false);
    let section = components_section(&html);
    assert!(section.contains("Illustrative examples"));
    assert!(section.contains("no component recipes"));
    assert!(!section.contains("sg-comp\"") && !section.contains("loom component"));
}

/// The system's token rules as they are repeated for the example boxes.
fn preview_rules(html: &str) -> &str {
    let (_, rest) = html.split_once("@layer sg-reset {\n").expect("reset");
    rest.split_once("/* ---- loom style-guide chrome")
        .expect("chrome")
        .0
}

#[test]
fn every_way_to_declare_a_dark_theme_reaches_the_previews() {
    for (dark, rule) in [
        (
            "[data-theme=\"dark\"] { DARK }",
            "[data-theme=\"dark\"] {",
        ),
        (
            ":root[data-theme=dark] { DARK }",
            ".sg-box[data-theme=dark] {",
        ),
        (
            "HTML.dark, .other { DARK }",
            "div:where(.sg-box).dark, .other {",
        ),
        ("body.dark { DARK }", ":is(.sg-box, #sg-body).dark {"),
        (
            "@media (prefers-color-scheme: dark) { body { DARK } }",
            ":is(.sg-box, #sg-body):where([data-theme=\"dark\"]) {",
        ),
        (
            ".x, html.dark > body { DARK }",
            ".x, :is(.sg-box, #sg-body):is(div:where(.sg-box).dark) {",
        ),
        (
            ":root:is(.dark, [data-theme=\"dark\"]) { DARK }",
            ".sg-box:is(.dark, [data-theme=\"dark\"]) {",
        ),
        (
            "@media (prefers-color-scheme: dark) { :root { DARK } }",
            "@media (min-width: 0) {\n.sg-box:where([data-theme=\"dark\"]) {",
        ),
        (
            "@media (prefers-color-scheme:dark) and (min-width: 1px) { :root:not(.light) { DARK } }",
            "@media (min-width: 0) and (min-width: 1px) {\n.sg-box:where([data-theme=\"dark\"]):not(.light) {",
        ),
        (
            "@layer base { @supports (color: red) { .dark { DARK } } }",
            "@layer base {\n@supports (color: red) {\n.dark {",
        ),
    ] {
        let css = format!("{LIGHT} {}", dark.replace("DARK", DARK));
        let html = recipe_guide(&css, true);
        let rules = preview_rules(&html);
        assert!(
            rules.contains(&format!("{rule}\n  --color-bg: #111;")),
            "{dark}\n{rules}"
        );
        assert!(rules.contains(".sg-box {\n  --color-bg: #fff;"), "{dark}");
    }
    assert!(!recipe_guide(LIGHT, true).contains("@layer sg-reset {"));
}

#[test]
fn previews_leave_precedence_to_the_browser() {
    let css = format!(
        "{LIGHT} .dark {{ --color-bg: #111; }} @media (min-width: 800px) {{ :root {{ --color-bg: #222; }} }} \
         @supports (display: invented) {{ .dark {{ --color-bg: #333; }} }} :root:not(.dark) {{ --color-bg: #444; }}"
    );
    let html = recipe_guide(&css, true);
    let (_, rules) = preview_rules(&html).split_once("@scope").unwrap();
    let mut rest = rules;
    for rule in [
        ".sg-box {\n  --color-bg: #fff;",
        "\n.dark {\n  --color-bg: #111;",
        "@media (min-width: 800px) {\n.sg-box {\n  --color-bg: #222;",
        "@supports (display: invented) {\n.dark {\n  --color-bg: #333;",
        ".sg-box:not(.dark) {\n  --color-bg: #444;",
    ] {
        rest = rest.split_once(rule).expect(rule).1;
    }
    // A recipe's own `:root` comes later with the same weight, as in an app.
    let recipes = html.rfind("@scope (.sg-frame) {").unwrap();
    assert!(recipes > html.find("/* ---- loom style-guide chrome").unwrap());
}

#[test]
fn the_page_theme_does_not_reach_the_previews() {
    let css = format!(
        "{LIGHT} :root[data-theme=light] {{ --day: #123; }} .dark {{ --night: #eee; }} \
         @media (prefers-color-scheme: dark) {{ :root {{ --os: #111; }} .card {{ --card: #222; }} }}"
    );
    let html = recipe_guide(&css, true);
    let (reset, rules) = preview_rules(&html).split_once("}\n}\n}\n").unwrap();
    for name in ["--day", "--night", "--os"] {
        assert!(reset.contains(&format!("{name}: initial;")), "{name}");
    }
    assert!(!reset.contains("--color-bg"));
    // A rule for one part of the page follows the reader's OS, not the picker.
    assert!(!rules.contains("--card"));
}

#[test]
fn a_named_dark_theme_wins_over_the_one_for_the_os() {
    let named = "[data-theme=\"dark\"] { --color-bg: #222; }";
    let os = "@media (prefers-color-scheme: dark) { :root { --color-bg: #111; } }";
    for css in [
        format!("{LIGHT} {named} {os}"),
        format!("{LIGHT} {os} {named}"),
    ] {
        let html = recipe_guide(&css, true);
        let rules = preview_rules(&html);
        assert!(rules.rfind("#222") > rules.rfind("#111"), "{css}");
    }
}

#[test]
fn a_dark_only_system_is_previewed_dark_with_its_own_tokens() {
    let css = format!(":root {{ --space-4: 16px; }} .dark {{ {DARK} --color-primary: #69c; }}");
    // Dark from the start, so printing and disabled JavaScript show it too.
    let recipes = recipe_guide(&css, true);
    assert_eq!(
        recipes
            .matches("class=\"sg-specimen sg-box dark\" data-theme=\"dark\"")
            .count(),
        2
    );
    let examples = recipe_guide(&css, false);
    assert!(examples.contains("class=\"sg-preview sg-box dark\" data-theme=\"dark\""));
    assert!(components_section(&examples).contains("Dark only"));
    assert!(examples.contains("--pv-primary: var(--color-primary);"));
    assert!(examples.contains("--pv-surface: var(--color-bg);"));
    assert!(examples.contains("--pv-gap: var(--space-4);"));
}

#[test]
fn preview_theme_belongs_to_the_examples_not_the_page() {
    let html = recipe_guide(&format!("{LIGHT} .dark {{ {DARK} }}"), true);
    assert!(html.contains("<html lang=\"en\" data-theme=\"light\">"));
    let section = components_section(&html);
    assert_eq!(
        section
            .matches("class=\"sg-specimen sg-box\" data-theme=\"light\"")
            .count(),
        2
    );
    // `.dark .demo-button` can only match below the scope root.
    assert!(html.contains("@scope (.sg-frame)"));
    assert_eq!(
        section
            .matches("<div class=\"sg-frame\"><div class=\"sg-specimen sg-box\"")
            .count(),
        2
    );
    // Its own form keeps a specimen's radio buttons out of the picker's group.
    let (_, picker) = section.split_once("<form class=\"sg-themes\"").unwrap();
    let (picker, _) = picker.split_once("</form>").unwrap();
    assert_eq!(picker.matches("name=\"sg-preview-theme\"").count(), 2);
}

#[test]
fn recipe_root_aliases_are_scoped_and_still_checked() {
    let css = penny_css();
    let doc = parse_tokens_css(css);
    let spec = ComponentSpec {
        name: "button".into(),
        title: "Button".into(),
        summary: "Save changes.".into(),
        ..Default::default()
    };
    let set = ComponentSet {
        manifest: ComponentManifest {
            version: 1,
            prefix: None,
            canvas: None,
            source: None,
            components: vec![spec.clone()],
        },
        components: vec![Component {
            spec,
            css: ":root { --action: var(--color-primary); } .button { background: var(--action); }"
                .into(),
            html: r#"<button class="button">Save</button>"#.into(),
        }],
    };
    let html = render_style_guide(&StyleGuideInput {
        slug: "penny",
        name: "Penny",
        description: None,
        provenance: "",
        tokens_css: css,
        token_doc: &doc,
        check_pass: None,
        do_rules: &[],
        dont_rules: &[],
        font_weights: &[],
        components: Some(&set),
    });
    assert!(html.contains(".sg-box { --action: var(--color-primary); }"));
    assert_strict_clean("recipe aliases", &check_artifact_strict(&html, css));
    let broken = html.replace("--action: var(--color-primary)", "--action: #123abc");
    assert!(check_artifact_strict(&broken, css)
        .violations
        .iter()
        .any(|v| v.value == "#123abc"));
}

#[test]
fn comparison_tables_are_strict_clean_and_swatches_are_checked() {
    let css = include_str!("fixtures/guide-colors.css");
    let doc = parse_tokens_css(css);
    let html = guide_html("demo", "Demo", "test", css, &doc, &[], &[], &[]);
    assert!(html.contains("<caption>Surface</caption>"));
    assert!(html.contains("Unresolved alias"));
    assert!(html.contains("Unsupported color"));
    assert_strict_clean("color comparison", &check_artifact_strict(&html, css));

    let broken = html.replace("background-color: #001122", "background-color: #123abc");
    assert!(check_artifact_strict(&broken, css)
        .violations
        .iter()
        .any(|v| v.rule == "off-system-color" && v.value == "#123abc"));
}

#[test]
fn merged_light_and_dark_style_guide_is_strict_clean() {
    let light_agg = build_tokens(&harvest_fixture());
    let light_css = render_tokens_css(&light_agg);
    let light_map = light_agg.light_map();

    let dark_agg = build_tokens(&Harvest {
        colors: vec![
            ("rgb(10, 12, 18)".into(), 120),
            ("rgb(240, 242, 255)".into(), 90),
            ("rgb(120, 140, 255)".into(), 30),
        ],
        fonts: vec![("Inter, system-ui".into(), 40)],
        font_sizes: vec![("16px".into(), 50), ("28px".into(), 8)],
        spacing: vec![("8px".into(), 40), ("24px".into(), 20)],
        radii: vec![("12px".into(), 8)],
        ..Harvest::default()
    });

    let merged = merge_dark_tokens_css(&light_css, &dark_agg);

    // Light block is preserved verbatim, dark block appended exactly once.
    assert!(merged.starts_with(light_css.trim_end()));
    assert!(merged.contains("[data-theme=\"dark\"] {"));
    assert_eq!(merged.matches("[data-theme=\"dark\"]").count(), 1);
    assert!(merged.contains("--color-accent-1: #635bff;"));
    assert!(merged.contains("--color-accent-1: #788cff;"));

    let doc = parse_tokens_css(&merged);
    assert!(doc.has_dark());
    let merged_light = doc.light_map();
    for (name, value) in &light_map {
        assert_eq!(
            merged_light.get(name),
            Some(value),
            "light token {name} was clobbered by the dark merge"
        );
    }
    let dark_map = doc.dark_map();
    assert_eq!(
        dark_map.get("--color-accent-1").map(String::as_str),
        Some("#788cff")
    );
    assert_eq!(
        dark_map.get("--color-neutral-0").map(String::as_str),
        Some("#f0f2ff")
    );

    let do_rules = [RuleDisplay {
        id: "verify-contrast".into(),
        text: "Verify both themes meet contrast before shipping.".into(),
        enforced: false,
    }];
    let dont_rules = [RuleDisplay {
        id: "no-light-only-components".into(),
        text: "Don't hard-code light-only colors in shared components.".into(),
        enforced: false,
    }];
    let weights = weights_from(&light_agg);

    let html = guide_html(
        "wallet",
        "Wallet — Dashboard",
        "extracted from https://wallet.example.com/dashboard",
        &merged,
        &doc,
        &do_rules,
        &dont_rules,
        &weights,
    );

    assert!(html.contains("data-theme=\"light\""));
    assert!(html.contains("sg-theme-toggle"));
    assert!(html.contains("Light and dark"));
    assert!(html.contains("[data-theme=\"dark\"]"));
    assert!(html.contains("--color-accent-1: #788cff;"));
    assert!(html.contains("--color-accent-1: #635bff;"));

    let report = check_artifact_strict(&html, &merged);
    assert_strict_clean("merged light/dark style guide", &report);

    // The browser starts on Overview. Invisible colors still belong to the gate.
    let broken = html.replacen(
        r#"id="palette""#,
        r#"id="palette" style="color: #123abc""#,
        1,
    );
    let report = check_artifact_strict(&broken, &merged);
    assert!(report
        .violations
        .iter()
        .any(|v| v.rule == "off-system-color" && v.value == "#123abc"));
}

#[test]
fn scale_sections_are_strict_clean_for_sparse_rich_and_dark_only_systems() {
    for css in [
        ":root { --ink: #222; }",
        ":root { --screen-md: 768px; --space-192: 768px; }",
        include_str!("fixtures/guide-scales.css"),
        "[data-theme=\"dark\"] { --color-bg: #101010; --type-body: 16px; --shadow-1: 0 4px 12px #000; --space-2: 8px; }",
        "@media (prefers-color-scheme: dark) { :root { --shadow-1: 0 4px 12px #000; --space-2: 7px; } } :root { --shadow-1: none; --space-2: 8px; }",
        ":root { --color-bg: #fff; --space-1: 4px; } .dark { --color-bg: #111; --space-night: 6.25rem; }",
        ":root { --size-page: 60rem; --space-1: 4px; --space-page: var(--size-page); --space-2: 8px; }",
    ] {
        let html = guide_html("s", "S", "", css, &parse_tokens_css(css), &[], &[], &[]);
        assert_strict_clean(css, &check_artifact_strict(&html, css));
    }
}

#[test]
fn gallery_scopes_isolate_three_systems_and_stay_strict_clean() {
    let harvest_css = render_tokens_css(&build_tokens(&harvest_fixture()));
    let harvest_doc = parse_tokens_css(&harvest_css);

    let penny = penny_css();
    let penny_doc = parse_tokens_css(penny);

    let (midnight_css, midnight_doc) = midnight_system();

    let candidates = [
        GalleryCandidate {
            slug: "harvest-sample",
            name: "Harvest Sample",
            provenance: "extracted from https://wallet.example.com/dashboard",
            token_doc: &harvest_doc,
            token_count: harvest_doc.count(),
            is_bound: false,
        },
        GalleryCandidate {
            slug: "penny",
            name: "Penny Personal Finance",
            provenance: "imported from ~/.design-studio/penny",
            token_doc: &penny_doc,
            token_count: penny_doc.count(),
            is_bound: true,
        },
        GalleryCandidate {
            slug: "midnight",
            name: "Midnight",
            provenance: "extracted from https://midnight.example",
            token_doc: &midnight_doc,
            token_count: midnight_doc.count(),
            is_bound: false,
        },
    ];

    let html = render_gallery(&candidates);

    // Valid, self-contained HTML.
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.trim_end().ends_with("</html>"));
    assert!(html.contains("<html lang=\"en\" data-theme=\"light\">"));
    assert!(html.contains("<head>"));
    assert!(html.contains("<body>"));
    assert!(
        html.contains("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">")
    );
    assert!(html.contains("gl-grid-3"));
    assert_eq!(html.matches("<script>").count(), 1);
    assert!(!html.contains("<link "));
    assert!(!html.contains(" src="));

    // One isolated scope + one article + one `loom use` hint per candidate.
    for (slug, name) in [
        ("harvest-sample", "Harvest Sample"),
        ("penny", "Penny Personal Finance"),
        ("midnight", "Midnight"),
    ] {
        assert!(
            html.contains(&format!("[data-candidate=\"{slug}\"] {{")),
            "missing scoped CSS for {slug}"
        );
        assert!(
            html.contains(&format!(
                "<article class=\"gl-card\" data-candidate=\"{slug}\">"
            )),
            "missing card for {slug}"
        );
        assert!(html.contains(&format!("loom use {slug}")));
        assert!(html.contains(&format!("data-copy=\"loom use {slug}\"")));
        assert!(html.contains(name));
    }
    assert!(html.contains(">bound</span>"));

    // Values do not bleed between candidate scopes.
    let harvest_block = scope_block(&html, "harvest-sample");
    let penny_block = scope_block(&html, "penny");
    let midnight_block = scope_block(&html, "midnight");

    assert!(harvest_block.contains("--color-accent-1: #635bff"));
    assert!(!harvest_block.contains("#a35555"));
    assert!(penny_block.contains("--color-text: #35333a"));
    assert!(penny_block.contains("--color-primary: #a35555"));
    assert!(!penny_block.contains("#635bff"));
    assert!(midnight_block.contains("--color-accent-1: #788cff"));
    assert!(!midnight_block.contains("#a35555"));
    assert!(!midnight_block.contains("#635bff"));

    // Self-purity: the gallery is gap-declared for every candidate, so it
    // must pass the strict gate against each candidate's own tokens.
    for (label, css) in [
        ("harvest sample", harvest_css.as_str()),
        ("penny", penny),
        ("midnight", midnight_css.as_str()),
    ] {
        let report = check_artifact_strict(&html, css);
        assert_strict_clean(&format!("gallery checked against {label} tokens"), &report);
    }
}

const PREFIX_TOKENS: &str = r#"
:root {
  --ink-primary: #112233;
  --surface-bg: #ffffff;
  --surface-card: #f5f5f5;
  --space-2: 8px;
  --border-hairline: 1px;
}
"#;

#[test]
fn prefix_agnostic_tokens_pass_and_off_system_values_fail_with_fix() {
    // var() artifacts resolve against arbitrary prefixes.
    let var_artifact = r#"<!doctype html>
<html lang="en">
<head><style>
.card {
  color: var(--ink-primary);
  background: var(--surface-bg);
  border: 1px solid var(--surface-card);
  padding: var(--space-2);
}
</style></head>
<body><div class="card">ok</div></body>
</html>"#;
    let report = check_artifact_strict(var_artifact, PREFIX_TOKENS);
    assert_strict_clean("prefix-agnostic var artifact", &report);

    // The pools themselves are prefix-agnostic: literal system values pass
    // even though no `--color-*` pool exists.
    let literal_artifact = r#"<!doctype html>
<html lang="en">
<head><style>
.card {
  color: #112233;
  background: #ffffff;
  border: 1px solid #f5f5f5;
  padding: 8px;
}
</style></head>
<body><div class="card">ok</div></body>
</html>"#;
    let report = check_artifact_strict(literal_artifact, PREFIX_TOKENS);
    assert_strict_clean("prefix-agnostic literal artifact", &report);

    // Off-system hex fails with the exit-1-style report + `fix` hint.
    let bad = r#"<!doctype html>
<html lang="en">
<head><style>.card { color: #999999; }</style></head>
<body><div class="card">x</div></body>
</html>"#;
    let report = check_artifact_strict(bad, PREFIX_TOKENS);
    assert!(!report.ok, "off-system hex must fail the strict gate");
    assert_eq!(report.violations.len(), 1, "{}", violation_summary(&report));
    let violation = &report.violations[0];
    assert_eq!(violation.rule, "off-system-color");
    assert_eq!(violation.prop, "color");
    assert_eq!(violation.value.to_ascii_lowercase(), "#999999");
    assert!(violation.message.contains("OFF-SYSTEM color"));
    assert!(violation.line > 0);
    assert!(!violation.fix.is_empty());
    assert!(
        violation.fix.contains("tokens.css"),
        "fix hint should point at tokens.css: {}",
        violation.fix
    );

    // Off-system lengths fail the same way, using the union pool.
    let report = check_artifact_strict("<style>.card { padding: 13px; }</style>", PREFIX_TOKENS);
    assert!(!report.ok);
    assert_eq!(report.violations.len(), 1, "{}", violation_summary(&report));
    assert_eq!(report.violations[0].rule, "off-system-length");
    assert!(report.violations[0].value.contains("13px"));
    assert!(report.violations[0].fix.contains("tokens.css"));
}

#[test]
fn code_extraction_to_artboard_is_strict_clean() {
    let files = vec![
        (
            "styles/theme.css".to_string(),
            r#":root {
  --color-primary: #112233;
  --color-bg: #f7f7fb;
  --space-4: 16px;
  --radius-lg: 12px;
  --type-body: 16px;
}
[data-theme="dark"] {
  --color-primary: #ccddff;
  --color-bg: #101014;
}"#
            .to_string(),
        ),
        (
            "tailwind.config.ts".to_string(),
            r##"export default {
  theme: {
    extend: {
      colors: {
        brand: { 500: "#3366ff", DEFAULT: "#2244cc" },
        surface: "#ffffff",
      },
      spacing: { 3: "12px", 6: "24px" },
      borderRadius: { lg: "0.75rem" },
      fontSize: { base: ["1rem", { lineHeight: "1.5" }] },
    },
  },
};"##
                .to_string(),
        ),
        (
            "android/Theme.kt".to_string(),
            r#"val Primary = Color(0xFFFF0000)
val Overlay = Color(0x80000000)
val CardShape = RoundedCornerShape(12.dp)
val SpacingSmall = 8.dp
val BodyFont = 15.sp"#
                .to_string(),
        ),
        (
            "flutter/theme.dart".to_string(),
            r#"class AppColors {
  static const Color primary = Color(0xFF00AAFF);
  static final brand = Color(0x80FF0000);
}
const cardRadius = BorderRadius.circular(12);
const padding = EdgeInsets.all(16);
const style = TextStyle(fontSize: 16);"#
                .to_string(),
        ),
    ];

    let result = extract_from_files(&files);
    assert_eq!(result.sources_scanned, 4);
    assert_eq!(
        result.formats_detected,
        vec!["css", "tailwind", "compose", "flutter"]
    );
    assert!(result.tokens.len() >= 12, "{:?}", result.tokens);
    for name in [
        "--color-brand",
        "--space-3",
        "--radius-lg",
        "--font-size-base",
    ] {
        assert!(
            result.tokens.iter().any(|token| token.name == name),
            "extractor missed {name}: {:?}",
            result
                .tokens
                .iter()
                .map(|token| token.name.as_str())
                .collect::<Vec<_>>()
        );
    }

    let tokens_css = render_extracted_tokens_css(&result, "codebase:sample");
    assert!(tokens_css.contains("--color-transparent: transparent;"));
    assert!(tokens_css.contains("--space-0: 0px;"));
    assert!(tokens_css.contains("[data-theme=\"dark\"] {"));
    assert!(tokens_css.contains("--color-primary: #112233;"));

    let doc = parse_tokens_css(&tokens_css);
    assert!(doc.has_dark());

    let artboard = render_artboard("Extracted <System>", "extracted", &tokens_css, "");
    assert!(artboard.contains("&lt;System&gt;"));
    assert!(!artboard.contains("<System>"));
    assert!(artboard.contains("--color-brand-500: #3366ff;"));
    assert!(artboard.contains("--color-brand: #2244cc;"));
    assert!(artboard.contains("--space-0: 0px;"));

    let report = check_artifact_strict(&artboard, &tokens_css);
    assert_strict_clean("code-extraction artboard", &report);
}
