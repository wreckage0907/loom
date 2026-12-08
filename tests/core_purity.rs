//! Structural purity guard for `src/core`.
//!
//! `scripts/hygiene.sh` is the fast, line-based check that runs on every
//! commit. This test is the structural guard: it parses every file under
//! `src/core/`, flattens grouped and multiline `use` trees, rejects risky
//! globs and aliases, and checks every path. Comments and string literals are
//! ignored by the parser.
//!
//! The policy is conservative: `src/core` may not alias `std`, `crate`,
//! `std::time`, `chrono`, `Utc`, `Local`, `Instant` or any banned module.
//! Aliases of allowed modules are fine. `syn` does not visit paths inside
//! macro token streams, so the line-based regex and review remain part of
//! that edge.

// Test helpers fail loudly by design; the no-panic lints guard shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};
use syn::{ItemUse, Path as SynPath, UseTree};

const BANNED_PREFIXES: &[&str] = &[
    "std::fs",
    "std::env",
    "std::process",
    "std::net",
    "std::thread",
    "std::io",
    "std::os",
    "crossterm",
    "ratatui",
    "clap",
    "crate::store",
    "crate::commands",
    "crate::tui",
    "crate::output",
    "crate::harvest",
    "crate::cli",
    "crate::browser",
    "crate::catalog",
];

const BANNED_SUFFIXES: &[&str] = &["SystemTime", "Utc::now", "Local::now", "Instant::now"];

fn is_banned(path: &str) -> bool {
    BANNED_PREFIXES
        .iter()
        .any(|banned| path == *banned || path.starts_with(&format!("{banned}::")))
        || BANNED_SUFFIXES
            .iter()
            .any(|banned| path == *banned || path.ends_with(&format!("::{banned}")))
}

fn is_risky_glob(root: &str) -> bool {
    root == "std" || root == "crate" || is_banned(root)
}

fn is_risky_alias_target(target: &str) -> bool {
    is_banned(target)
        || matches!(target, "std" | "crate" | "self" | "std::time" | "chrono")
        || target.ends_with("::Utc")
        || target.ends_with("::Local")
        || target.ends_with("::Instant")
}

fn join(prefix: &[String]) -> String {
    prefix.join("::")
}

fn read_use(tree: &UseTree, prefix: &mut Vec<String>, out: &mut Vec<(String, Option<String>)>) {
    match tree {
        UseTree::Path(node) => {
            prefix.push(node.ident.to_string());
            read_use(&node.tree, prefix, out);
            prefix.pop();
        }
        UseTree::Name(node) => {
            prefix.push(node.ident.to_string());
            out.push((join(prefix), None));
            prefix.pop();
        }
        UseTree::Rename(node) => {
            prefix.push(node.ident.to_string());
            out.push((join(prefix), Some(node.rename.to_string())));
            prefix.pop();
        }
        UseTree::Glob(_) => {
            out.push((join(prefix), Some("*".to_string())));
        }
        UseTree::Group(group) => {
            for item in &group.items {
                read_use(item, prefix, out);
            }
        }
    }
}

#[derive(Default)]
struct Purity {
    hits: Vec<String>,
}

impl Purity {
    fn record(&mut self, path: String) {
        self.hits.push(path);
    }

    fn absorb_use(&mut self, item: &ItemUse) {
        let mut entries = Vec::new();
        read_use(&item.tree, &mut Vec::new(), &mut entries);
        for (full, alias) in entries {
            if is_banned(&full) {
                self.record(full);
                continue;
            }
            match alias.as_deref() {
                Some("*") => {
                    if is_risky_glob(&full) {
                        self.record(format!("{full}::*"));
                    }
                }
                Some(name) if name != "_" && is_risky_alias_target(&full) => {
                    self.record(format!("{full} as {name}"));
                }
                _ => {}
            }
        }
    }
}

