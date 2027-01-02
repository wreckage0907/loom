//! Property tests for the pure core.
//!
//! Every block runs with a fixed seed and no failure persistence, so the same
//! cases run on every machine and a failure reproduces exactly. Inputs are
//! built from CSS and HTML fragments, so the lexer sees nesting, comments and
//! quotes instead of mostly random ASCII.

// Test helpers fail loudly by design; the no-panic lints guard shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use loom::config::{CheckMode, MergedRule, RuleLayer, RulePolarity};
use loom::core::artifact::{
    artifact_id, page_title, parse_artifact_id, render_doc, validate_sidecar, Kind, Sidecar,
};
use loom::core::components::{
    validate_manifest, Component, ComponentManifest, ComponentSet, ComponentSpec, Level,
};
use loom::core::conformance::{check_artifact, check_artifact_strict, order_by_line, CheckOptions};
use loom::core::css_lexer::{lex_css, lex_html};
use loom::core::design_md::{self, DesignDoc};
use loom::core::diff::{diff_three_way, diff_two_way, keep_targets};
use loom::core::fuzzy::rank;
use loom::core::names::{check_artifact_name, check_slug, is_safe_segment};
use loom::core::normalize::{
    extract_colors, extract_lengths, format_px, normalize_px, parse_color_string, parse_hex, Rgba,
};
use loom::core::styleguide::{render_style_guide, StyleGuideInput};
use loom::core::token_index::{compact, TokenIndex};
use loom::core::tokens::{parse_tokens_css, rename_token_in_css, token_name};
use loom::harvest::parse_eval_output;
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};
use regex::Regex;

fn config() -> Config {
    Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(0x100e),
        failure_persistence: None,
        ..Config::default()
    }
}

const FRAGMENTS: &[&str] = &[
    "{",
    "}",
    ":",
    ";",
    "/*",
    "*/",
    "\"",
    "'",
    "\\",
    "(",
    ")",
    ",",
    " ",
    "\n",
    "é",
    "--a",
    "--b-2",
    "var(--a)",
    "var(--a, #fff)",
    "#fff",
    "#0c0c0c",
    "#12345",
    "rgb(1, 2, 3)",
    "rgba(0,0,0,.5)",
    "hsl(200 50% 50%)",
    "12px",
    "1.5rem",
    "-0px",
    "0",
    "color",
    "padding",
    ":root",
    "@media (prefers-color-scheme: dark)",
    "@media (max-width: 613px) {",
    "@media (min-width: 300px) {",
    "@container sidebar (min-width: 30em) {",
    "\u{feff}@media (max-width: 613px) {",
    "<style>",
    "</style>",
    "<div style=\"",
    "\">",
    "<!--",
    "-->",
    "<script>",
    "</script>",
    "<script>el.style.color = '#f00'</script>",
    "<script>el.style.setProperty('--x', '#123456')</script>",
    "<script>el.style.cssText = 'color:#f00;padding:13px'</script>",
    "<script>el.setAttribute('style', 'margin:7px')</script>",
    "<script>el.style.padding += \"13px\"",
    "<script>// el.style.color = '#f00'",
    "<script>/* el.style.padding = '13px' */",
    "<script>const re = /el.style.color = '#f00'/;</script>",
    "<script>const re = /don't/; el.style.color = '#f00';</script>",
    "<script>el.style.color = '#f00' + x</script>",
    "<script type=\"application/json\">el.style.color = '#f00'</script>",
    "<script>el.style.color = /* n */ '#f00'</script>",
    "<script>const s = `unterminated",
    "<p>",
    "gap",
    "red",
    "!important",
];

fn css_like() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(FRAGMENTS), 0..60).prop_map(|parts| parts.concat())
}

/// The names a brace pattern stands for, worked out as a shell does.
fn expand(pattern: &str) -> Vec<String> {
    let Some((before, rest)) = pattern.split_once('{') else {
        return vec![pattern.to_owned()];
    };
    let (choices, after) = rest.split_once('}').expect("a closed brace");
    assert!(!choices.contains('\\'), "a shell reads `\\,` as one choice");
    let tails = expand(after);
    choices
        .split(',')
        .flat_map(|choice| {
            tails
                .iter()
                .map(move |tail| format!("{before}{choice}{tail}"))
        })
        .collect()
}

