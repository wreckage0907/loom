//! Command implementations and top-level dispatch.

pub(crate) mod bare;
pub(crate) mod check;
pub(crate) mod common;
pub(crate) mod completions;
pub(crate) mod component;
pub(crate) mod context;
pub(crate) mod design_md;
pub(crate) mod diff;
pub(crate) mod doctor;
pub(crate) mod export;
pub(crate) mod extract;
pub(crate) mod gallery;
pub(crate) mod import;
pub(crate) mod init;
pub(crate) mod list;
pub(crate) mod new;
pub(crate) mod open;
pub(crate) mod rename;
pub(crate) mod rules;
pub(crate) mod show;
pub(crate) mod use_cmd;

use crate::cli::{Cli, Command};
use crate::error::{exit_code, Result};
use crate::store::LoomStore;

/// What the binary should do after a command finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Everything succeeded; exit 0.
    Success,
    /// The command already printed its full payload; exit with this code and do
    /// not print a second error object (important for `check --json`).
    Exit(u8),
}

/// Dispatch a parsed CLI invocation.
pub fn run(cli: Cli) -> Result<Outcome> {
    let store = LoomStore::open_default()?;
    let json = cli.json;

    let Some(command) = cli.command else {
        return bare::run(&store, json);
    };

    match command {
        Command::List { kind, project } => {
            list::run(&store, kind, project.as_deref(), json).map(|()| Outcome::Success)
        }
        Command::Show { slug } => {
            show::run(&store, slug.as_deref(), json).map(|()| Outcome::Success)
        }
        Command::Context { slug, tokens, full } => {
            let view = context::View::from_flags(tokens, full);
            context::run(&store, slug.as_deref(), &view, json).map(|()| Outcome::Success)
        }
        Command::Open {
            target,
            no_open,
            regenerate,
        } => open::run(&store, target.as_deref(), no_open, regenerate, json)
            .map(|()| Outcome::Success),
        Command::Gallery {
            slugs,
            no_open,
            output,
        } => gallery::run(&store, &slugs, no_open, output.as_deref(), json)
            .map(|()| Outcome::Success),
        Command::Use { slug, dir } => {
            use_cmd::run(&store, &slug, dir.as_deref(), json).map(|()| Outcome::Success)
        }
        Command::Check {
            file,
            system,
            tokens,
            lenient,
            strict,
        } => check::run(
            &store,
            &file,
            system.as_deref(),
            tokens.as_deref(),
            lenient,
            strict,
            json,
        )
        .map(|ok| {
            if ok {
                Outcome::Success
            } else {
                Outcome::Exit(exit_code::VIOLATION)
            }
        }),
        Command::Rules { slug } => {
            rules::run(&store, slug.as_deref(), json).map(|()| Outcome::Success)
        }
        Command::Extract {
            source,
            slug,
            dark,
            code,
            from_harvest,
            print_harvester,
            viewport,
            wait,
        } => extract::run(
            &store,
            extract::ExtractRequest {
                source: source.unwrap_or_default(),
                slug,
                dark,
                code,
                from_harvest,
                print_harvester,
                viewport,
                wait,
            },
            json,
        )
        .map(|()| Outcome::Success),
        Command::Init {
            slug,
            name,
            description,
        } => init::run(
            &store,
            slug.as_deref(),
            name.as_deref(),
            description.as_deref(),
            json,
        )
        .map(|()| Outcome::Success),
        Command::Import { path, slug, name } => {
            import::run(&store, &path, slug.as_deref(), name.as_deref(), json)
                .map(|()| Outcome::Success)
        }
        Command::Export { slug, format } => {
            export::run(&store, slug.as_deref(), format, json).map(|()| Outcome::Success)
        }
        Command::Rename {
            old,
            new,
            system,
            token,
        } => rename::run(&store, &old, &new, system.as_deref(), token, json)
            .map(|()| Outcome::Success),
        Command::Diff {
            slug,
            fresh,
            from_harvest,
            apply,
            write_audit,
        } => diff::run(
            &store,
            slug.as_deref(),
            fresh.as_deref(),
            from_harvest.as_deref(),
            apply,
            write_audit,
            json,
        )
        .map(|()| Outcome::Success),
        Command::New(args) => new::run(&store, &args, json).map(|()| Outcome::Success),
        Command::Component {
            name,
            system,
            css,
            html,
        } => component::run(
            &store,
            name.as_deref(),
            system.as_deref(),
            component::Part::from_flags(css, html),
            json,
        )
        .map(|()| Outcome::Success),
        Command::Doctor => doctor::run(&store, json).map(|code| {
            if code == exit_code::OK {
                Outcome::Success
            } else {
                Outcome::Exit(code)
            }
        }),
        Command::Completions { shell } => completions::run(shell).map(|()| Outcome::Success),
    }
}
