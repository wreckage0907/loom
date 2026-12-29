//! `clap` derive definitions for the `loom` command surface. `docs/commands.md`
//! is the user-facing reference.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::core::artifact::Kind;

/// One CLI for owning HTML artifacts and design systems: a terminal menu,
/// browser visual truth, and a strict deterministic gate for coding agents.
#[derive(Debug, Parser)]
#[command(
    name = "loom",
    version,
    about = "Own your artifacts and design systems — terminal menu, browser visual truth, strict gate.",
    long_about = "loom keeps every design system in a global ~/.loom store. Run it bare in a \
                  terminal for the artifact menu, pipe it for a compact snapshot, or call the typed \
                  subcommands from an agent with --json and stable exit codes.",
    subcommand_required = false,
    arg_required_else_help = false
)]
pub struct Cli {
    /// Machine-readable JSON output (stable envelope, exit-code contract).
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// All systems with token count, age, source, and the bound marker. With
    /// `--kind` or `--project`, the artifact menu instead.
    List {
        /// List artifacts of this kind (`all`, `system`, `artboard`, `doc`, `diagram`, `other`).
        #[arg(long, value_parser = parse_kind_filter)]
        kind: Option<KindFilter>,
        /// Only artifacts for this project directory (implies `--kind all`).
        #[arg(long)]
        project: Option<PathBuf>,
    },

    /// Deep view: metadata, provenance, settings, rules, and live artifact status.
    Show {
        /// System slug (defaults to the bound system for the current directory).
        slug: Option<String>,
    },

