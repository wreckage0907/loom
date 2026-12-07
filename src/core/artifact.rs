//! Loom artifacts: one HTML page each, sorted into a fixed set of categories.
//!
//! A design system is an artifact of kind `system` and keeps its own layout
//! under `systems/<slug>/`. Every other kind is stored as
//! `artifacts/<kind>/<name>.html` beside a `<name>.yaml` sidecar. This module
//! owns the kinds, the sidecar schema, and the pages loom renders for new
//! artifacts. It does no I/O.

use pulldown_cmark::{html, Options, Parser};
use serde::{Deserialize, Serialize};

use super::names::{check_slug, is_safe_segment};
use super::styleguide::{esc, fill_template, sanitize_style_payload};

const DOC_TEMPLATE: &str = include_str!("../../templates/doc.html");
const BLANK_TEMPLATE: &str = include_str!("../../templates/blank.html");

/// Longest accepted sidecar title, in characters.
pub const TITLE_MAX: usize = 200;

/// Longest accepted label on an `other` artifact, in characters.
pub const LABEL_MAX: usize = 40;

/// The category an artifact is filed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    System,
    Artboard,
    Doc,
    Diagram,
    Other,
}

impl Kind {
    /// Every kind, in menu order.
    pub const ALL: [Kind; 5] = [
        Kind::System,
        Kind::Artboard,
        Kind::Doc,
        Kind::Diagram,
        Kind::Other,
    ];

    /// Kinds stored under `artifacts/<kind>/` (everything but `system`).
    pub const STORED: [Kind; 4] = [Kind::Artboard, Kind::Doc, Kind::Diagram, Kind::Other];

    /// The kind's name on the command line, in JSON, and as a directory.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::System => "system",
            Kind::Artboard => "artboard",
            Kind::Doc => "doc",
            Kind::Diagram => "diagram",
            Kind::Other => "other",
        }
    }

    /// The plural heading shown in the menu.
    pub fn heading(self) -> &'static str {
        match self {
            Kind::System => "Design systems",
            Kind::Artboard => "Artboards",
            Kind::Doc => "Docs",
            Kind::Diagram => "Diagrams",
            Kind::Other => "Other",
        }
    }

    /// Parse a kind name. Exact, lowercase match only.
    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// True for kinds that live under `artifacts/`.
    pub fn is_stored(self) -> bool {
        self != Kind::System
    }
}

/// The YAML file written beside every stored artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sidecar {
    pub title: String,
    pub kind: Kind,
    /// Free-form category label. Required for `other`, rejected otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Absolute path of the project the artifact was made for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Design system the page is gated against by `loom check`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// RFC 3339 creation time.
    pub created: String,
}

/// Why a sidecar is invalid. Each variant has a stable message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidecarProblem {
    SystemKind,
    KindMismatch,
    EmptyTitle,
    LongTitle,
    MultilineTitle,
    MissingLabel,
    UnexpectedLabel,
    BadLabel,
    BadSystem,
    RelativeProject,
}

impl SidecarProblem {
    pub fn message(self) -> &'static str {
        match self {
            Self::SystemKind => "`kind: system` is reserved for design systems under systems/",
            Self::KindMismatch => "`kind` does not match the directory the artifact is in",
            Self::EmptyTitle => "`title` is empty",
            Self::LongTitle => "`title` is longer than 200 characters",
            Self::MultilineTitle => "`title` must be one line",
            Self::MissingLabel => "`kind: other` needs a `label`",
            Self::UnexpectedLabel => "only `kind: other` takes a `label`",
            Self::BadLabel => "`label` must be one line of 1-40 characters",
            Self::BadSystem => "`system` is not a valid system slug",
            Self::RelativeProject => "`project` must be an absolute path",
        }
    }
}

fn one_line(text: &str) -> bool {
    !text.contains(['\n', '\r'])
}

