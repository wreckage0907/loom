//! `loom completions <shell>` — emit a shell completion script.

use std::io;

use clap::CommandFactory;
use clap_complete::{generate, Shell};

use crate::cli::Cli;
use crate::error::Result;

pub(crate) fn run(shell: Shell) -> Result<()> {
    let mut command = Cli::command();
    generate(shell, &mut command, "loom", &mut io::stdout());
    Ok(())
}