impl Visit<'_> for Purity {
    fn visit_path(&mut self, path: &SynPath) {
        let text = path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>()
            .join("::");
        if is_banned(&text) {
            self.record(text);
        }
        visit::visit_path(self, path);
    }

    fn visit_item_use(&mut self, item: &ItemUse) {
        self.absorb_use(item);
        visit::visit_item_use(self, item);
    }

    fn visit_item_extern_crate(&mut self, item: &syn::ItemExternCrate) {
        let name = item.ident.to_string();
        if is_risky_alias_target(&name) || is_banned(&name) {
            match &item.rename {
                Some((_, alias)) => self.record(format!("extern crate {name} as {alias}")),
                None => self.record(format!("extern crate {name}")),
            }
        }
        visit::visit_item_extern_crate(self, item);
    }

    fn visit_item_mod(&mut self, item: &syn::ItemMod) {
        for attr in &item.attrs {
            if attr.path().is_ident("path") {
                self.record(format!("#[path] on mod {}", item.ident));
            } else if attr.path().is_ident("cfg_attr") {
                self.record(format!("#[cfg_attr] on mod {}", item.ident));
            }
        }
        visit::visit_item_mod(self, item);
    }

    fn visit_macro(&mut self, mac: &syn::Macro) {
        if mac.path.is_ident("include") {
            self.record("include!".to_string());
        }
        visit::visit_macro(self, mac);
    }
}

fn hits_for(source: &str) -> Vec<String> {
    let file = syn::parse_file(source).expect("fixture parses");
    let mut purity = Purity::default();
    purity.visit_file(&file);
    purity.hits
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read core source directory") {
        let path = entry.expect("read core source entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn core_imports_and_paths_stay_pure() {
    assert!(hits_for("use std::{\n    fs,\n    env,\n};").contains(&"std::fs".to_string()));
    assert!(
        hits_for("fn f() { let _ = std::io::stdout(); }").contains(&"std::io::stdout".to_string())
    );
    assert!(
        hits_for("use std as s;\nfn f() { let _ = s::io::stdout(); }")
            .contains(&"std as s".to_string())
    );
    assert!(
        hits_for("use std::time as t;\nfn f() { let _ = t::Instant::now(); }")
            .contains(&"std::time as t".to_string())
    );
    assert!(
        hits_for("use chrono::Utc as U;\nfn f() { let _ = U::now(); }")
            .contains(&"chrono::Utc as U".to_string())
    );
    assert!(hits_for("use crate::store as s;\nfn f() { s::load(); }")
        .contains(&"crate::store".to_string()));
    assert!(hits_for("use std::*;").contains(&"std::*".to_string()));
    assert!(hits_for("use std as s;\nuse s::*;").contains(&"std as s".to_string()));
    assert!(
        hits_for("use crate::config as cfg;\nmod inner { use std::fs as cfg; }")
            .contains(&"std::fs".to_string())
    );
    assert!(
        hits_for("extern crate std as s;\nfn f() { let _ = s::io::stdout(); }")
            .contains(&"extern crate std as s".to_string())
    );
    assert!(
        hits_for("extern crate self as c;\nfn f() { c::store::load(); }")
            .contains(&"extern crate self as c".to_string())
    );
    assert!(hits_for("#[path = \"../dirty.rs\"] mod dirty;")
        .contains(&"#[path] on mod dirty".to_string()));
    assert!(
        hits_for("#[cfg_attr(feature = \"x\", path = \"../dirty.rs\")] mod dirty;")
            .contains(&"#[cfg_attr] on mod dirty".to_string())
    );
    assert!(hits_for("fn f() { include!(\"../dirty.rs\"); }").contains(&"include!".to_string()));
    assert!(hits_for("// std::fs is banned here\nconst S: &str = \"std::fs\";").is_empty());

    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/core");
    let mut files = Vec::new();
    rust_files(&core, &mut files);
    assert!(
        !files.is_empty(),
        "no core sources found under {}",
        core.display()
    );

    let mut failures = Vec::new();
    for file in &files {
        let source = fs::read_to_string(file).expect("read core source");
        let parsed = syn::parse_file(&source).expect("parse core source");
        let mut purity = Purity::default();
        purity.visit_file(&parsed);
        if !purity.hits.is_empty() {
            failures.push(format!("{}: {}", file.display(), purity.hits.join(", ")));
        }
    }

    assert!(
        failures.is_empty(),
        "src/core must stay pure; banned imports/paths:\n{}",
        failures.join("\n")
    );
}