/// Check a sidecar found in the `expected` kind's directory.
pub fn validate_sidecar(sidecar: &Sidecar, expected: Kind) -> Result<(), SidecarProblem> {
    if sidecar.kind == Kind::System {
        return Err(SidecarProblem::SystemKind);
    }
    if sidecar.kind != expected {
        return Err(SidecarProblem::KindMismatch);
    }
    let title = sidecar.title.trim();
    if title.is_empty() {
        return Err(SidecarProblem::EmptyTitle);
    }
    if sidecar.title.chars().count() > TITLE_MAX {
        return Err(SidecarProblem::LongTitle);
    }
    if !one_line(&sidecar.title) {
        return Err(SidecarProblem::MultilineTitle);
    }
    match (&sidecar.label, sidecar.kind) {
        (None, Kind::Other) => return Err(SidecarProblem::MissingLabel),
        (Some(_), kind) if kind != Kind::Other => return Err(SidecarProblem::UnexpectedLabel),
        (Some(label), _) => {
            let count = label.trim().chars().count();
            if count == 0 || label.chars().count() > LABEL_MAX || !one_line(label) {
                return Err(SidecarProblem::BadLabel);
            }
        }
        (None, _) => {}
    }
    if let Some(system) = &sidecar.system {
        if check_slug(system.as_bytes()).is_err() {
            return Err(SidecarProblem::BadSystem);
        }
    }
    if let Some(project) = &sidecar.project {
        if !(project.starts_with('/') || is_windows_absolute(project)) {
            return Err(SidecarProblem::RelativeProject);
        }
    }
    Ok(())
}

fn is_windows_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// The stable id of a stored artifact: `<kind>/<name>`.
pub fn artifact_id(kind: Kind, name: &str) -> String {
    format!("{}/{name}", kind.as_str())
}

/// Split `<kind>/<name>` into a stored kind and a name. `None` when the text
/// is not in that form, so callers can fall back to a system slug or a path.
pub fn parse_artifact_id(text: &str) -> Option<(Kind, &str)> {
    let (kind, name) = text.split_once('/')?;
    let kind = Kind::parse(kind)?;
    if !kind.is_stored() || !is_safe_segment(name.as_bytes()) {
        return None;
    }
    Some((kind, name))
}

/// Render markdown into a self-contained doc page.
pub fn render_doc(title: &str, markdown: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut body = String::with_capacity(markdown.len() * 2);
    html::push_html(&mut body, Parser::new_ext(markdown, options));
    let title = esc(title);
    fill_template(
        DOC_TEMPLATE,
        &[("__TITLE__", title.as_str()), ("__BODY__", body.trim_end())],
    )
}

/// Scaffold an empty page for a diagram or `other` artifact. When a system is
/// given, its tokens are inlined so the page can use `var(--token)` and pass
/// `loom check`.
pub fn render_blank(title: &str, kind: Kind, system: Option<(&str, &str)>) -> String {
    let title = esc(title);
    let (tokens, note) = match system {
        Some((slug, tokens_css)) => (
            sanitize_style_payload(tokens_css),
            format!(
                "Use only var(--token) values from the `{}` system; `loom check` gates this page.",
                esc(slug)
            ),
        ),
        None => (
            String::new(),
            "No design system is attached, so `loom check` does not apply.".to_string(),
        ),
    };
    fill_template(
        BLANK_TEMPLATE,
        &[
            ("__TITLE__", title.as_str()),
            ("__KIND__", kind.as_str()),
            ("__SYSTEM_NOTE__", note.as_str()),
            ("__TOKENS__", tokens.trim()),
        ],
    )
}