    /// Agent index: rules, token names by role, recipes, and how to fetch the rest.
    #[command(
        long_about = "A short index of a system for an agent to read first: the description, the \
                      merged Do/Don't rules, every token name grouped by role, one line per \
                      page layout and component, and the commands that fetch the rest.\n\n\
                      `--a-{b,c}` stands for the names `--a-b` and `--a-c`. Fetch values with \
                      `--tokens <group>`, a recipe with `loom component <name>`."
    )]
    Context {
        /// System slug (defaults to the bound system for the current directory).
        slug: Option<String>,
        /// Print the values of these token groups, separated by commas (`spacing,color-text`).
        #[arg(
            long,
            value_name = "GROUP",
            value_delimiter = ',',
            conflicts_with = "full"
        )]
        tokens: Vec<String>,
        /// Print everything at once: all token data, settings, recipe details and artifacts.
        #[arg(long)]
        full: bool,
    },

    /// Open the style guide (or a single artifact file) in the browser.
    Open {
        /// System slug, stored artifact id (`<kind>/<name>`), or an `.html` file path.
        target: Option<String>,
        /// Generate/refresh the page but do not launch a viewer.
        #[arg(long)]
        no_open: bool,
        /// Re-render the style guide even when it looks fresh.
        #[arg(long)]
        regenerate: bool,
    },

    /// Open one side-by-side candidate comparison page.
    Gallery {
        /// Candidate system slugs (defaults to every installed system).
        slugs: Vec<String>,
        /// Render the page but do not launch a browser.
        #[arg(long)]
        no_open: bool,
        /// Write the gallery to this path instead of the cache directory.
        #[arg(long)]
        output: Option<PathBuf>,
    },

    /// Bind the current project (or --dir) to a system.
    Use {
        /// System slug to bind.
        slug: String,
        /// Directory to bind (defaults to the current working directory).
        #[arg(long)]
        dir: Option<PathBuf>,
    },

    /// Strict purity gate: token pools + YAML deterministic rules.
    Check {
        /// HTML artifact or standalone CSS file to check.
        file: PathBuf,
        /// Resolve tokens and rules from this system.
        #[arg(long)]
        system: Option<String>,
        /// Check against this tokens.css file directly.
        #[arg(long)]
        tokens: Option<PathBuf>,
        /// Preserve v0.1 leniency (zeros pass, local definitions trusted).
        #[arg(long, conflicts_with = "strict")]
        lenient: bool,
        /// Force strict mode regardless of system/global config.
        #[arg(long)]
        strict: bool,
    },

    /// Render the merged Do/Don't rules (read-only).
    Rules {
        /// System slug (defaults to the bound system, else global + builtin).
        slug: Option<String>,
    },

    /// Harvest tokens from a URL, a codebase, or a saved harvest JSON.
    Extract {
        /// Site URL or code path (not needed with --from-harvest or --print-harvester).
        #[arg(required_unless_present_any = ["from_harvest", "print_harvester"])]
        source: Option<String>,
        /// Target system slug.
        #[arg(long)]
        slug: Option<String>,
        /// Harvest/dark-merge the dark colour scheme.
        #[arg(long)]
        dark: bool,
        /// Force codebase extraction even when `source` does not exist yet.
        #[arg(long)]
        code: bool,
        /// Build tokens from a harvest JSON file, or `-` for stdin (from any browser tool).
        #[arg(long)]
        from_harvest: Option<PathBuf>,
        /// Print the in-page harvester script, to run in a browser tool other than agent-browser.
        #[arg(long, conflicts_with_all = ["source", "slug", "dark", "code", "from_harvest", "viewport", "wait"])]
        print_harvester: bool,
        /// Browser viewport as `WIDTHxHEIGHT` (extract from URL only).
        #[arg(long)]
        viewport: Option<String>,
        /// Extra milliseconds to wait after network idle (extract from URL only).
        #[arg(long)]
        wait: Option<u64>,
    },

    /// Create a starter system: light and dark tokens, page layouts and a style guide.
    Init {
        /// System slug (defaults to a slug derived from the current directory).
        slug: Option<String>,
        /// Human-readable system name.
        #[arg(long)]
        name: Option<String>,
        /// Short description shown in `loom list`.
        #[arg(long)]
        description: Option<String>,
    },

    /// Copy a DESIGN.md, a token file, or a legacy design system into the loom store.
    #[command(
        long_about = "Make a system from files that already exist. The source is never modified.\n\n\
                      DESIGN.md: its YAML becomes tokens.css, `light` and `dark` color groups \
                      become themes, and the Do's and Don'ts become guidance rules. What has no \
                      place in loom is listed. For one on the web, run \
                      `curl -fsSL <raw-url> | loom import -`.\n\n\
                      tokens.css, or a folder that has one: copied as it is."
    )]
    Import {
        /// DESIGN.md (`-` reads stdin), tokens.css, token directory, or legacy
        /// `~/.design-studio/<name>` directory.
        path: PathBuf,
        /// Target system slug (defaults to the source name).
        #[arg(long)]
        slug: Option<String>,
        /// Human-readable system name.
        #[arg(long)]
        name: Option<String>,
    },

    /// Print a system in a format that other tools read.
    #[command(
        long_about = "Print a system to stdout in a format that other tools read. loom never \
                      writes the file into a project: redirect the output where you want it.\n\n\
                      design-md: a DESIGN.md (https://github.com/google-labs-code/design.md, \
                      version alpha) with the tokens as YAML and the rules as Do's and Don'ts. \
                      Tokens that the format cannot hold are in the prose, and stderr lists them."
    )]
    Export {
        /// System slug (defaults to the bound system for the current directory).
        slug: Option<String>,
        /// What to print.
        #[arg(long, value_enum)]
        format: ExportFormat,
    },

    /// Rename a system slug, or a CSS custom property when `old` starts with `--`.
    Rename {
        /// Old system slug, or token name such as `--color-primary`.
        #[arg(allow_hyphen_values = true)]
        old: String,
        /// New system slug, or token name such as `--color-brand`.
        #[arg(allow_hyphen_values = true)]
        new: String,
        /// System to rename a token in (defaults to the bound system).
        #[arg(long)]
        system: Option<String>,
        /// Treat `old`/`new` as token names.
        #[arg(long)]
        token: bool,
    },

    /// Non-destructive re-extract delta (three-way when a baseline harvest exists).
    Diff {
        /// System slug (defaults to the bound system).
        slug: Option<String>,
        /// Fresh tokens from a DESIGN.md (`-` reads stdin), a tokens.css file/directory,
        /// harvest JSON, or URL.
        #[arg(long)]
        fresh: Option<String>,
        /// Fresh tokens from a saved harvest JSON file.
        #[arg(long)]
        from_harvest: Option<PathBuf>,
        /// Apply the merged token set (human overrides always win).
        #[arg(long)]
        apply: bool,
        /// Write the `RE-MELT.md` audit to the system directory.
        #[arg(long)]
        write_audit: bool,
    },

    /// Create an artifact: an artboard, doc, diagram, or other page.
    #[command(
        long_about = "Create a stored artifact under ~/.loom/artifacts/<kind>/ with a \
                            YAML sidecar (title, kind, label, project, system, created).\n\n\
                            artboard: scaffold from a system's tokens and recipes (the system \
                            comes from --system, LOOM_SYSTEM, or the project binding).\n\
                            doc: render markdown from --from <file.md> (or `-` for stdin).\n\
                            diagram, other: a blank page, or copy --from <page.html>. \
                            `other` needs --label.\n\n\
                            The project defaults to the git root of the current directory."
    )]
    New(NewArgs),

    /// List a system's component recipes, or print one (`--css`/`--html` for raw files).
    #[command(
        long_about = "Component recipes are plain HTML/CSS copies of a system's real \
                      components and page layouts, built only from its tokens. With no name, \
                      list them; with a name, print one recipe. `--css` with no name prints \
                      every recipe's CSS as one bundle to paste into an artifact's <style>."
    )]
    Component {
        /// Component name (omit to list every recipe).
        name: Option<String>,
        /// System slug (defaults to the bound system).
        #[arg(long)]
        system: Option<String>,
        /// Print only the recipe CSS (the whole bundle when no name is given).
        #[arg(long, conflicts_with = "html")]
        css: bool,
        /// Print only the specimen HTML.
        #[arg(long, requires = "name")]
        html: bool,
    },

    /// Health check: config schemas, systems, bindings, and external tools.
    Doctor,

    /// Print a shell completion script.
    Completions {
        /// Shell to generate completions for.
        shell: clap_complete::Shell,
    },
}