fn assert_span(input: &str, start: usize, end: usize) -> Result<(), TestCaseError> {
    prop_assert!(
        start <= end && end <= input.len(),
        "span {start}..{end} out of {}",
        input.len()
    );
    prop_assert!(input.is_char_boundary(start) && input.is_char_boundary(end));
    Ok(())
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn palette_has_one_row_per_name_in_either_theme(
        roles in prop::collection::btree_map("[a-z]{1,8}", 1u8..=3, 1..12)
    ) {
        let mut light = String::new();
        let mut dark = String::new();
        for (name, themes) in &roles {
            if themes & 1 != 0 {
                light.push_str(&format!("--ink-{name}: #123;"));
            }
            if themes & 2 != 0 {
                dark.insert_str(0, &format!("--ink-{name}: #abc;"));
            }
        }
        let css = format!(":root {{{light}}} .dark {{{dark}}}");
        let doc = parse_tokens_css(&css);
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: &css, token_doc: &doc, check_pass: None, do_rules: &[], dont_rules: &[],
            font_weights: &[], components: None,
        });
        prop_assert_eq!(html.matches(r#"<tr id="color"#).count(), roles.len());
        for (name, themes) in roles {
            let id = format!(r#"id="color--ink-{name}""#);
            let row = html.split_once(&id).unwrap().1.split_once("</tr>").unwrap().0;
            prop_assert_eq!(row.contains("background-color: #123"), themes & 1 != 0);
            prop_assert_eq!(row.contains("background-color: #abc"), themes & 2 != 0);
            prop_assert_eq!(row.contains("Inherited"), themes == 1 && doc.has_dark());
            prop_assert_eq!(row.contains("Dark only"), themes == 2);
            prop_assert_eq!(row.contains("Override"), themes == 3);
        }
    }

    #[test]
    fn palette_aliases_paint_the_target_or_its_fallback(
        role in "(accent|surface|text|zone)",
        defined in any::<bool>(),
        depth in 0usize..4,
        length in 1u16..999,
    ) {
        let mut color = "var(--target, #abc)".to_owned();
        let mut size = format!("var(--gone, {length}px)");
        for _ in 0..depth {
            color = format!("var(--gone, {color})");
            size = format!("var(--gone, {size})");
        }
        let target = if defined { "--target: #123;" } else { "" };
        let css = format!(":root {{{target} --{role}: {color}; --{role}-size: {size};}}");
        let doc = parse_tokens_css(&css);
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: &css, token_doc: &doc, check_pass: None, do_rules: &[], dont_rules: &[],
            font_weights: &[], components: None,
        });
        let id = format!(r#"id="color--{role}""#);
        let row = html.split_once(&id).unwrap().1.split_once("</tr>").unwrap().0;
        prop_assert_eq!(row.contains("background-color: #123"), defined);
        prop_assert_eq!(row.contains("background-color: #abc"), !defined);
        let size_row = format!(r#"id="color--{role}-size""#);
        prop_assert!(!html.contains(&size_row));
    }

    #[test]
    fn previews_repeat_every_token_rule_in_order_without_the_page_root(
        rules in prop::collection::vec((0usize..7, "--[a-z]{1,6}", "#[0-9a-f]{6}"), 1..8),
    ) {
        let selectors = [
            ":root", "html.dark", ".dark body", "body[data-theme=\"light\"]",
            ":root:not(.dark)", ".card, :root.dark", "[data-theme=\"dark\"] .card",
        ];
        let css: String = rules
            .iter()
            .map(|(i, name, value)| format!("{} {{ {name}: {value}; }}\n", selectors[*i]))
            .collect::<String>() + ".dark { --last: #000000; }";
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: &css, token_doc: &parse_tokens_css(&css), check_pass: None,
            do_rules: &[], dont_rules: &[], font_weights: &[], components: None,
        });
        let start = html.find("@scope (.sg-frame) {\n.").expect("rules");
        let reset_end = html.find("}\n}\n}\n").expect("reset");
        let end = html.find("/* ---- loom style-guide chrome").expect("chrome");
        let copy = &html[start.max(reset_end)..end];
        let expected: Vec<String> = rules
            .iter()
            .map(|(_, name, value)| format!("{name}: {value};"))
            .collect();
        let found: Vec<&str> = copy
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("--") && *line != "--last: #000000;")
            .collect();
        prop_assert_eq!(found, expected);
        for page in [":root", "html", " body", "\nbody"] {
            prop_assert!(!copy.contains(page), "{}", copy);
        }
    }

    #[test]
    fn recipe_rows_keep_specimens_and_escape_the_manifest(
        names in prop::collection::btree_set("[a-z][a-z0-9-]{0,8}", 1..5),
        text in "[ -~]{0,30}",
        level in prop_oneof![Just(Level::Component), Just(Level::Page)],
    ) {
        let hostile = format!("{text}</details></article><b id=\"component-x\">");
        let components: Vec<Component> = names
            .iter()
            .map(|name| Component {
                spec: ComponentSpec {
                    name: name.clone(),
                    level,
                    title: hostile.clone(),
                    summary: hostile.clone(),
                    source: Some(hostile.clone()),
                    import: Some(hostile.clone()),
                    code: Some(hostile.clone()),
                    root: Some(hostile.clone()),
                    variants: vec![hostile.clone()],
                    sizes: vec![hostile.clone()],
                    states: vec![hostile.clone()],
                    notes: vec![hostile.clone()],
                },
                css: String::new(),
                html: format!("<i class=\"specimen-{name}\">{name}</i>"),
            })
            .collect();
        let set = ComponentSet {
            manifest: ComponentManifest {
                version: 1, prefix: None, canvas: None, source: None,
                components: components.iter().map(|c| c.spec.clone()).collect(),
            },
            components,
        };
        let css = ":root { --ink: #123; }";
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: css, token_doc: &parse_tokens_css(css), check_pass: None,
            do_rules: &[], dont_rules: &[], font_weights: &[], components: Some(&set),
        });
        prop_assert!(!html.contains("<b id="));
        prop_assert_eq!(html.matches("</details>").count(), names.len());
        prop_assert_eq!(html.matches("</article>").count(), names.len());
        for name in &names {
            prop_assert_eq!(html.matches(&format!(" id=\"component-{name}\"")).count(), 1);
            prop_assert_eq!(html.matches(&format!("class=\"specimen-{name}\"")).count(), 1);
        }
    }

    #[test]
    fn every_recipe_is_a_page_or_a_component_and_keeps_its_level(
        recipes in prop::collection::btree_map("[a-z][a-z0-9-]{0,8}", any::<bool>(), 0..8),
    ) {
        let specs: Vec<ComponentSpec> = recipes
            .iter()
            .map(|(name, page)| ComponentSpec {
                name: name.clone(),
                level: if *page { Level::Page } else { Level::Component },
                title: "Title".into(),
                summary: "Summary.".into(),
                ..Default::default()
            })
            .collect();
        let manifest = ComponentManifest {
            version: 1, prefix: None, canvas: None, source: None, components: specs,
        };
        let yaml = serde_yaml_ng::to_string(&manifest).unwrap();
        prop_assert_eq!(yaml.matches("level: page").count(), recipes.values().filter(|p| **p).count());
        prop_assert!(!yaml.contains("level: component"));
        let manifest: ComponentManifest = serde_yaml_ng::from_str(&yaml).unwrap();
        let components = manifest.components.iter().map(|spec| Component {
            spec: spec.clone(), css: String::new(), html: String::new(),
        }).collect();
        let set = ComponentSet { manifest, components };
        for (level, page) in [(Level::Page, true), (Level::Component, false)] {
            let listed: Vec<&str> = set.at(level).map(|c| c.spec.name.as_str()).collect();
            let expected: Vec<&str> =
                recipes.iter().filter(|(_, p)| **p == page).map(|(name, _)| name.as_str()).collect();
            prop_assert_eq!(listed, expected);
        }
    }

    #[test]
    fn guide_metadata_cannot_create_destinations(text in ".{0,60}", motion in any::<bool>()) {
        let css = if motion { ":root { --duration-fast: 140ms; }" } else { ":root {}" };
        let doc = parse_tokens_css(css);
        let hostile = format!("{text}\"><a href=\"#fake\" id=\"fake\">");
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: &hostile, description: Some(&hostile), provenance: &hostile,
            tokens_css: css, token_doc: &doc, check_pass: None, do_rules: &[], dont_rules: &[],
            font_weights: &[], components: None,
        });
        prop_assert_eq!(html.matches("href=\"#").count(), 3 + usize::from(motion));
        prop_assert_eq!(html.contains("href=\"#motion\""), motion);
        prop_assert_eq!(html.contains("id=\"elevation\""), motion);
        for link in html.split("href=\"#").skip(1) {
            let id = link.split_once('"').unwrap().0;
            let target = format!(" id=\"{id}\"");
            prop_assert_eq!(html.matches(&target).count(), 1);
        }
    }

    /// Every link in the guide has one target, no two elements share an ID, and
    /// every section in the sidebar has something to show.
    #[test]
    fn guide_destinations_are_unique_and_present(
        tokens in prop::collection::vec((0usize..16, "[A-Za-z0-9é]{0,4}", 0usize..14, any::<bool>()), 0..24),
    ) {
        let prefixes = [
            "space", "gap", "radius", "shadow", "elevation", "screen", "bp", "font", "type",
            "text", "font-size", "line-height", "font-weight", "duration", "ease", "color",
        ];
        let values = [
            "4px", "1.5rem", "768px", "0", "5vw", "400", "none", "Inter, serif", "#123",
            "0 1px 2px #000", "120ms", "var(--space-a)", "var(--gone)", "calc(var(--gap) * 2)",
        ];
        let (mut light, mut dark) = (String::new(), String::new());
        for (prefix, name, value, in_dark) in &tokens {
            let sheet = if *in_dark { &mut dark } else { &mut light };
            sheet.push_str(&format!("--{}-{name}: {};", prefixes[*prefix], values[*value]));
        }
        let css = format!(":root {{{light}}} .dark {{{dark}}}");
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: &css, token_doc: &parse_tokens_css(&css), check_pass: None,
            do_rules: &[], dont_rules: &[], font_weights: &[], components: None,
        });
        let body = html.split_once("<body>").unwrap().1;
        let ids: Vec<&str> = body
            .split(" id=\"")
            .skip(1)
            .map(|rest| rest.split_once('"').unwrap().0)
            .collect();
        let unique: std::collections::BTreeSet<&&str> = ids.iter().collect();
        prop_assert_eq!(unique.len(), ids.len(), "{:?}", ids);
        let mut last = 0;
        for link in body.split("<a href=\"#").skip(1) {
            let id = link.split_once('"').unwrap().0;
            let at = body.find(&format!("<section class=\"sg-section\" id=\"{id}\""));
            if let Some(at) = at {
                prop_assert!(at > last || id == "rules");
                last = at;
                let section = body[at..].split_once("</section>").unwrap().0;
                let own = ["overview", "components", "rules"].contains(&id);
                prop_assert!(own || section.contains(" id=\"token--") || section.contains(" id=\"color--"));
            }
            prop_assert!(ids.contains(&id), "{}", id);
        }
    }

    /// The guide and the checker agree on which names are breakpoints, and the
    /// same length under a spacing name stays in Spacing.
    #[test]
    fn name_patterns_stand_for_exactly_the_names_given(
        names in prop::collection::btree_set(r"--[ab12\\-]{1,7}|--(ink|bg)-(red|blue)-[1-4](-x)?", 0..40)
    ) {
        let given: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut stood_for: Vec<String> = compact(&given).iter().flat_map(|p| expand(p)).collect();
        stood_for.sort();
        prop_assert_eq!(stood_for, given);
    }

    #[test]
    fn the_index_reaches_every_token_and_value(
        rules in prop::collection::vec(
            (
                prop::sample::select(&[
                    ":root", ":root, .x", ".dark", "[data-theme='light']", ".theme-ocean",
                    "@media (prefers-color-scheme: dark) { :root", "@media (min-width: 9px) { :root",
                ][..]),
                prop::collection::vec(
                    (
                        "--(ink|bg|space|font|mint|odd)-[1-3]",
                        prop::sample::select(&["#fff", "#000", "4px", "Inter", "var(--ink-1)", "var(--bg-9)"][..]),
                    ),
                    1..5,
                ),
            ),
            0..8,
        )
    ) {
        let mut css = String::new();
        for (selector, tokens) in &rules {
            css.push_str(selector);
            css.push('{');
            for (name, value) in tokens {
                css.push_str(&format!("{name}: {value};"));
            }
            css.push('}');
            if selector.starts_with('@') {
                css.push('}');
            }
        }
        let doc = parse_tokens_css(&css);
        let declared: BTreeSet<&str> = doc.all_tokens().map(|t| t.name.as_str()).collect();
        let index = TokenIndex::new(&css);
        let full = index.context_tokens(None);
        let [light, dark] = index.themes();
        prop_assert_eq!(&full["lightMap"], &serde_json::json!(light));
        prop_assert_eq!(&full["darkMap"], &serde_json::json!(dark));
        let groups = index.groups();
        let ids: BTreeSet<&str> = groups.iter().map(|group| group.id.as_str()).collect();
        prop_assert_eq!(ids.len(), groups.len(), "an id names one group");
        let named: Vec<&str> = groups.iter().flat_map(|group| group.names.clone()).collect();
        prop_assert_eq!(named.len(), declared.len(), "a token is in one group");
        prop_assert_eq!(named.into_iter().collect::<BTreeSet<_>>(), declared);
        for group in &groups {
            let values = index.values(group);
            let scoped = values.scoped.iter().flat_map(|scoped| &scoped.values);
            let reached: BTreeSet<&str> = values
                .light
                .iter()
                .chain(&values.dark)
                .chain(scoped)
                .map(|(name, _)| *name)
                .collect();
            prop_assert_eq!(reached, group.names.iter().copied().collect());
            for (name, dark) in &values.dark {
                prop_assert!(!values.light.contains(&(name, dark)), "{} is repeated", name);
            }
        }
    }

    #[test]
    fn breakpoints_are_named_not_guessed_from_their_length(
        widths in prop::collection::btree_set(320u32..2000, 1..6),
        prefix in prop::sample::select(&["screen", "breakpoint", "bp"][..]),
        rem in any::<bool>(),
    ) {
        let mut css = String::from(":root {");
        for (i, width) in widths.iter().rev().enumerate() {
            let value = if rem { format!("{}rem", f64::from(*width) / 16.0) } else { format!("{width}px") };
            css.push_str(&format!("--{prefix}-{i}: {value}; --space-{i}: {width}px;"));
        }
        css.push('}');
        let html = render_style_guide(&StyleGuideInput {
            slug: "demo", name: "Demo", description: None, provenance: "",
            tokens_css: &css, token_doc: &parse_tokens_css(&css), check_pass: None,
            do_rules: &[], dont_rules: &[], font_weights: &[], components: None,
        });
        let section = |id: &str| -> Vec<String> {
            let (_, rest) = html.split_once(&format!("<section class=\"sg-section\" id=\"{id}\"")).unwrap();
            let body = rest.split_once("</section>").unwrap().0;
            body.split(" id=\"token").skip(1).map(|t| t.split_once('"').unwrap().0.to_owned()).collect()
        };
        let narrowest_first = |prefix: &str| -> Vec<String> {
            (0..widths.len()).rev().map(|i| format!("--{prefix}-{i}")).collect()
        };
        prop_assert_eq!(section("breakpoints"), narrowest_first(prefix));
        prop_assert_eq!(section("spacing"), narrowest_first("space"));

        let width = widths.first().unwrap();
        let page = format!("<style>@media (min-width: {}px) {{ a {{ color: red }} }}</style>", width + 1);
        let report = check_artifact_strict(&page, &css);
        let fix = &report.violations.iter().find(|v| v.prop == "@media").unwrap().fix;
        prop_assert!(fix.contains(&format!("--{prefix}-")) && !fix.contains("--space-"), "{}", fix);
    }

    /// Harvest JSON comes back the same however many times a browser tool
    /// string-encoded it, so `--from-harvest -` takes console output as is.
    #[test]
    fn harvest_json_survives_string_encoding(
        url in ".{0,40}",
        color in ".{0,20}",
        count in 0u32..10_000,
        layers in 0usize..=3,
    ) {
        let value = serde_json::json!({
            "meta": { "url": url },
            "colors": [[color, count]],
        });
        let mut encoded = value.to_string();
        for _ in 0..layers {
            encoded = serde_json::to_string(&encoded).unwrap();
        }
        let decoded = parse_eval_output(&encoded).unwrap();
        let reparsed: serde_json::Value = serde_json::from_str(&decoded).unwrap();
        prop_assert_eq!(reparsed, value);
    }

    #[test]
    fn slug_matches_reference_regex(s in "[a-z0-9./\\\\A-Z_ -]{0,70}") {
        let reference = Regex::new("^[a-z0-9-]{1,64}$").unwrap();
        prop_assert_eq!(check_slug(s.as_bytes()).is_ok(), reference.is_match(&s));
    }

    #[test]
    fn artifact_name_matches_reference_regex(s in "[a-zA-Z0-9./\\\\_ é-]{0,130}") {
        let reference = Regex::new("^[A-Za-z0-9_-]{1,128}$").unwrap();
        prop_assert_eq!(check_artifact_name(s.as_bytes()).is_ok(), reference.is_match(&s));
    }

    #[test]
    fn accepted_names_are_safe_segments(bytes in prop::collection::vec(any::<u8>(), 0..140)) {
        if check_slug(&bytes).is_ok() || check_artifact_name(&bytes).is_ok() {
            prop_assert!(is_safe_segment(&bytes));
        }
    }

    #[test]
    fn hex_round_trips(r: u8, g: u8, b: u8) {
        let color = Rgba::new(r, g, b, 1.0);
        prop_assert_eq!(parse_hex(&color.hex_of()), Some(color));
        prop_assert_eq!(parse_color_string(&color.css_string()), Some(color));
    }

    #[test]
    fn normalize_px_is_idempotent_and_finite(px in prop::num::f64::ANY) {
        let once = normalize_px(px);
        prop_assert!(once.is_finite());
        prop_assert_eq!(normalize_px(once).to_bits(), once.to_bits());
        let text = format_px(px);
        prop_assert!(text.ends_with("px") && !text.starts_with("-0px"));
    }

    #[test]
    fn color_and_length_parsers_are_total(input in css_like()) {
        let _ = parse_color_string(&input);
        let _ = extract_colors(&input, true);
        let _ = extract_lengths(&input, 16.0);
    }

    #[test]
    fn css_lexer_spans_stay_in_bounds(input in css_like()) {
        let lexed = lex_css(&input);
        let mut previous_end = 0;
        for span in &lexed.root_selectors {
            assert_span(&input, span.start, span.end)?;
            prop_assert!(span.start >= previous_end);
            prop_assert!(input[span.start..span.end].eq_ignore_ascii_case(":root"));
            previous_end = span.end;
        }
        for decl in &lexed.declarations {
            assert_span(&input, decl.byte_start, decl.byte_end)?;
        }
        for comment in &lexed.standalone_comments {
            assert_span(&input, comment.byte_start, comment.byte_end)?;
        }
        for condition in &lexed.conditions {
            assert_span(&input, condition.byte_start, condition.byte_end)?;
            prop_assert!(condition.line >= 1);
        }
    }

    #[test]
    fn html_lexer_is_total(input in css_like()) {
        let lexed = lex_html(&input);
        let document_lines = input.bytes().filter(|byte| *byte == b'\n').count() + 1;
        for decl in &lexed.declarations {
            assert_span(&input, decl.byte_start, decl.byte_end)?;
            prop_assert!(decl.line >= 1 && decl.line <= document_lines);
        }
        for region in &lexed.css_regions {
            prop_assert!(region.byte_start <= input.len());
        }
        for condition in &lexed.conditions {
            assert_span(&input, condition.byte_start, condition.byte_end)?;
            prop_assert!(condition.line >= 1);
        }
    }

    #[test]
    fn rename_to_itself_is_identity(css in css_like()) {
        prop_assert_eq!(rename_token_in_css(&css, "--a", "--a").0, css);
    }

    #[test]
    fn rename_is_reversible(css in css_like()) {
        let (renamed, count) = rename_token_in_css(&css, "--a", "--zz-new");
        let (restored, back) = rename_token_in_css(&renamed, "--zz-new", "--a");
        prop_assert_eq!(count, back);
        prop_assert_eq!(restored, css);
    }

    #[test]
    fn an_accepted_token_name_reads_back_from_css_and_yaml(
        input in prop_oneof!["-{0,3}[a-zA-Z0-9_ :;\"'#-]{0,12}", any::<String>()],
    ) {
        if let Some(name) = token_name(&input) {
            let doc = parse_tokens_css(&format!(":root {{ {name}: 1px; }}"));
            let names: Vec<&str> = doc.all_tokens().map(|token| token.name.as_str()).collect();
            prop_assert_eq!(names, [name.as_str()]);

            let yaml = format!("version: 1\ncanvas: {name}\ncomponents: []\n");
            let manifest: ComponentManifest = serde_yaml_ng::from_str(&yaml).unwrap();
            prop_assert_eq!(manifest.canvas.as_deref(), Some(name.as_str()));
            prop_assert!(validate_manifest(&manifest).is_empty());
        }
    }

    #[test]
    fn token_parser_is_total(css in css_like()) {
        let doc = parse_tokens_css(&css);
        prop_assert_eq!(doc.count(), doc.all_tokens().count());
    }

    #[test]
    fn check_is_deterministic(artifact in css_like(), tokens in css_like()) {
        let first = serde_json::to_string(&check_artifact_strict(&artifact, &tokens)).unwrap();
        let second = serde_json::to_string(&check_artifact_strict(&artifact, &tokens)).unwrap();
        prop_assert_eq!(first, second);
    }

    #[test]
    fn violations_are_reported_in_source_order(artifact in css_like(), tokens in css_like()) {
        let report = check_artifact_strict(&artifact, &tokens);
        for pair in report.violations.windows(2) {
            prop_assert!(
                pair[0].line <= pair[1].line,
                "violation lines are not ascending: {:?}",
                report.violations
            );
        }

        let original = report.violations.clone();
        let mut ordered = original.clone();
        ordered.reverse();
        order_by_line(&mut ordered);
        for violation in &original {
            let before = original.iter().filter(|other| *other == violation).count();
            let after = ordered.iter().filter(|other| *other == violation).count();
            prop_assert_eq!(before, after);
        }
        prop_assert!(ordered.windows(2).all(|pair| pair[0].line <= pair[1].line));
    }

    #[test]
    fn length_fix_only_names_tokens_the_system_defines(
        defs in prop::collection::vec(
            (prop::sample::select(&["space", "sp", "size", "radius", "rounded", "type", "stroke", "mystery"][..]), 0u8..6, 0u32..64),
            0..10,
        ),
        bad in 65u32..200,
        prop_name in prop::sample::select(&["gap", "padding", "border-radius", "font-size", "border-width"][..]),
    ) {
        let mut tokens = String::from(":root{");
        let mut names = Vec::new();
        for (prefix, n, px) in &defs {
            let name = format!("--{prefix}-{n}");
            tokens.push_str(&format!("{name}:{px}px;"));
            names.push(name);
        }
        tokens.push('}');
        let html = format!("<style>.a{{{prop_name}:{bad}px}}</style>");
        let report = check_artifact_strict(&html, &tokens);
        for violation in &report.violations {
            let mut rest = violation.fix.as_str();
            while let Some(at) = rest.find("var(") {
                rest = &rest[at + 4..];
                let end = rest.find(')').unwrap_or(rest.len());
                prop_assert!(names.iter().any(|n| n == &rest[..end]), "{} not in {:?}", &rest[..end], names);
            }
        }
    }

    #[test]
    fn media_condition_matches_the_screen_token(n in 100u32..2000) {
        let tokens = format!(":root{{--screen:{n}px}}");

        let on_scale = format!("<style>@media (min-width: {n}px) {{ .a {{ display: block }} }}</style>");
        let report = check_artifact_strict(&on_scale, &tokens);
        prop_assert!(
            report.ok,
            "{n}px should match --screen: {n}px: {:?}",
            report.violations
        );

        let off_scale = format!(
            "<style>@media (min-width: {}px) {{ .a {{ display: block }} }}</style>",
            n + 1
        );
        let report = check_artifact_strict(&off_scale, &tokens);
        prop_assert!(
            report
                .violations
                .iter()
                .any(|violation| violation.prop == "@media"),
            "{}px is not a token and must be gated: {:?}",
            n + 1,
            report.violations
        );
    }

    #[test]
    fn lenient_mode_never_gates_media_conditions(n in 100u32..2000) {
        let html = format!("<style>@media (max-width: {n}px) {{ .a {{ display: block }} }}</style>");
        let report = check_artifact(
            &html,
            ":root{--screen:640px}",
            &CheckOptions {
                mode: CheckMode::Lenient,
                ..CheckOptions::default()
            },
        );
        prop_assert!(
            report.violations.iter().all(|violation| violation.prop != "@media"),
            "lenient mode must not gate a media condition: {:?}",
            report.violations
        );
    }

    #[test]
    fn artifact_ids_round_trip(kind in prop::sample::select(&Kind::STORED[..]), name in "[A-Za-z0-9_-]{1,40}") {
        let id = artifact_id(kind, &name);
        prop_assert_eq!(parse_artifact_id(&id), Some((kind, name.as_str())));
    }

    #[test]
    fn parsed_artifact_ids_are_safe(text in "[a-z./_-]{0,30}") {
        if let Some((kind, name)) = parse_artifact_id(&text) {
            prop_assert!(kind.is_stored());
            prop_assert!(is_safe_segment(name.as_bytes()));
        }
    }

    #[test]
    fn sidecars_round_trip_through_yaml(
        kind in prop::sample::select(&Kind::STORED[..]),
        title in "[A-Za-z0-9 :#'\"-]{1,60}",
        label in "[a-z]{1,20}",
        project in prop::option::of("/[a-z]{1,10}(/[a-z]{1,10}){0,3}"),
        system in prop::option::of("[a-z0-9-]{1,20}"),
    ) {
        prop_assume!(!title.trim().is_empty());
        let sidecar = Sidecar {
            title,
            kind,
            label: (kind == Kind::Other).then_some(label),
            project,
            system,
            created: "2026-12-07T10:00:00Z".to_string(),
        };
        prop_assert_eq!(validate_sidecar(&sidecar, kind), Ok(()));
        let yaml = serde_yaml_ng::to_string(&sidecar).unwrap();
        let back: Sidecar = serde_yaml_ng::from_str(&yaml).unwrap();
        prop_assert_eq!(back, sidecar);
    }

    #[test]
    fn doc_title_is_escaped_and_recoverable(title in "[A-Za-z0-9 <>&\"']{1,40}", markdown in css_like()) {
        let html = render_doc(&title, &markdown);
        prop_assert!(html.starts_with("<!doctype html>"));
        let head = &html[..html.find("</title>").unwrap()];
        let shown = &head[head.find("<title>").unwrap() + "<title>".len()..];
        prop_assert!(!shown.contains('<') && !shown.contains('>'));
        if title.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') && !title.trim().is_empty() {
            let normalized = title.split_whitespace().collect::<Vec<_>>().join(" ");
            prop_assert_eq!(page_title(&html), Some(normalized));
        }
    }

    #[test]
    fn fuzzy_results_contain_every_word_in_order(
        query in "[a-z]{1,4}( [a-z]{1,3})?",
        haystacks in prop::collection::vec("[a-zA-Z -]{0,30}", 0..20),
    ) {
        let ranked = rank(&query, &haystacks);
        for (index, _) in &ranked {
            let hay = haystacks[*index].to_lowercase();
            for word in query.split_whitespace() {
                let mut rest = hay.chars();
                prop_assert!(word.chars().all(|ch| rest.any(|h| h == ch)), "{word:?} in {hay:?}");
            }
        }
        for pair in ranked.windows(2) {
            prop_assert!(pair[0].1 > pair[1].1 || (pair[0].1 == pair[1].1 && pair[0].0 < pair[1].0));
        }
        prop_assert_eq!(rank(&query, &haystacks), ranked);
    }

    #[test]
    fn fuzzy_always_finds_the_query_itself(query in "[a-z]{1,10}", others in prop::collection::vec("[a-z]{0,10}", 0..10)) {
        let mut haystacks = others;
        haystacks.push(query.clone());
        let last = haystacks.len() - 1;
        prop_assert!(rank(&query, &haystacks).iter().any(|(index, _)| *index == last));
        prop_assert_eq!(rank("", &haystacks).len(), haystacks.len());
    }
}

