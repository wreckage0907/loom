//! Open a page in the OS default browser.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{LoomError, Result};

fn launch_error(program: &str, message: impl Into<String>) -> LoomError {
    LoomError::external_tool(
        program,
        message,
        "Open the file by hand, or check that your desktop has a default browser.",
    )
}

/// Open an HTML file or URL in the OS default browser.
pub fn open(target: &Path) -> Result<()> {
    let (program, args): (&str, Vec<OsString>) = if cfg!(target_os = "macos") {
        ("open", vec![target.as_os_str().to_os_string()])
    } else if cfg!(target_os = "windows") {
        (
            "cmd",
            vec![
                OsString::from("/C"),
                OsString::from("start"),
                OsString::from(""),
                target.as_os_str().to_os_string(),
            ],
        )
    } else {
        ("xdg-open", vec![target.as_os_str().to_os_string()])
    };

    // Silence the launcher so it can never draw over the menu's screen.
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| launch_error(program, format!("could not run `{program}`: {error}")))?;

    if !status.success() {
        return Err(launch_error(
            program,
            format!(
                "`{program}` exited with {status} while opening {}",
                target.display()
            ),
        ));
    }
    Ok(())
}
