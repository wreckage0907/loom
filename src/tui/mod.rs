//! The artifact menu behind bare `loom`.
//!
//! [`run_menu`] owns the terminal for as long as the menu is up and restores
//! it on every exit path, including errors and Ctrl+C. Opening an artifact
//! does not close the menu: the caller's `open` callback runs, and its result
//! shows on the search line.

pub mod app;
pub mod ui;

pub use app::{Action, Category, Menu, Pane};

use std::io::IsTerminal;

use crossterm::event::{self, Event, KeyEventKind};
use ratatui::DefaultTerminal;

use crate::catalog::Entry;
use crate::error::{LoomError, Result};

/// Restores the terminal when dropped, whichever way the menu exits.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// Run the menu until the user quits. `open` is called for each Enter and
/// returns the status text to show; an error is shown instead of exiting.
pub fn run_menu(mut menu: Menu, open: &mut dyn FnMut(&Entry) -> Result<String>) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        return Err(LoomError::usage(
            "the menu needs a terminal",
            "Run `loom list --kind all` for a plain listing, or add `--json`.",
        ));
    }

    let theme = ui::Theme::detect();
    let mut terminal = init_terminal()?;
    let guard = TerminalGuard;

    loop {
        terminal
            .draw(|frame| ui::render(frame, &menu, &theme))
            .map_err(|source| {
                LoomError::io(
                    "could not draw the menu",
                    "Run `loom list --kind all` instead.",
                    source,
                )
            })?;

        match event::read() {
            Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                match menu.handle_key(key) {
                    Some(Action::Quit) => break,
                    Some(Action::Open(index)) => {
                        let status = match menu.entries.get(index).map(&mut *open) {
                            Some(Ok(status)) => status,
                            Some(Err(error)) => format!("error: {error}"),
                            None => String::new(),
                        };
                        menu.status = Some(status);
                    }
                    None => {}
                }
            }
            // Resize and other events simply trigger another draw.
            Ok(_) => {}
            Err(source) => {
                return Err(LoomError::io(
                    "could not read a key from the terminal",
                    "Run `loom list --kind all` instead.",
                    source,
                ));
            }
        }
    }

    drop(guard);
    Ok(())
}

fn init_terminal() -> Result<DefaultTerminal> {
    ratatui::try_init().map_err(|source| {
        LoomError::io(
            "could not start the menu",
            "Run `loom list --kind all` for a plain listing, or add `--json`.",
            source,
        )
    })
}