/// Keys that YAML, CSS or loom could read as something else.
fn design_key() -> impl Strategy<Value = String> {
    let odd = [
        "1",
        "2xl",
        "1.5",
        "DEFAULT",
        "on",
        "null",
        "light",
        "dark",
        "text",
        "size",
        "family",
        "line-height",
        "shadow",
        "surface.card",
        "a_b",
        "a b",
        "x--y",
        "--",
        "é",
    ];
    prop_oneof![
        prop::sample::select(odd.to_vec()).prop_map(str::to_string),
        "[a-c][a-c1-3-]{0,3}",
    ]
}

/// A section of a DESIGN.md with these values, or references to itself.
fn design_section(
    section: &'static str,
    values: &'static [&'static str],
) -> impl Strategy<Value = Vec<(String, String)>> {
    let value = prop_oneof![
        4 => prop::sample::select(values).prop_map(str::to_string),
        1 => design_key().prop_map(move |key| format!("{{{section}.{key}}}")),
    ];
    prop::collection::vec((design_key(), value), 0..6)
}

/// A DESIGN.md with some of everything that loom reads.
fn design_file() -> impl Strategy<Value = String> {
    const COLORS: &[&str] = &["#0a0", "white", "rgb(1 2 3 / 50%)", "transparent", "12px"];
    const LENGTHS: &[&str] = &["0", "4px", "-0.50rem", "8px 12px", "12", "50%"];
    const TYPE: &[(&str, &str)] = &[
        ("fontFamily", "Public Sans, 'A, B', serif"),
        ("fontSize", "1.50rem"),
        ("fontWeight", "700"),
        ("lineHeight", "1.5"),
        ("lineHeight", "24px"),
        ("letterSpacing", "-0.02em"),
        ("fontFeature", "ss01, \"tnum\" on"),
        ("textTransform", "uppercase"),
    ];
    let typography = (design_key(), prop::sample::select(TYPE))
        .prop_map(|(key, (prop, value))| (key, prop.to_string(), value.to_string()));
    let rule = (
        any::<bool>(),
        "[A-Za-z*`#>!-]{1,3} [a-z `*_.:#-]{0,20}( \\{colors\\.a\\}| --color-a)?",
    );
    (
        prop::option::of("[A-Za-z0-9 :#&'\"-]{1,20}"),
        prop::option::of("[A-Za-z0-9 :#&*`<>'\"-]{1,40}"),
        prop::array::uniform3(design_section("colors", COLORS)),
        design_section("rounded", LENGTHS),
        design_section("spacing", LENGTHS),
        prop::collection::vec(typography, 0..8),
        prop::collection::vec(rule, 0..5),
    )
        .prop_map(
            |(name, description, [plain, light, dark], rounded, spacing, typography, rules)| {
                let map = |pairs: Vec<(String, String)>| -> serde_yaml_ng::Mapping {
                    let pairs = pairs.into_iter();
                    pairs
                        .map(|(key, value)| (key.into(), value.into()))
                        .collect()
                };
                let mut colors = map(plain);
                for (theme, values) in [("light", light), ("dark", dark)] {
                    if !values.is_empty() {
                        colors.insert(theme.into(), map(values).into());
                    }
                }
                let mut fonts: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
                for (key, prop, value) in typography {
                    fonts.entry(key).or_default().push((prop, value));
                }
                let fonts: serde_yaml_ng::Mapping = fonts
                    .into_iter()
                    .map(|(key, props)| (key.into(), map(props).into()))
                    .collect();
                let mut front = serde_yaml_ng::Mapping::new();
                front.insert("ok".into(), "ignored".into());
                for (key, text) in [("name", name), ("description", description)] {
                    front.extend(text.map(|text| (key.into(), text.into())));
                }
                front.insert("colors".into(), colors.into());
                front.insert("typography".into(), fonts.into());
                front.insert("rounded".into(), map(rounded).into());
                front.insert("spacing".into(), map(spacing).into());
                let mut text = format!("---\n{}---\n", serde_yaml_ng::to_string(&front).unwrap());
                text.push_str("\n## Do's and Don'ts\n");
                for (heading, side) in [("Do", true), ("Don't", false)] {
                    text.push_str(&format!("\n### {heading}\n\n"));
                    for (_, rule) in rules.iter().filter(|(yes, _)| *yes == side) {
                        text.push_str(&format!("- {rule}\n"));
                    }
                }
                text
            },
        )
}

