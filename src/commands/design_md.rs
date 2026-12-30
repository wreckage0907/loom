//! A DESIGN.md as the source of `loom import` and `loom diff`.

use std::path::{Path, PathBuf};

use crate::core::design_md::{read, DesignDoc, Note};
use crate::error::{LoomError, Result};

use super::common;

/// How many names one line lists.
const MAX_NAMES: usize = 6;

pub(crate) struct DesignFile {
    /// The file as it is, to compare the next version with.
    pub text: String,
    pub doc: DesignDoc,
}

/// The DESIGN.md that an argument stands for: `-` for stdin, a markdown file, or
/// a folder that holds one and no `tokens.css`.
pub(crate) fn find(path: &Path) -> Option<PathBuf> {
    if path == Path::new("-") {
        return Some(path.to_path_buf());
    }
    if path.is_dir() {
        let has_tokens = ["tokens.css", "design-system/tokens.css"]
            .iter()
            .any(|name| path.join(name).is_file());
        let mut files = ["DESIGN.md", "design.md"]
            .map(|name| path.join(name))
            .into_iter();
        return files.find(|file| !has_tokens && file.is_file());
    }
    let markdown = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    });
    (markdown && path.is_file()).then(|| path.to_path_buf())
}

/// Read what [`find`] found.
pub(crate) fn load(path: &Path) -> Result<DesignFile> {
    if path == Path::new("-") {
        return parse(common::read_stdin()?, "stdin");
    }
    let text = common::read_text(path, "DESIGN.md")?;
    parse(text, &path.display().to_string())
}

pub(crate) fn parse(text: String, origin: &str) -> Result<DesignFile> {
    let doc = read(&text)
        .map_err(|why| LoomError::config(format!("{origin}: {}", why.message), why.fix))?;
    Ok(DesignFile { text, doc })
}

pub(crate) fn is_url(text: &str) -> bool {
    ["https://", "http://"]
        .iter()
        .any(|scheme| text.starts_with(scheme))
}

/// Loom has no HTTP client, so another program has to fetch the file.
pub(crate) fn download_first(url: &str, command: &str) -> LoomError {
    let url = url.replace('\'', "%27");
    LoomError::usage(
        "loom does not download a DESIGN.md",
        format!("Run `curl -fsSL '{url}' | loom {command}` with the raw URL of the file."),
    )
}

/// Tell a person what did not come through, one line per reason. The full list
/// is in the `--json` output.
pub(crate) fn print_notes(notes: &[Note]) {
    if notes.is_empty() {
        return;
    }
    let mut reasons: Vec<(&str, Vec<&str>)> = Vec::new();
    for note in notes {
        match reasons
            .iter_mut()
            .find(|(reason, _)| *reason == note.reason)
        {
            Some((_, paths)) => paths.push(&note.path),
            None => reasons.push((&note.reason, vec![&note.path])),
        }
    }
    anstream::eprintln!("notes:");
    for (reason, paths) in reasons {
        anstream::eprintln!("  {}: {reason}", some_names(&paths));
    }
}

/// The first names of a list, and how many more there are.
pub(crate) fn some_names<S: AsRef<str>>(names: &[S]) -> String {
    let shown: Vec<&str> = names.iter().take(MAX_NAMES).map(AsRef::as_ref).collect();
    let more = match names.len().saturating_sub(MAX_NAMES) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{}{more}", shown.join(", "))
}
