//! Thin binary entry point: parse, dispatch, map errors to exit codes.

use std::env;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::Parser;
use loom::cli::Cli;
use loom::commands::{self, Outcome};
use loom::error::{exit_code, LoomError};
use loom::output;

fn main() -> ExitCode {
    // `--json` may appear after the subcommand; clap's parse error path still
    // needs to know whether to emit a machine-readable envelope.
    let json_requested = env::args().any(|arg| arg == "--json");

    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            return match error.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    use std::io::Write as _;
                    let rendered = error.to_string();
                    let _ = std::io::stdout().write_all(rendered.as_bytes());
                    ExitCode::SUCCESS
                }
                _ => {
                    let fix = "run 'loom --help' or 'loom <command> --help'";
                    if json_requested {
                        let loom_error =
                            LoomError::usage(error.to_string().trim().to_string(), fix);
                        let _ = output::print_error(&loom_error, true);
                    } else {
                        eprint!("{error}");
                        eprintln!("fix: {fix}");
                    }
                    ExitCode::from(exit_code::USAGE_OR_CONFIG)
                }
            };
        }
    };

    let json = cli.json;
    match commands::run(cli) {
        Ok(Outcome::Success) => ExitCode::SUCCESS,
        Ok(Outcome::Exit(code)) => ExitCode::from(code),
        Err(error) => {
            let _ = output::print_error(&error, json);
            error.to_exit_code()
        }
    }
}
