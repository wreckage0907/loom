//! The guide's scales: type, spacing, corners, shadows, breakpoints, motion.
//! Every token has one row with its name, raw value and a sample.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::previews::open_box;
use super::scales::{
    is_font_shorthand, is_shadow, is_weight, length, partner, parts, Broken, Entry, Kind, Length,
    View,
};
use super::{esc, is_safe_var_name, weight_label};
use crate::core::normalize::format_px;

const PANGRAM: &str = "The quick brown fox jumps over the lazy dog";

fn of<'e, 'a>(all: &'e [Entry<'a>], kind: Kind) -> Vec<&'e Entry<'a>> {
    all.iter().filter(|entry| entry.kind == kind).collect()
}

/// Order by size. Values only a browser can measure keep their order, last.
fn by_px(a: &Entry<'_>, b: &Entry<'_>) -> Ordering {
    match (a.px(), b.px()) {
        (Some(a), Some(b)) => a.total_cmp(&b),
        (a, b) => b.is_some().cmp(&a.is_some()),
    }
}

/// Whether the browser can draw this value as its kind.
fn drawable(kind: Kind, value: &str) -> bool {
    let number = |v: &str| v.parse::<f64>().is_ok();
    match kind {
        Kind::Family => true,
        Kind::Weight => is_weight(value),
        Kind::Size => length(value).is_some() || is_font_shorthand(value),
        Kind::LineHeight => {
            number(value) || length(value).is_some() || value.eq_ignore_ascii_case("normal")
        }
        Kind::Spacing | Kind::Breakpoint => length(value).is_some(),
        Kind::Radius => parts(value).into_iter().all(|part| length(part).is_some()),
        Kind::Shadow => is_shadow(value),
        Kind::Motion => false,
    }
}

