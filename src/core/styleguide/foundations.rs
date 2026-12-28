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
        Kind::LineHeight => number(value) || length(value).is_some(),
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

/// One token: its name, its value in each theme, and a sample per value.
/// `sample` gets the `var(…)` that draws the token and its resolved value.
fn row(entry: &Entry<'_>, extra: &str, sample: impl Fn(&str, &str) -> String) -> String {
    let name = esc(entry.name);
    let mut values = String::new();
    let mut samples = String::new();
    // Themes can share a value and still look different, through an alias.
    let shared = entry
        .views
        .windows(2)
        .all(|pair| pair[0].token.value == pair[1].token.value && pair[0].value == pair[1].value);
    for (index, view) in entry.views.iter().enumerate() {
        if index == 0 || !shared {
            let label = view
                .label
                .map(|label| if shared { "Both themes" } else { label })
                .map(|label| format!(r#"<span class="sg-token-theme">{label}</span>"#))
                .unwrap_or_default();
            let raw = esc(&view.token.value);
            let _ = write!(
                values,
                r#"<div class="sg-token-value">{label}<button class="sg-copy sg-copy-value" type="button" data-copy="{raw}" title="Copy raw value">{raw}</button><div class="sg-meta">{}</div></div>"#,
                remark(entry.kind, view)
            );
        }
        let Some(value) = view.value.ok().filter(|value| drawable(entry.kind, value)) else {
            continue;
        };
        if !is_safe_var_name(entry.name) {
            continue;
        }
        let drawn = sample(&format!("var({})", entry.name), value);
        match view.dark {
            Some(dark) => {
                let _ = write!(
                    samples,
                    "{}{drawn}</div></div>",
                    open_box("sg-sample", dark)
                );
            }
            None => {
                let _ = write!(samples, r#"<div class="sg-sample">{drawn}</div>"#);
            }
        }
    }
    let comment = entry
        .views
        .iter()
        .find_map(|view| view.token.comment.as_deref())
        .filter(|text| !text.is_empty())
        .map(|text| format!(r#"<p class="sg-comment">{}</p>"#, esc(text)))
        .unwrap_or_default();
    format!(
        r#"<div class="sg-token" id="token{name}" tabindex="-1"><div class="sg-token-text"><button class="sg-copy sg-token-name" type="button" data-copy="{name}" title="Copy token name"><code>{name}</code></button>{values}{extra}{comment}</div><div class="sg-samples">{samples}</div></div>"#
    )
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
fn noted<'a>(entry: &Entry<'a>, property: &str) -> Option<&'a str> {
    let comment = entry
        .views
        .iter()
        .find_map(|view| view.token.comment.as_deref())?;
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

/// A size at its real size, with the family, weight and line height that the
/// system gives it.
fn size_row(entry: &Entry<'_>, all: &[Entry<'_>]) -> String {
    let mut style = String::new();
    let mut facts = String::new();
    let shorthand = entry.value().is_some_and(is_font_shorthand);
    for (kind, property, label) in [
        (Kind::Family, "font-family", "Family"),
        (Kind::Weight, "font-weight", "Weight"),
        (Kind::LineHeight, "line-height", "Line height"),
    ] {
        if shorthand {
            break;
        }
        let paired = partner(entry.name, kind, all)
            .filter(|other| is_safe_var_name(other.name))
            .and_then(|other| Some((other.name, other.value()?)))
            .filter(|(_, value)| drawable(kind, value));
        let from_comment = match kind {
            Kind::Weight => noted(entry, "weight").filter(|weight| is_weight(weight)),
            // A bare `24` means pixels, which would be 24 times the size here.
            Kind::LineHeight => noted(entry, "line-height")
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
    let facts = if facts.is_empty() {
        facts
    } else {
        format!(r#"<div class="sg-token-facts">{facts}</div>"#)
    };
    let (class, text) = if is_mono(entry) {
        (" sg-mono", "const total = 12480.55;")
    } else {
        ("", PANGRAM)
    };
    row(entry, &facts, |var, _| {
        let property = if shorthand { "font" } else { "font-size" };
        format!(
            r#"<div class="sg-type-sample{class}" style="{property}: {var}{style}">{text}</div>"#
        )
    })
}

/// Weights that the system uses without giving them a token.
fn untokened_weights(all: &[Entry<'_>], extra: &[(String, usize)]) -> String {
    let tokens: BTreeSet<usize> = of(all, Kind::Weight)
        .into_iter()
        .filter_map(|entry| entry.value()?.parse().ok())
        .collect();
    let noted = of(all, Kind::Size)
        .into_iter()
        .filter_map(|entry| noted(entry, "weight")?.parse().ok());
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
            r#"<div class="sg-token"><div class="sg-token-text"><span>{weight} <span>{}</span></span><div class="sg-meta">No token</div></div><div class="sg-samples"><div class="sg-sample"><div class="sg-weight-sample" style="font-weight: {weight}">{PANGRAM}</div></div></div></div>"#,
            weight_label(weight)
        );
    }
    html
}

pub(super) fn typography(all: &[Entry<'_>], extra_weights: &[(String, usize)]) -> String {
    let mut families = String::new();
    for entry in of(all, Kind::Family) {
        families.push_str(&row(entry, "", |var, _| {
            format!(r#"<div class="sg-family-sample" style="font-family: {var}">{PANGRAM}</div>"#)
        }));
    }
    let mut weights = String::new();
    for entry in of(all, Kind::Weight) {
        let label = entry
            .value()
            .and_then(|value| value.parse().ok())
            .map(|weight| {
                format!(
                    r#"<div class="sg-meta"><span>{}</span></div>"#,
                    weight_label(weight)
                )
            })
            .unwrap_or_default();
        weights.push_str(&row(entry, &label, |var, _| {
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
        leading.push_str(&row(entry, "", |var, _| {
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
    // A length that changes with the theme cannot cap the tracks of both.
    let single = |entry: &&&Entry| entry.views.len() == 1 && is_safe_var_name(entry.name);
    let lengths = |entry: &Entry| -> Vec<f64> {
        let values = entry.views.iter().filter_map(|view| view.value.ok());
        values
            .filter_map(|value| match length(value) {
                Some(Length::Px(px)) => Some(px),
                _ => None,
            })
            .collect()
    };
    let max = entries
        .iter()
        .flat_map(|entry| lengths(entry))
        .fold(0.0, f64::max);
    let longest = entries
        .iter()
        .filter(single)
        .find(|entry| max > 0.0 && lengths(entry).contains(&max))
        .map(|entry| format!(r#" style="max-width: var({})""#, entry.name));
    let rows: String = entries
        .iter()
        .map(|entry| {
            row(entry, "", |var, value| match (length(value), &longest) {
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
            row(entry, "", |var, _| {
                format!(r#"<div class="sg-radius-shape" style="border-radius: {var}"></div>"#)
            })
        })
        .collect();
    note("Smallest first, on a box 72px tall.") + &list(" sg-cards", &rows)
}

pub(super) fn shadows(all: &[Entry<'_>]) -> String {
    let mut rows = String::new();
    for entry in of(all, Kind::Shadow) {
        rows.push_str(&row(entry, "", |var, _| {
            format!(r#"<div class="sg-shadow-stage"><div class="sg-shadow-shape" style="box-shadow: {var}"></div></div>"#)
        }));
    }
    if rows.is_empty() {
        return rows;
    }
    note("Each box has the token's shadow. A shadow that changes with the theme is shown in both.")
        + &list(" sg-cards", &rows)
}

pub(super) fn breakpoints(all: &[Entry<'_>]) -> String {
    let mut entries = of(all, Kind::Breakpoint);
    if entries.is_empty() {
        return String::new();
    }
    entries.sort_by(|a, b| by_px(a, b));
    let max = entries.iter().filter_map(|e| e.px()).fold(0.0, f64::max);
    let rows: String = entries
        .into_iter()
        .map(|entry| {
            row(entry, "", |_, value| match length(value) {
                Some(Length::Px(px)) if max > 0.0 => bar(px / max, ""),
                _ => String::new(),
            })
        })
        .collect();
    note("Narrowest first. Write the length itself in a media or container query, where <code>var()</code> does not work.")
        + &list("", &rows)
}

pub(super) fn motion(all: &[Entry<'_>]) -> String {
    let rows: String = of(all, Kind::Motion)
        .into_iter()
        .map(|entry| row(entry, "", |_, _| String::new()))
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
        assert!(page.contains("max-width: var(--space-page)") && page.contains("width: 100.00%"));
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
        assert_eq!(small.matches("Both themes").count(), 1);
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
