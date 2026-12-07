//! `agent-browser` orchestration for `loom extract`.
//!
//! The in-page harvester (`harvest/dom-tokens.js`) is embedded at compile time
//! and piped to `agent-browser eval --stdin`. A [`BrowserSessionGuard`] makes
//! sure the named browser session is closed **even when a mid-run command
//! fails**, so a failed harvest never leaks a session.
//!
//! The harvester is plain in-page JavaScript, so any other browser tool can
//! run it too: `loom extract --print-harvester` prints it and
//! `loom extract --from-harvest -` reads the result from stdin.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::error::{LoomError, Result};

/// The browser-injected harvester, embedded so a `loom` binary is portable.
pub const DOM_TOKENS_JS: &str = include_str!("../harvest/dom-tokens.js");

pub const DEFAULT_SESSION_ID: &str = "loom";
pub const DEFAULT_AGENT_BROWSER_BIN: &str = "agent-browser";

/// The route that needs no agent-browser at all, shared by every fix hint.
const ANY_BROWSER_ROUTE: &str = "or run the script from `loom extract --print-harvester` in any browser and pipe its JSON to `loom extract --from-harvest - --slug <slug>`";

fn missing_fix() -> String {
    format!(
        "Install agent-browser (`npm install -g agent-browser && agent-browser install`), {ANY_BROWSER_ROUTE}."
    )
}

fn failed_fix() -> String {
    format!("Retry, add `--wait <ms>` for slow pages, {ANY_BROWSER_ROUTE}.")
}

/// What a live harvest produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Harvested {
    /// The harvester's JSON, with any double encoding removed.
    pub json: String,
    /// Why the requested screenshot was not saved. A screenshot is provenance
    /// only, so its failure never fails the harvest.
    pub screenshot_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarvestOptions {
    pub url: String,
    /// Emulate a dark colour scheme before harvesting.
    pub dark: bool,
    /// Optional browser viewport `(width, height)`.
    pub viewport: Option<(u32, u32)>,
    /// Extra milliseconds to wait after the page reaches network idle.
    pub wait_ms: Option<u64>,
    /// Where to save the provenance screenshot, if requested.
    pub screenshot_path: Option<PathBuf>,
    pub session_id: String,
    pub bin: String,
}

impl Default for HarvestOptions {
    fn default() -> Self {
        Self {
            url: String::new(),
            dark: false,
            viewport: None,
            wait_ms: None,
            screenshot_path: None,
            session_id: DEFAULT_SESSION_ID.to_string(),
            bin: DEFAULT_AGENT_BROWSER_BIN.to_string(),
        }
    }
}

impl HarvestOptions {
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            ..Self::default()
        }
    }

    fn resolved_bin(&self) -> &str {
        if self.bin.trim().is_empty() {
            DEFAULT_AGENT_BROWSER_BIN
        } else {
            self.bin.as_str()
        }
    }

    fn resolved_session(&self) -> &str {
        if self.session_id.trim().is_empty() {
            DEFAULT_SESSION_ID
        } else {
            self.session_id.as_str()
        }
    }
}

/// Closes an `agent-browser` session on drop.
///
/// The guard is created before the first command that can create the session,
/// so every early return (open failure, eval failure, …) still runs
/// `agent-browser --session <id> close`.
#[must_use = "the guard must stay in scope until the browser session is done"]
pub struct BrowserSessionGuard {
    bin: String,
    session_id: String,
    closed: bool,
}

impl BrowserSessionGuard {
    pub fn new(bin: impl Into<String>, session_id: impl Into<String>) -> Self {
        Self {
            bin: bin.into(),
            session_id: session_id.into(),
            closed: false,
        }
    }

