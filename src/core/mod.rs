#![deny(clippy::print_stdout, clippy::print_stderr)]

/// A `&'static Regex` compiled once, on first use. Only literal patterns are
/// accepted, so a bad pattern is a bug every test that reaches it will hit.
macro_rules! static_regex {
    ($pattern:literal) => {{
        static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        RE.get_or_init(|| $crate::core::compile_static_regex($pattern))
    }};
}

/// The one place a static pattern is compiled. `static_regex!` only passes
/// literals, so this cannot fail on user input.
#[allow(clippy::expect_used)]
#[doc(hidden)]
pub fn compile_static_regex(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).expect("static regex literal compiles")
}

pub mod aggregate;
pub mod artifact;
pub mod code_extract;
pub mod components;
pub mod conformance;
pub mod css_lexer;
pub mod design_md;
pub mod diff;
pub mod fuzzy;
pub mod gallery;
pub mod names;
pub mod normalize;
pub mod styleguide;
pub mod token_index;
pub mod tokens;
