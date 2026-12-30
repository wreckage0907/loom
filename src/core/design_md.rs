//! DESIGN.md: a design system as YAML tokens and prose in one markdown file.
//!
//! The format is <https://github.com/google-labs-code/design.md>. This module
//! follows version `alpha` of its spec, as published with release 0.5.0.
//!
//! [`read`] turns a file into a `tokens.css` and rules, and [`write`] does the
//! reverse. Both use the same names and accept the same values, so a file that
//! was read, written and read again gives the same tokens and rules. What the
//! other side cannot hold is never dropped in silence: it becomes a [`Note`].

mod read;
mod values;
mod write;

use serde::Serialize;

pub use read::{read, DesignDoc, Rejection};
pub use write::{write, Source, Written};

use values::Wants;

/// The spec version that Loom reads and writes.
pub const VERSION: &str = "alpha";

/// How many references the spec lets a value go through.
const MAX_REFERENCES: usize = 10;

/// Something that did not come through as it was, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub path: String,
    pub reason: String,
}

impl Note {
    fn new(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            reason: reason.into(),
        }
    }
}

/// What Loom writes beside the zero and the transparent that it adds.
const STRUCTURAL: &str = "structural zero";

/// The part of a CSS name that a key becomes. A name that came from here stays
/// as it is.
fn clean_name(key: &str) -> String {
    let clean = static_regex!(r"[^A-Za-z0-9_-]+").replace_all(key, "-");
    clean.trim_matches('-').to_owned()
}

/// The token sections of a DESIGN.md that a `tokens.css` can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Section {
    Colors,
    Typography,
    Rounded,
    Spacing,
    Motion,
}

/// One property of a typography or motion token, which has several.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Prop {
    key: &'static str,
    /// The end of the CSS name, as in `--text-body-size`.
    suffix: &'static str,
    wants: Wants,
}

const fn prop(key: &'static str, suffix: &'static str, wants: Wants) -> Prop {
    Prop { key, suffix, wants }
}

const TYPE_PROPS: &[Prop] = &[
    prop("fontFamily", "family", Wants::Family),
    prop("fontSize", "size", Wants::Length),
    prop("fontWeight", "weight", Wants::Weight),
    prop("lineHeight", "line-height", Wants::LineHeight),
    prop("letterSpacing", "letter-spacing", Wants::Length),
    prop("fontFeature", "feature", Wants::FontSettings),
    prop("fontVariation", "variation", Wants::FontSettings),
];

const MOTION_PROPS: &[Prop] = &[
    prop("duration", "duration", Wants::Duration),
    prop("delay", "delay", Wants::Duration),
    prop("timingFunction", "easing", Wants::Easing),
];

impl Section {
    const ALL: [Self; 5] = [
        Self::Colors,
        Self::Typography,
        Self::Rounded,
        Self::Spacing,
        Self::Motion,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Colors => "colors",
            Self::Typography => "typography",
            Self::Rounded => "rounded",
            Self::Spacing => "spacing",
            Self::Motion => "motion",
        }
    }

    /// The start of the CSS name, as in `--radius-md`.
    fn prefix(self) -> &'static str {
        match self {
            Self::Colors => "color",
            Self::Typography => "text",
            Self::Rounded => "radius",
            Self::Spacing => "spacing",
            Self::Motion => "motion",
        }
    }

    /// The properties of each token, or the value that a token is.
    fn shape(self) -> Result<&'static [Prop], Wants> {
        match self {
            Self::Colors => Err(Wants::Color),
            Self::Typography => Ok(TYPE_PROPS),
            Self::Rounded => Err(Wants::Length),
            Self::Spacing => Err(Wants::Spacing),
            Self::Motion => Ok(MOTION_PROPS),
        }
    }

    /// Whether a token here can be `var(--other)`. The spec lets a reference
    /// name any value, but its own tools follow one only between plain tokens.
    fn keeps_aliases(self) -> bool {
        self.shape().is_err()
    }
}