/// What a reader should know about a value that is not plain from its text.
fn remark(kind: Kind, view: &View<'_>) -> String {
    let warning = |text: &str| format!(r#"<span class="sg-warning">{text}</span>"#);
    let value = match view.value {
        Err(Broken::Missing(target)) => {
            return warning(&format!("Unresolved alias: {} is not defined", esc(target)))
        }
        Err(Broken::Loop(target)) => {
            return warning(&format!(
                "Unresolved alias: {} refers back to itself",
                esc(target)
            ))
        }
        Ok(value) => value,
    };
    if kind != Kind::Motion && !drawable(kind, value) {
        return warning(match kind {
            Kind::Spacing => "No bar: not a single length",
            Kind::Breakpoint => "Not a single length, so it has no place in the order",
            _ => "No sample: Loom cannot draw this value",
        });
    }
    if kind != Kind::Motion && !is_safe_var_name(&view.token.name) {
        return warning(
            "No sample: Loom only draws names of up to 120 characters from a-z, A-Z, 0-9, - and _",
        );
    }
    if kind == Kind::Breakpoint {
        return match length(value) {
            Some(Length::Px(px)) if !value.to_ascii_lowercase().ends_with("px") => {
                format!("<span>{} at a 16px root</span>", format_px(px))
            }
            Some(Length::Px(px)) if value != view.token.value => {
                format!("<span>Resolves to {}</span>", format_px(px))
            }
            Some(Length::Live) => {
                "<span>Listed last: its size depends on the browser</span>".into()
            }
            _ => String::new(),
        };
    }
    if value != view.token.value {
        return format!("<span>Resolves to {}</span>", esc(value));
    }
    String::new()
}

/// One token. Each theme it differs in has its value and sample side by side.
/// `facts` adds to a value, and `sample` gets the `var(…)` that draws it and
/// what it resolves to.
fn row(
    entry: &Entry<'_>,
    views: &[View<'_>],
    facts: impl Fn(&View<'_>) -> String,
    sample: impl Fn(&View<'_>, &str, &str) -> String,
) -> String {
    let name = esc(entry.name);
    let mut html = format!(r#"<div class="sg-token" id="token{name}" tabindex="-1">"#);
    for (index, view) in views.iter().enumerate() {
        html.push_str(r#"<div class="sg-view"><div class="sg-token-text">"#);
        if index == 0 {
            let _ = write!(
                html,
                r#"<button class="sg-copy sg-token-name" type="button" data-copy="{name}" title="Copy token name"><code>{name}</code></button>"#
            );
        }
        let label = view
            .label
            .map(|label| format!(r#"<span class="sg-token-theme">{label}</span>"#))
            .unwrap_or_default();
        let raw = esc(&view.token.value);
        let comment = view
            .token
            .comment
            .as_deref()
            .filter(|text| !text.is_empty())
            .filter(|text| index == 0 || views[0].token.comment.as_deref() != Some(text))
            .map(|text| format!(r#"<p class="sg-comment">{}</p>"#, esc(text)))
            .unwrap_or_default();
        let _ = write!(
            html,
            r#"<div class="sg-token-value">{label}<button class="sg-copy sg-copy-value" type="button" data-copy="{raw}" title="Copy raw value">{raw}</button><div class="sg-meta">{}</div></div>{}{comment}</div>"#,
            remark(entry.kind, view),
            facts(view)
        );
        let value = view.value.ok().filter(|value| drawable(entry.kind, value));
        if let Some(value) = value.filter(|_| is_safe_var_name(entry.name)) {
            let drawn = sample(view, &format!("var({})", entry.name), value);
            let _ = match view.dark {
                Some(dark) => write!(html, "{}{drawn}</div></div>", open_box("sg-sample", dark)),
                None => write!(html, r#"<div class="sg-sample">{drawn}</div>"#),
            };
        }
        html.push_str("</div>");
    }
    html.push_str("</div>");
    html
}

fn no_facts(_: &View<'_>) -> String {
    String::new()
}

fn note(text: &str) -> String {
    format!(r#"<span class="sg-section-note">{text}</span>"#)
}

fn list(class: &str, rows: &str) -> String {
    format!(r#"<div class="sg-tokens{class}">{rows}</div>"#)
}

fn group(title: &str, about: &str, rows: &str) -> String {
    if rows.is_empty() {
        return String::new();
    }
    format!(
        r#"<div class="sg-group"><div class="sg-group-head"><h3 class="sg-subtitle">{title}</h3><span class="sg-group-note">{about}</span></div>{}</div>"#,
        list("", rows)
    )
}

/// A number that a token's comment gives for `property`, as in
/// `/* weight 700, line-height 1.5 */`. Lengths are left out: the guide could
/// not use one without inventing an off-system value.
fn noted<'a>(view: &View<'a>, property: &str) -> Option<&'a str> {
    let comment = view.token.comment.as_deref()?;
    let pattern =
        static_regex!(r"(?i)\b(weight|line-height)[:\s]+([0-9]+(?:\.[0-9]+)?)(px|r?em|%)?");
    pattern
        .captures_iter(comment)
        .find(|found| found[1].eq_ignore_ascii_case(property) && found.get(3).is_none())
        .and_then(|found| Some(found.get(2)?.as_str()))
}

fn is_mono(entry: &Entry<'_>) -> bool {
    static_regex!(r"(?i)(?:^|[-_])(?:mono|code)(?:[-_]|$)").is_match(entry.name)
}

const PAIRS: [(Kind, &str, &str); 3] = [
    (Kind::Family, "font-family", "Family"),
    (Kind::Weight, "font-weight", "Weight"),
    (Kind::LineHeight, "line-height", "Line height"),
];

/// The declarations that go with a size in the theme of `view`, and the same
/// thing in words.
fn companions(entry: &Entry<'_>, view: &View<'_>, all: &[Entry<'_>]) -> (String, String) {
    let mut style = String::new();
    let mut facts = String::new();
    for (kind, property, label) in PAIRS {
        let paired = partner(entry.name, kind, all)
            .filter(|other| is_safe_var_name(other.name))
            .and_then(|other| Some((other.name, other.value_beside(view)?)))
            .filter(|(_, value)| drawable(kind, value));
        let from_comment = match kind {
            Kind::Weight => noted(view, "weight").filter(|weight| is_weight(weight)),
            // A bare `24` means pixels, which would be 24 times the size here.
            Kind::LineHeight => noted(view, "line-height")
                .filter(|ratio| ratio.parse::<f64>().is_ok_and(|ratio| ratio <= 4.0)),
            _ => None,
        };
        let shown = if let Some((name, value)) = paired {
            let _ = write!(style, "; {property}: var({name})");
            format!("<code>{}</code> {}", esc(name), esc(value))
        } else if let Some(value) = from_comment {
            let _ = write!(style, "; {property}: {value}");
            value.to_owned()
        } else {
            continue;
        };
        let _ = write!(facts, "<div>{label} {shown}</div>");
    }
    if !facts.is_empty() {
        facts = format!(r#"<div class="sg-token-facts">{facts}</div>"#);
    }
    (style, facts)
}

/// A size at its real size, with the family, weight and line height that the
/// system gives it. It has a row per theme when any of them changes.
fn size_row(entry: &Entry<'_>, all: &[Entry<'_>]) -> String {
    let shorthand = entry.value().is_some_and(is_font_shorthand);
    let themed = PAIRS.iter().any(|(kind, ..)| {
        partner(entry.name, *kind, all)
            .is_some_and(|other| other.views.iter().any(|view| view.label.is_some()))
    });
    let views = if themed && !shorthand {
        entry.in_each_theme()
    } else {
        entry.views.clone()
    };
    let (class, text) = if is_mono(entry) {
        (" sg-mono", "const total = 12480.55;")
    } else {
        ("", PANGRAM)
    };
    row(
        entry,
        &views,
        |view| {
            if shorthand {
                return String::new();
            }
            companions(entry, view, all).1
        },
        |view, var, _| {
            let style = if shorthand {
                format!("font: {var}")
            } else {
                format!("font-size: {var}{}", companions(entry, view, all).0)
            };
            format!(r#"<div class="sg-type-sample{class}" style="{style}">{text}</div>"#)
        },
    )
}

/// Weights that the system uses without giving them a token.
fn untokened_weights(all: &[Entry<'_>], extra: &[(String, usize)]) -> String {
    let tokens: BTreeSet<usize> = of(all, Kind::Weight)
        .into_iter()
        .filter_map(|entry| entry.value()?.parse().ok())
        .collect();
    let noted = of(all, Kind::Size)
        .into_iter()
        .flat_map(|entry| &entry.views)
        .filter_map(|view| noted(view, "weight")?.parse().ok());
    let weights: BTreeSet<usize> = extra
        .iter()
        .map(|(_, weight)| *weight)
        .chain(noted)
        .filter(|weight| (1..=1000).contains(weight) && !tokens.contains(weight))
        .collect();
    let mut html = String::new();
    for weight in weights {
        let _ = write!(
            html,
            r#"<div class="sg-token"><div class="sg-view"><div class="sg-token-text"><span>{weight} <span>{}</span></span><div class="sg-meta">No token</div></div><div class="sg-sample"><div class="sg-weight-sample" style="font-weight: {weight}">{PANGRAM}</div></div></div></div>"#,
            weight_label(weight)
        );
    }
    html
}

pub(super) fn typography(all: &[Entry<'_>], extra_weights: &[(String, usize)]) -> String {
    let mut families = String::new();
    for entry in of(all, Kind::Family) {
        families.push_str(&row(entry, &entry.views, no_facts, |_, var, _| {
            format!(r#"<div class="sg-family-sample" style="font-family: {var}">{PANGRAM}</div>"#)
        }));
    }
    let mut weights = String::new();
    let weight_name = |view: &View<'_>| {
        let weight = view.value.ok().and_then(|value| value.parse().ok());
        weight
            .map(|weight| format!(r#"<div class="sg-meta">{}</div>"#, weight_label(weight)))
            .unwrap_or_default()
    };
    for entry in of(all, Kind::Weight) {
        weights.push_str(&row(entry, &entry.views, weight_name, |_, var, _| {
            format!(r#"<div class="sg-weight-sample" style="font-weight: {var}">{PANGRAM}</div>"#)
        }));
    }
    weights.push_str(&untokened_weights(all, extra_weights));

    let mut sizes = of(all, Kind::Size);
    sizes.sort_by(|a, b| match (a.px(), b.px()) {
        (Some(_), Some(_)) => by_px(b, a),
        _ => by_px(a, b),
    });
    let sizes: String = sizes
        .into_iter()
        .map(|entry| size_row(entry, all))
        .collect();
    let mut leading = String::new();
    for entry in of(all, Kind::LineHeight) {
        leading.push_str(&row(entry, &entry.views, no_facts, |_, var, _| {
            format!(r#"<div class="sg-leading-sample" style="line-height: {var}">{PANGRAM}.<br>{PANGRAM}.</div>"#)
        }));
    }

    let body = [
        group("Sizes", "largest first, at real size", &sizes),
        group("Families", "each in its own typeface", &families),
        group("Weights", "drawn at 22px", &weights),
        group("Line heights", "drawn at 16px", &leading),
    ]
    .concat();
    if body.is_empty() {
        return body;
    }
    note("Each size uses the family, weight and line height that the system pairs with it. Where it gives none, Loom uses the system's main family at regular weight.") + &body
}

/// The size of a view whose value is one length.
fn single_px(view: &View<'_>) -> Option<f64> {
    length(view.value.ok()?).and_then(|_| view.px())
}

fn longest_px(entries: &[&Entry<'_>]) -> f64 {
    entries
        .iter()
        .flat_map(|entry| &entry.views)
        .filter_map(single_px)
        .fold(0.0, f64::max)
}

/// A bar as wide as its share of the longest one. The track is never wider than
/// the longest value, so bars have their real size where there is room and
/// shrink together where there is not.
fn bar(share: f64, limit: &str) -> String {
    format!(
        r#"<div class="sg-bar"{limit}><div class="sg-bar-fill" style="width: {:.2}%"></div></div>"#,
        share.clamp(0.0, 1.0) * 100.0
    )
}

pub(super) fn spacing(all: &[Entry<'_>]) -> String {
    let mut entries = of(all, Kind::Spacing);
    if entries.is_empty() {
        return String::new();
    }
    entries.sort_by(|a, b| by_px(a, b));
    let max = longest_px(&entries);
    // The longest value may exist in one theme only, so the cap is the length
    // itself. An alias has no length to write down, but it can stand for one
    // when it is the same in every theme.
    let longest = entries
        .iter()
        .flat_map(|entry| &entry.views)
        .filter(|view| max > 0.0 && single_px(view) == Some(max))
        .find_map(|view| {
            let name = &view.token.name;
            if view.value == Ok(&view.token.value) {
                Some(view.token.value.clone())
            } else {
                (view.label.is_none() && is_safe_var_name(name)).then(|| format!("var({name})"))
            }
        })
        .map(|limit| format!(r#" style="max-width: {limit}""#));
    let rows: String = entries
        .iter()
        .map(|entry| {
            row(entry, &entry.views, no_facts, |_, var, value| match (length(value), &longest) {
                (Some(Length::Px(px)), Some(limit)) => bar(px / max, limit),
                (_, Some(_)) => {
                    r#"<span class="sg-empty">No bar: only a browser can work out this length</span>"#
                        .to_owned()
                }
                _ => format!(
                    r#"<div class="sg-bar"><div class="sg-bar-fill" style="width: {var}"></div></div>"#
                ),
            })
        })
        .collect();
    note("Smallest first. Bars are drawn to scale and shrink together on a narrow screen.")
        + &list("", &rows)
}

pub(super) fn radius(all: &[Entry<'_>]) -> String {
    let mut entries = of(all, Kind::Radius);
    if entries.is_empty() {
        return String::new();
    }
    entries.sort_by(|a, b| by_px(a, b));
    let rows: String = entries
        .into_iter()
        .map(|entry| {
            row(entry, &entry.views, no_facts, |_, var, _| {
                format!(r#"<div class="sg-radius-shape" style="border-radius: {var}"></div>"#)
            })
        })
        .collect();
    note("Smallest first, on a box 72px tall.") + &list(" sg-cards", &rows)
}

pub(super) fn shadows(all: &[Entry<'_>]) -> String {
    let mut rows = String::new();
    for entry in of(all, Kind::Shadow) {
        rows.push_str(&row(entry, &entry.views, no_facts, |_, var, _| {
            format!(r#"<div class="sg-shadow-stage"><div class="sg-shadow-shape" style="box-shadow: {var}"></div></div>"#)
        }));
    }
    if rows.is_empty() {
        return rows;
    }
    note("Each box has the token's shadow. A shadow that changes with the theme is shown in each.")
        + &list(" sg-cards", &rows)
}

pub(super) fn breakpoints(all: &[Entry<'_>]) -> String {
    let mut entries = of(all, Kind::Breakpoint);
    if entries.is_empty() {
        return String::new();
    }
    entries.sort_by(|a, b| by_px(a, b));
    let max = longest_px(&entries);
    let rows: String = entries
        .into_iter()
        .map(|entry| {
            row(entry, &entry.views, no_facts, |_, _, value| {
                match length(value) {
                    Some(Length::Px(px)) if max > 0.0 => bar(px / max, ""),
                    _ => String::new(),
                }
            })
        })
        .collect();
    note("Narrowest first. Write the length itself in a media or container query, where <code>var()</code> does not work.")
        + &list("", &rows)
}

pub(super) fn motion(all: &[Entry<'_>]) -> String {
    let rows: String = of(all, Kind::Motion)
        .into_iter()
        .map(|entry| row(entry, &entry.views, no_facts, |_, _, _| String::new()))
        .collect();
    if rows.is_empty() {
        return rows;
    }
    note("Durations, easing curves and transitions.") + &list("", &rows)
}

#[cfg(test)]
mod tests {
    use super::super::scales::entries;
    use super::*;
    use crate::core::tokens::parse_tokens_css;

    const SCALES: &str = include_str!("../../../tests/fixtures/guide-scales.css");

    fn token<'a>(html: &'a str, name: &str) -> &'a str {
        let (_, rest) = html.split_once(&format!(r#"id="token{name}""#)).unwrap();
        rest.split(r#"<div class="sg-token""#).next().unwrap()
    }

    fn names(html: &str) -> Vec<&str> {
        html.split(r#"id="token"#)
            .skip(1)
            .map(|rest| rest.split_once('"').unwrap().0)
            .collect()
    }

    #[test]
    fn sizes_use_the_family_weight_and_line_height_the_system_gives() {
        let doc = parse_tokens_css(SCALES);
        let html = typography(&entries(&doc), &[]);
        let title = token(&html, "--font-size-title");
        assert!(title.contains(
            "font-size: var(--font-size-title); font-family: var(--font-family-title); font-weight: var(--font-weight-title); line-height: var(--line-height-title)"
        ), "{title}");
        assert!(title.contains(r#"data-copy="2.25rem""#));
        let small = token(&html, "--font-size-small");
        assert!(small.contains("font-weight: 500; line-height: 1.4"));
        for comment in ["line-height 24", "line-height: 24px", "400 uses"] {
            let doc = parse_tokens_css(&format!(":root {{ --type-1: 16px; /* {comment} */ }}"));
            let html = typography(&entries(&doc), &[]);
            assert!(
                html.contains(r#"style="font-size: var(--type-1)""#),
                "{html}"
            );
        }
        assert!(token(&html, "--font-size-code").contains("sg-mono"));
        assert!(token(&html, "--font-weight-strong").contains("680"));
        assert_eq!(
            names(&html)[..6],
            [
                "--font-size-display",
                "--font-size-title",
                "--font-size-body",
                "--font-size-code",
                "--font-size-small",
                "--font-size-fluid"
            ]
        );
        assert!(!html.contains("Display</span>"), "no invented scale");
    }

    #[test]
    fn bars_share_one_scale_and_say_why_when_there_is_none() {
        let doc = parse_tokens_css(SCALES);
        let html = spacing(&entries(&doc));
        let page = token(&html, "--space-page");
        assert!(page.contains("max-width: 768px") && page.contains("width: 100.00%"));
        assert!(token(&html, "--space-2").contains("width: 1.04%"));
        assert!(token(&html, "--space-card").contains("No bar: not a single length"));
        assert!(token(&html, "--space-fluid").contains("only a browser can work out"));

        let computed = parse_tokens_css(":root { --k: 2; --space-1: calc(4px * var(--k)); }");
        let html = spacing(&entries(&computed));
        assert!(html.contains("width: var(--space-1)"));

        let zero = parse_tokens_css(":root { --space-0: 0px; }");
        assert!(!spacing(&entries(&zero)).contains("NaN"));
    }

    #[test]
    fn breakpoints_keep_their_units_in_scale_order() {
        let css = SCALES.replace(
            "--duration-fast",
            "--breakpoint-print: var(--lost); --duration-fast",
        );
        let doc = parse_tokens_css(&css);
        let html = breakpoints(&entries(&doc));
        assert_eq!(
            names(&html),
            [
                "--screen-sm",
                "--screen-md",
                "--screen-lg",
                "--bp-wide",
                "--breakpoint-query",
                "--breakpoint-print"
            ]
        );
        let small = token(&html, "--screen-sm");
        assert!(small.contains(r#"data-copy="40rem""#) && small.contains("640px at a 16px root"));
        assert!(token(&html, "--bp-wide").contains("Resolves to 1440px"));
        assert!(token(&html, "--breakpoint-print").contains("--lost is not defined"));
        assert!(token(&html, "--breakpoint-query").contains("Not a single length"));
        // The same length under a spacing name is not a breakpoint.
        assert!(spacing(&entries(&doc)).contains(r#"id="token--space-page""#));
    }

    #[test]
    fn themed_shadows_have_a_sample_in_each_theme() {
        let doc = parse_tokens_css(SCALES);
        let html = shadows(&entries(&doc));
        let small = token(&html, "--shadow-sm");
        assert!(small.contains(r#"data-theme="light""#) && small.contains(r#"data-theme="dark""#));
        assert_eq!(
            small
                .matches(r#"data-copy="0 1px 2px var(--shadow-tint)""#)
                .count(),
            2
        );
        assert_eq!(small.matches("box-shadow: var(--shadow-sm)").count(), 2);
        assert!(!token(&html, "--shadow-none").contains("data-theme"));
        assert!(!token(&html, "--shadow-blur").contains("box-shadow"));
    }

    #[test]
    fn names_and_values_are_escaped_and_odd_names_are_not_drawn() {
        let doc = parse_tokens_css(
            r#":root { --space-<i>: 4px; --space-é: 8px; --ease-x: "</div><script>"; }"#,
        );
        let all = entries(&doc);
        let html = spacing(&all) + &motion(&all);
        assert_eq!(names(&html).len(), 3, "{html}");
        assert!(!html.contains("<i>") && !html.contains("<script>"));
        assert!(!html.contains("var(--space-é)"));
        assert_eq!(html.matches("Loom only draws names").count(), 2);
    }

    /// The part of a row that shows one theme.
    fn in_theme<'a>(row: &'a str, label: &str) -> &'a str {
        row.split(r#"<div class="sg-view">"#)
            .find(|view| view.contains(&format!(">{label}</span>")))
            .unwrap()
    }

    #[test]
    fn each_theme_has_its_own_value_facts_and_sample_together() {
        let doc = parse_tokens_css(
            ":root { --color-bg: #fff; --font-size-title: 40px; --font-strong: 700;
              --font-weight-title: var(--font-strong); --font-size-thing: 20px;
              --line-height-body: normal; --font-size-body: 16px; }
             .dark { --color-bg: #111; --font-size-title: 48px; --font-strong: 300;
              --line-height-thing: 2; }",
        );
        let html = typography(&entries(&doc), &[]);
        let title = token(&html, "--font-size-title");
        for (theme, dark, size, weight) in [
            ("Light", "light", "40px", 700),
            ("Dark", "dark", "48px", 300),
        ] {
            let view = in_theme(title, theme);
            assert!(view.contains(&format!(r#"data-copy="{size}""#)), "{view}");
            assert!(
                view.contains(&format!("--font-weight-title</code> {weight}")),
                "{view}"
            );
            assert!(view.contains(&format!(r#"data-theme="{dark}""#)), "{view}");
        }
        // Only the dark theme defines this line height.
        let thing = token(&html, "--font-size-thing");
        assert!(!in_theme(thing, "Light").contains("line-height"));
        assert!(in_theme(thing, "Dark").contains("line-height: var(--line-height-thing)"));

        let body = token(&html, "--font-size-body");
        assert!(body.contains("line-height: var(--line-height-body)"));
        assert!(!token(&html, "--line-height-body").contains("No sample"));
    }

    #[test]
    fn a_token_of_one_theme_says_so_and_does_not_break_the_other() {
        let doc = parse_tokens_css(
            ":root { --color-bg: #fff; --space-4: 4px; } .dark { --color-bg: #111; --space-night: 100px; }",
        );
        let html = spacing(&entries(&doc));
        let night = token(&html, "--space-night");
        assert!(night.contains(">Dark</span>") && !night.contains("Light"));
        let four = token(&html, "--space-4");
        assert!(
            four.contains("max-width: 100px") && four.contains("width: 4.00%"),
            "{four}"
        );
    }

    #[test]
    fn a_breakpoint_of_one_theme_counts_as_the_widest() {
        let doc = parse_tokens_css(
            ":root { --color-bg: #fff; --bp-a: 400px; } .dark { --color-bg: #111; --bp-b: 800px; }",
        );
        let html = breakpoints(&entries(&doc));
        assert!(token(&html, "--bp-a").contains("width: 50.00%"), "{html}");
    }

    #[test]
    fn an_alias_caps_the_bars_only_when_no_theme_changes_it() {
        let css = ":root { --color-bg: #fff; --size-page: 60rem; --space-1: 96px; --space-page: var(--size-page); }";
        let html = spacing(&entries(&parse_tokens_css(css)));
        let one = token(&html, "--space-1");
        assert!(one.contains("max-width: var(--space-page)") && one.contains("width: 10.00%"));

        let themed = format!("{css} .dark {{ --color-bg: #111; --size-page: 70rem; }}");
        let html = spacing(&entries(&parse_tokens_css(&themed)));
        assert!(token(&html, "--space-1").contains("width: var(--space-1)"));
    }

    #[test]
    fn a_comment_shared_by_both_themes_appears_once() {
        let doc = parse_tokens_css(
            ":root { --color-bg: #fff; --font-size-body: 16px; /* main text */ --font-weight-body: 400; }
             .dark { --color-bg: #111; --font-weight-body: 300; }",
        );
        let html = typography(&entries(&doc), &[]);
        let body = token(&html, "--font-size-body");
        assert_eq!(body.matches("main text").count(), 1);
        assert!(body.contains(">Light</span>") && body.contains(">Dark</span>"));
    }

    #[test]
    fn huge_lengths_do_not_reach_the_page_as_nan() {
        let doc = parse_tokens_css(
            ":root { --space-a: 1e999px; --space-b: 10px; --bp-huge: var(--space-a); }",
        );
        let all = entries(&doc);
        let html = spacing(&all) + &breakpoints(&all);
        assert!(
            !html.contains("NaN") && !html.contains("Resolves to 0px"),
            "{html}"
        );
    }

    #[test]
    fn a_scale_without_tokens_has_no_section() {
        let doc = parse_tokens_css(":root { --ink: #111; }");
        let all = entries(&doc);
        for html in [
            typography(&all, &[]),
            spacing(&all),
            radius(&all),
            shadows(&all),
            breakpoints(&all),
            motion(&all),
        ] {
            assert_eq!(html, "");
        }
    }
}