    /// Close the session immediately (idempotent). Errors are deliberately
    /// ignored: a failed close must never shadow the original command error.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let _ = Command::new(&self.bin)
            .arg("--session")
            .arg(&self.session_id)
            .arg("close")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

impl Drop for BrowserSessionGuard {
    fn drop(&mut self) {
        self.close();
    }
}

fn external_error(bin: &str, message: impl Into<String>) -> LoomError {
    let message = message.into();
    LoomError::external_tool(
        "agent-browser",
        format!("{message} (tried `{bin}`)"),
        failed_fix(),
    )
}

fn missing_error(bin: &str, message: impl Into<String>) -> LoomError {
    let message = message.into();
    LoomError::external_tool(
        "agent-browser",
        format!("{message} (tried `{bin}`)"),
        missing_fix(),
    )
}

fn spawn_error(bin: &str, what: &str, error: &std::io::Error) -> LoomError {
    if error.kind() == ErrorKind::NotFound {
        missing_error(bin, "agent-browser is not installed or not on PATH")
    } else {
        external_error(bin, format!("could not run {what}: {error}"))
    }
}

/// Run an `agent-browser` subcommand in a named session and return stdout.
fn run_agent_browser(bin: &str, session_id: &str, args: &[String]) -> Result<String> {
    let output = Command::new(bin)
        .arg("--session")
        .arg(session_id)
        .args(args)
        .output()
        .map_err(|error| spawn_error(bin, "agent-browser", &error))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        let detail = if stderr.is_empty() {
            String::new()
        } else {
            format!(": {stderr}")
        };
        return Err(external_error(
            bin,
            format!(
                "`agent-browser {}` failed ({}){detail}",
                args.first().map(String::as_str).unwrap_or("command"),
                output.status
            ),
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_eval(bin: &str, session_id: &str, script: &str) -> Result<String> {
    let mut child = Command::new(bin)
        .arg("--session")
        .arg(session_id)
        .args(["eval", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| spawn_error(bin, "agent-browser eval", &error))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(script.as_bytes()).map_err(|error| {
            external_error(
                bin,
                format!("could not pipe harvester to agent-browser: {error}"),
            )
        })?;
    }

    let output = child.wait_with_output().map_err(|error| {
        external_error(
            bin,
            format!("could not read agent-browser eval output: {error}"),
        )
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(external_error(
            bin,
            format!(
                "agent-browser eval failed ({}): {}",
                output.status,
                stderr.trim()
            ),
        ));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Harvest computed styles from a live URL.
///
/// Returns the harvester's JSON (with any double encoding removed) and, when a
/// screenshot was requested but could not be saved, why. The browser session
/// is always closed before returning.
pub fn harvest_url(opts: &HarvestOptions) -> Result<Harvested> {
    let bin = opts.resolved_bin();
    let session_id = opts.resolved_session();

    check_binary_available(bin)?;
    let _guard = BrowserSessionGuard::new(bin, session_id);

    run_agent_browser(bin, session_id, &["open".to_string(), opts.url.clone()])?;

    if let Some((width, height)) = opts.viewport {
        run_agent_browser(
            bin,
            session_id,
            &[
                "set".to_string(),
                "viewport".to_string(),
                width.to_string(),
                height.to_string(),
            ],
        )?;
    }

    if opts.dark {
        run_agent_browser(
            bin,
            session_id,
            &["set".to_string(), "media".to_string(), "dark".to_string()],
        )?;
    }

    run_agent_browser(
        bin,
        session_id,
        &[
            "wait".to_string(),
            "--load".to_string(),
            "networkidle".to_string(),
        ],
    )?;

    if let Some(wait_ms) = opts.wait_ms {
        run_agent_browser(bin, session_id, &["wait".to_string(), wait_ms.to_string()])?;
    }

    let screenshot_error = opts
        .screenshot_path
        .as_ref()
        .and_then(|path| save_screenshot(bin, session_id, path).err());

    let raw = run_eval(bin, session_id, DOM_TOKENS_JS)?;
    Ok(Harvested {
        json: parse_eval_output(&raw)?,
        screenshot_error,
    })
}

/// Save the page screenshot, creating its folder first: agent-browser does
/// not create missing parent directories.
fn save_screenshot(
    bin: &str,
    session_id: &str,
    path: &std::path::Path,
) -> std::result::Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    run_agent_browser(
        bin,
        session_id,
        &[
            "screenshot".to_string(),
            path.to_string_lossy().into_owned(),
        ],
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

/// Normalise `agent-browser eval` stdout.
///
/// Depending on the returned value, the CLI prints either a pretty JSON object
/// or a JSON-encoded string containing JSON (the harvester returns a
/// `JSON.stringify` string, so it is double-encoded). Both are unwrapped to a
/// single clean JSON string.
pub fn parse_eval_output(stdout: &str) -> Result<String> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(external_error(
            DEFAULT_AGENT_BROWSER_BIN,
            "agent-browser eval returned no output",
        ));
    }

    let mut value: serde_json::Value = serde_json::from_str(trimmed).map_err(|error| {
        external_error(
            DEFAULT_AGENT_BROWSER_BIN,
            format!("agent-browser eval returned invalid JSON: {error}"),
        )
    })?;

    let mut last_string: Option<String> = None;

    for _ in 0..4 {
        let serde_json::Value::String(inner) = value else {
            break;
        };
        last_string = Some(inner.clone());
        match serde_json::from_str::<serde_json::Value>(&inner) {
            Ok(next) => value = next,
            Err(_) => return Ok(inner),
        }
    }

    if let Some(raw) = last_string {
        // Preserve the harvester's original string (and its key order) rather
        // than re-serialising a parsed value.
        return Ok(raw);
    }

    match value {
        serde_json::Value::String(inner) => Ok(inner),
        other => serde_json::to_string(&other).map_err(|error| {
            external_error(
                DEFAULT_AGENT_BROWSER_BIN,
                format!("could not re-encode harvest JSON: {error}"),
            )
        }),
    }
}

/// Version string for `loom doctor`.
pub fn check_agent_browser_available() -> Result<String> {
    check_binary_available(DEFAULT_AGENT_BROWSER_BIN)
}

fn check_binary_available(bin: &str) -> Result<String> {
    let output = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|error| spawn_error(bin, "agent-browser", &error))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(missing_error(
            bin,
            format!(
                "`agent-browser --version` failed ({}): {}",
                output.status,
                stderr.trim()
            ),
        ));
    }

    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if version.is_empty() {
        Ok("agent-browser (unknown version)".to_string())
    } else {
        Ok(version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dom_tokens_js_is_embedded_and_non_empty() {
        assert!(!DOM_TOKENS_JS.trim().is_empty());
        assert!(DOM_TOKENS_JS.contains("getComputedStyle"));
        assert!(DOM_TOKENS_JS.contains("JSON.stringify"));
        assert!(DOM_TOKENS_JS.contains("document.querySelectorAll"));
    }

    #[test]
    fn default_options_use_standard_bin_and_session() {
        let opts = HarvestOptions::new("https://example.com");
        assert_eq!(opts.bin, "agent-browser");
        assert_eq!(opts.session_id, "loom");
        assert!(!opts.dark);
        assert_eq!(opts.viewport, None);
        assert_eq!(opts.wait_ms, None);
        assert_eq!(opts.screenshot_path, None);
    }

    #[test]
    fn parses_double_encoded_json_string() {
        let harvest =
            r#"{"meta":{"url":"https://example.com","elements":10},"colors":[["rgb(0, 0, 0)",3]]}"#;
        let double_encoded = serde_json::to_string(&harvest).unwrap();

        let parsed = parse_eval_output(&double_encoded).unwrap();

        assert_eq!(parsed, harvest);
        let value: serde_json::Value = serde_json::from_str(&parsed).unwrap();
        assert_eq!(value["meta"]["elements"], 10);
    }

    #[test]
    fn parses_pretty_printed_object() {
        let output = "{\n  \"meta\": {\n    \"url\": \"https://example.com\"\n  }\n}";
        let parsed = parse_eval_output(output).unwrap();
        let value: serde_json::Value = serde_json::from_str(&parsed).unwrap();
        assert_eq!(value["meta"]["url"], "https://example.com");
    }

    #[test]
    fn rejects_garbage_output_with_external_tool_error() {
        let error = parse_eval_output("not json").unwrap_err();
        assert_eq!(error.kind(), "external_tool");
        assert_eq!(error.exit_code(), 4);
        assert!(error.fix_hint().contains("--print-harvester"));
    }

    #[test]
    fn a_missing_binary_says_so_and_offers_the_any_browser_route() {
        let error = check_binary_available("loom-definitely-missing-binary").unwrap_err();
        assert_eq!(error.kind(), "external_tool");
        assert_eq!(error.exit_code(), 4);
        assert!(error.to_string().contains("not installed"), "{error}");
        assert!(error.fix_hint().contains("npm install -g agent-browser"));
        assert!(error.fix_hint().contains("--from-harvest -"));
    }

    #[test]
    fn a_failed_command_does_not_claim_the_tool_is_missing() {
        let error = external_error("agent-browser", "`agent-browser open` failed");
        assert!(!error.fix_hint().contains("npm install"));
        assert!(error.fix_hint().contains("--wait"));
    }

    #[test]
    fn guard_close_is_idempotent() {
        // A missing binary must not panic; close failures are swallowed.
        let mut guard = BrowserSessionGuard::new("loom-definitely-missing-binary", "test");
        guard.close();
        guard.close();
    }
}