/// The text of a page's first `<title>`, unescaped of surrounding space.
pub fn page_title(html: &str) -> Option<String> {
    let captures = static_regex!(r"(?is)<title[^>]*>(.*?)</title\s*>").captures(html)?;
    let text = captures
        .get(1)?
        .as_str()
        .split_whitespace()
        .collect::<Vec<_>>();
    if text.is_empty() {
        None
    } else {
        Some(text.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sidecar(kind: Kind) -> Sidecar {
        Sidecar {
            title: "Checkout".to_string(),
            kind,
            label: None,
            project: Some("/work/shop".to_string()),
            system: Some("penny".to_string()),
            created: "2026-12-07T10:00:00Z".to_string(),
        }
    }

    #[test]
    fn kinds_round_trip_and_are_safe_directories() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
            assert!(is_safe_segment(kind.as_str().as_bytes()));
        }
        assert_eq!(Kind::parse("Artboard"), None);
        assert_eq!(Kind::STORED.len() + 1, Kind::ALL.len());
        assert!(Kind::STORED.iter().all(|kind| kind.is_stored()));
    }

    #[test]
    fn sidecar_rules() {
        assert_eq!(
            validate_sidecar(&sidecar(Kind::Artboard), Kind::Artboard),
            Ok(())
        );
        assert_eq!(
            validate_sidecar(&sidecar(Kind::Artboard), Kind::Doc),
            Err(SidecarProblem::KindMismatch)
        );
        assert_eq!(
            validate_sidecar(&sidecar(Kind::System), Kind::System),
            Err(SidecarProblem::SystemKind)
        );
        assert_eq!(
            validate_sidecar(&sidecar(Kind::Other), Kind::Other),
            Err(SidecarProblem::MissingLabel)
        );
        let mut other = sidecar(Kind::Other);
        other.label = Some("Moodboard".to_string());
        assert_eq!(validate_sidecar(&other, Kind::Other), Ok(()));
        other.label = Some("two\nlines".to_string());
        assert_eq!(
            validate_sidecar(&other, Kind::Other),
            Err(SidecarProblem::BadLabel)
        );
        let mut labelled = sidecar(Kind::Doc);
        labelled.label = Some("x".to_string());
        assert_eq!(
            validate_sidecar(&labelled, Kind::Doc),
            Err(SidecarProblem::UnexpectedLabel)
        );
        let mut bad = sidecar(Kind::Diagram);
        bad.system = Some("../etc".to_string());
        assert_eq!(
            validate_sidecar(&bad, Kind::Diagram),
            Err(SidecarProblem::BadSystem)
        );
        bad.system = None;
        bad.project = Some("relative/dir".to_string());
        assert_eq!(
            validate_sidecar(&bad, Kind::Diagram),
            Err(SidecarProblem::RelativeProject)
        );
        bad.project = Some("C:\\work".to_string());
        assert_eq!(validate_sidecar(&bad, Kind::Diagram), Ok(()));
        bad.title = "  ".to_string();
        assert_eq!(
            validate_sidecar(&bad, Kind::Diagram),
            Err(SidecarProblem::EmptyTitle)
        );
    }

    #[test]
    fn artifact_ids() {
        assert_eq!(artifact_id(Kind::Doc, "notes"), "doc/notes");
        assert_eq!(parse_artifact_id("doc/notes"), Some((Kind::Doc, "notes")));
        assert_eq!(parse_artifact_id("system/penny"), None);
        assert_eq!(parse_artifact_id("doc/../x"), None);
        assert_eq!(parse_artifact_id("doc/a/b"), None);
        assert_eq!(parse_artifact_id("penny"), None);
        assert_eq!(parse_artifact_id("pages/hero.html"), None);
    }

    #[test]
    fn doc_renders_markdown_and_escapes_the_title() {
        let html = render_doc(
            "A <b> & c",
            "# Heading\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
        );
        assert!(html.contains("<title>A &lt;b&gt; &amp; c</title>"));
        assert!(html.contains("<h1>Heading</h1>"));
        assert!(html.contains("<table>"));
        assert!(!html.contains("__BODY__"));
    }

    #[test]
    fn blank_page_inlines_tokens_only_with_a_system() {
        let with = render_blank("Flow", Kind::Diagram, Some(("penny", ":root{--a:#fff}")));
        assert!(with.contains(":root{--a:#fff}"));
        assert!(with.contains("`penny` system"));
        let without = render_blank("Flow", Kind::Other, None);
        assert!(without.contains("loom other"));
        assert!(!without.contains("__TOKENS__"));
    }

    #[test]
    fn page_titles() {
        assert_eq!(
            page_title("<title>\n  Hero  page </title>"),
            Some("Hero page".to_string())
        );
        assert_eq!(page_title("<TITLE></TITLE>"), None);
        assert_eq!(page_title("<p>none</p>"), None);
    }
}

#[cfg(kani)]
mod proofs {
    use super::*;

    /// Every kind name parses back to itself and is a safe directory name.
    #[kani::proof]
    #[kani::unwind(12)]
    fn kind_names_round_trip() {
        let index: usize = kani::any();
        kani::assume(index < Kind::ALL.len());
        let kind = Kind::ALL[index];
        assert!(Kind::parse(kind.as_str()) == Some(kind));
        assert!(is_safe_segment(kind.as_str().as_bytes()));
    }
}