fn export_design(doc: &DesignDoc) -> design_md::Written {
    let rules: Vec<MergedRule> = doc
        .rules
        .iter()
        .map(|(polarity, text)| MergedRule {
            id: "rule".to_string(),
            text: text.clone(),
            enforce: None,
            polarity: *polarity,
            source_layer: RuleLayer::System,
        })
        .collect();
    design_md::write(&design_md::Source {
        name: doc.name.as_deref().unwrap_or("Acme"),
        description: doc.description.as_deref(),
        tokens_css: &doc.tokens_css,
        rules: &rules.iter().collect::<Vec<_>>(),
        recipes: &[],
    })
}

/// The value of every token in the light and in the dark theme, after `var()`.
fn values_by_theme(tokens_css: &str) -> [BTreeMap<String, String>; 2] {
    let doc = parse_tokens_css(tokens_css);
    let mut dark = doc.light_map();
    dark.extend(doc.dark_map());
    [doc.light_map(), dark].map(|theme| {
        let value = |name: &String| {
            let mut value = &theme[name];
            while let Some(target) = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
                value = &theme[target];
            }
            value.clone()
        };
        theme
            .keys()
            .map(|name| (name.clone(), value(name)))
            .collect()
    })
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn a_design_file_survives_import_and_export(text in design_file()) {
        let Ok(first) = design_md::read(&text) else {
            return Ok(());
        };
        let written = export_design(&first);
        prop_assert_eq!(&written.notes, &[], "everything that was read can be written");
        let second = design_md::read(&written.markdown).unwrap();
        prop_assert_eq!(&second.notes, &[], "{}", written.markdown);
        prop_assert_eq!(values_by_theme(&second.tokens_css), values_by_theme(&first.tokens_css));
        // A rule may name `{colors.a}` in a file with no such color. Another key,
        // such as `a-`, can get that name, and then the rule points to it.
        let by_side = |doc: &DesignDoc| {
            let rules = doc.rules.iter();
            let (dos, donts): (Vec<_>, Vec<_>) = rules
                .map(|(side, text)| (*side, text.replace("{colors.a}", "--color-a")))
                .partition(|(side, _)| *side == RulePolarity::Do);
            [dos, donts]
        };
        prop_assert_eq!(by_side(&second), by_side(&first));
        prop_assert_eq!(&second.description, &first.description);
        prop_assert_eq!(second.name.as_deref(), first.name.as_deref().or(Some("Acme")));
        prop_assert_eq!(export_design(&second).markdown, written.markdown);
    }

    #[test]
    fn a_merge_breaks_no_reference_and_makes_nothing_up(
        old in design_file(),
        new in design_file(),
        deleted in prop::collection::vec(any::<prop::sample::Index>(), 0..4),
        pointed in prop::collection::vec((any::<prop::sample::Index>(), any::<prop::sample::Index>()), 0..3),
        has_baseline in any::<bool>(),
        turned in any::<bool>(),
    ) {
        let (Ok(old), Ok(new)) = (design_md::read(&old), design_md::read(&new)) else {
            return Ok(());
        };
        let themes = |doc: &DesignDoc| TokenIndex::new(&doc.tokens_css).themes();
        let (before, fresh) = (themes(&old), themes(&new));
        // Somebody points tokens, one of them their own, at others and deletes some.
        let mut current = before.clone();
        let names: Vec<String> = before.iter().flat_map(|theme| theme.keys().cloned()).collect();
        for (at, (from, to)) in pointed.iter().enumerate() {
            let from = if at == 0 { "--mine" } else { from.get(&names) };
            current[0].insert(from.to_string(), format!("var({})", to.get(&names)));
        }
        for index in deleted {
            let name = index.get(&names);
            current.iter_mut().for_each(|theme| drop(theme.remove(name)));
        }

        // They can also have turned a reference of the new file around.
        for (name, value) in fresh[0].iter().filter(|_| turned) {
            let target = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')'));
            let literal = current[0].get(name).is_some_and(|value| !value.contains("var("));
            if let Some(target) = target.filter(|_| literal) {
                current[0].insert(target.to_string(), format!("var({name})"));
            }
        }

        type Themes = [BTreeMap<String, String>; 2];
        let merge = |base: Option<&Themes>, current: &Themes| {
            let compare = |at: usize| match base {
                Some(base) => diff_three_way(&base[at], &current[at], &fresh[at]),
                None => diff_two_way(&current[at], &fresh[at]),
            };
            let (mut light, mut dark) = (compare(0), compare(1));
            let reports = [&mut light, &mut dark];
            let circles = keep_targets(reports, current.each_ref(), fresh.each_ref());
            (light, dark, circles)
        };
        let (light, dark, circles) = merge(has_baseline.then_some(&before), &current);
        let merged = [light.merged, dark.merged];

        // The value of a name in a theme, or `None` for a gap or a circle.
        let resolve = |[light, dark]: &Themes, is_dark: bool, name: &str| {
            let get = |name: &str| dark.get(name).filter(|_| is_dark).or(light.get(name));
            let mut value = get(name)?;
            for _ in 0..=light.len() + dark.len() {
                match value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
                    Some(target) => value = get(target)?,
                    None => return Some(value.clone()),
                }
            }
            None
        };
        let broken = |themes: &Themes| -> Vec<String> {
            let light = themes[0].keys().filter(|name| resolve(themes, false, name).is_none());
            let dark = themes.iter().flat_map(BTreeMap::keys);
            let dark = dark.filter(|name| resolve(themes, true, name).is_none());
            light.chain(dark).cloned().collect()
        };
        for (at, theme) in merged.iter().enumerate() {
            for (name, value) in theme {
                prop_assert!(
                    [&current, &fresh].iter().any(|side| side[at].get(name) == Some(value)),
                    "{name}: {value} is from neither side"
                );
            }
        }
        // With nothing broken by hand, only a reported circle has no value.
        if broken(&current).is_empty() {
            let broken = broken(&merged);
            prop_assert_eq!(broken.is_empty(), circles.is_empty(), "{:?} in {:?}", broken, merged);
        }

        // The same file has no news the second time.
        let (light, dark, _) = merge(Some(&fresh), &merged);
        for report in [&light, &dark] {
            prop_assert!(report.added.is_empty() && report.removed.is_empty(), "{report:?}");
            prop_assert!(report.changed.is_empty() && report.renamed.is_empty(), "{report:?}");
        }
        prop_assert_eq!([light.merged, dark.merged], merged);
    }

    #[test]
    fn no_value_in_a_design_file_leaves_its_declaration(
        text in css_like(),
        end in "[;{}<>/*\"'\\\\()]{0,3}",
    ) {
        let value = format!("{text}{end}");
        let key: String = value.chars().take(100).collect();
        let fonts = ["fontFamily", "fontSize", "fontWeight", "lineHeight", "fontFeature"];
        let fonts: BTreeMap<_, _> = fonts.into_iter().map(|prop| (prop, &value)).collect();
        let motion = BTreeMap::from([("duration", &value), ("timingFunction", &value)]);
        let front = serde_json::json!({
            "colors": { "a": &value, key: "red", "b": format!("color-mix({value})") },
            "typography": { "a": fonts, "b": { "fontFamily": format!("'{value}'") } },
            "spacing": { "a": &value, "ok": "4px" },
            "rounded": { "a": &value },
            "motion": { "a": motion, "b": { "timingFunction": format!("steps({value})") } },
        });
        let yaml = serde_yaml_ng::to_string(&front).unwrap();
        let doc = design_md::read(&format!("---\n{yaml}---\n")).unwrap();
        let line = Regex::new(
            r"^(?:  --[A-Za-z0-9_-]+: [^;{}]+;(?: /\* structural zero \*/)?|  /\* [a-z]+ \*/|:root \{|\}|)$",
        )
        .unwrap();
        let (_, rules) = doc.tokens_css.split_once("*/\n").unwrap();
        for css in rules.lines() {
            prop_assert!(line.is_match(css), "{css}");
            let value = css.split_once(": ").map_or("", |(_, value)| value);
            let value = value.trim_end_matches("/* structural zero */");
            prop_assert!(!value.contains("/*") && !value.contains('<'), "{css}");
            prop_assert_eq!(value.matches('"').count() % 2, 0, "{}", css);
            prop_assert_eq!(value.matches('(').count(), value.matches(')').count(), "{}", css);
        }
    }

    #[test]
    fn any_tokens_become_a_design_file_that_loom_reads(css in css_like(), more in css_like()) {
        let tokens_css = format!(":root {{ --color-a: red; --x: {more}; {css} }} {more}");
        let written = design_md::write(&design_md::Source {
            name: "Acme",
            description: Some(&more),
            tokens_css: &tokens_css,
            rules: &[],
            recipes: &[],
        });
        match design_md::read(&written.markdown) {
            Ok(doc) => prop_assert_eq!(doc.notes, vec![], "{}", written.markdown),
            Err(rejection) => prop_assert!(
                rejection.message.contains("no design tokens"),
                "{rejection:?}\n{}",
                written.markdown
            ),
        }
    }

    #[test]
    fn reading_a_design_file_never_panics(text in css_like(), front in css_like()) {
        let _ = design_md::read(&format!("---\n{front}\n---\n{text}"));
        let rules = format!("---\ncolors: {{ a: red }}\n---\n## Do's and Don'ts\n{text}");
        let _ = design_md::read(&rules);
    }
}