/// Arguments for `loom new`.
#[derive(Debug, Args)]
pub struct NewArgs {
    /// Artifact kind: artboard, doc, diagram, or other.
    #[arg(value_parser = parse_stored_kind)]
    pub kind: Kind,
    /// Artifact name (no extension; letters, digits, `-`, `_`).
    pub name: String,
    /// Title (defaults to the page's <title>, else a title-cased name).
    #[arg(long)]
    pub title: Option<String>,
    /// Design system the page is built from and gated against.
    #[arg(long)]
    pub system: Option<String>,
    /// Category label for `other` artifacts (for example `moodboard`).
    #[arg(long)]
    pub label: Option<String>,
    /// Source: markdown for `doc`, an HTML page for the other kinds (`-` reads stdin).
    #[arg(long)]
    pub from: Option<PathBuf>,
    /// Project directory to file the artifact under (defaults to the git root of the cwd).
    #[arg(long, conflicts_with = "no_project")]
    pub project: Option<PathBuf>,
    /// Do not record a project.
    #[arg(long)]
    pub no_project: bool,
    /// Replace an existing artifact with the same kind and name.
    #[arg(long)]
    pub force: bool,
    /// Open the artifact in the browser.
    #[arg(long)]
    pub open: bool,
}

/// `--format` for `loom export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    DesignMd,
}

/// `--kind` filter for `loom list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    Only(Kind),
}

fn kind_names() -> String {
    Kind::ALL
        .iter()
        .map(|kind| kind.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn parse_kind_filter(text: &str) -> Result<KindFilter, String> {
    if text == "all" {
        return Ok(KindFilter::All);
    }
    Kind::parse(text)
        .map(KindFilter::Only)
        .ok_or_else(|| format!("expected `all` or one of: {}", kind_names()))
}

fn parse_stored_kind(text: &str) -> Result<Kind, String> {
    match Kind::parse(text) {
        Some(Kind::System) => {
            Err("design systems are made with `loom init` or `loom extract`".to_string())
        }
        Some(kind) => Ok(kind),
        None => Err("expected one of: artboard, doc, diagram, other".to_string()),
    }
}
