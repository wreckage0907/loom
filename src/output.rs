//! Output helpers: human/TTY vs `--json` machine output, styled errors,
//! relative ages, tables, and status pills.
//!
//! JSON error objects go to **stdout** when `--json` is active so `jq` can
//! parse failures the same way it parses successes; human errors go to
//! **stderr** via `anstream` (which respects `NO_COLOR` and pipes).

use std::io::{self, IsTerminal, Write};
use std::time::SystemTime;

use anstyle::{AnsiColor, Style};
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde::Serialize;

use crate::error::{LoomError, Result};

/// How command output should be rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputMode {
    #[default]
    Human,
    Json,
}

impl OutputMode {
    pub fn from_json(json: bool) -> Self {
        if json {
            Self::Json
        } else {
            Self::Human
        }
    }

    pub fn is_json(self) -> bool {
        matches!(self, Self::Json)
    }
}

fn env_truthy(name: &str) -> bool {
    match std::env::var(name) {
        Ok(value) => {
            let value = value.trim().to_ascii_lowercase();
            !value.is_empty() && value != "0" && value != "false" && value != "no"
        }
        Err(_) => false,
    }
}

/// True when running in a CI/agent environment (never render interactive UI).
pub fn is_ci() -> bool {
    env_truthy("CI") || env_truthy("CONTINUOUS_INTEGRATION")
}

/// True when stdout is a terminal and we are not in CI.
pub fn is_tty() -> bool {
    io::stdout().is_terminal() && !is_ci()
}

fn no_color() -> bool {
    match std::env::var("NO_COLOR") {
        Ok(value) => !value.is_empty(),
        Err(_) => false,
    }
}

/// True when ANSI styles should be emitted on stdout.
pub fn color_enabled() -> bool {
    io::stdout().is_terminal() && !no_color() && !is_ci()
}

fn stderr_color_enabled() -> bool {
    io::stderr().is_terminal() && !no_color() && !is_ci()
}

/// Serialize `val` as pretty JSON on stdout, followed by a newline.
pub fn print_json<T: Serialize>(val: &T) -> Result<()> {
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    serde_json::to_writer_pretty(&mut lock, val).map_err(|err| {
        LoomError::io(
            "failed to serialize JSON output",
            "This is a loom bug — please report it.",
            io::Error::other(err),
        )
    })?;
    lock.write_all(b"\n").map_err(|err| {
        LoomError::io(
            "failed to write JSON output",
            "Check that stdout is writable.",
            err,
        )
    })?;
    lock.flush().map_err(|err| {
        LoomError::io(
            "failed to flush JSON output",
            "Check that stdout is writable.",
            err,
        )
    })
}

/// Build the stable `--json` error envelope.
pub fn error_json(err: &LoomError) -> serde_json::Value {
    let mut error = serde_json::Map::new();
    error.insert("kind".into(), err.kind().into());
    error.insert("exitCode".into(), err.exit_code().into());
    error.insert("message".into(), err.to_string().into());
    error.insert("fix".into(), err.fix_hint().into());
    if let LoomError::ExternalTool { tool, .. } = err {
        error.insert("tool".into(), tool.clone().into());
    }
    serde_json::json!({ "ok": false, "error": error })
}

/// Print an error: JSON envelope on stdout for `--json`, styled text on
/// stderr otherwise.
pub fn print_error(err: &LoomError, json: bool) -> Result<()> {
    if json {
        print_json(&error_json(err))
    } else {
        print_human_error(err);
        Ok(())
    }
}

fn print_human_error(err: &LoomError) {
    let message = err.to_string();
    let fix = err.fix_hint();

    if stderr_color_enabled() {
        let error_label = Style::new().bold().fg_color(Some(AnsiColor::Red.into()));
        let fix_label = Style::new().bold().fg_color(Some(AnsiColor::Cyan.into()));
        let hint = Style::new().dimmed();
        anstream::eprintln!("{error_label}error:{error_label:#} {message}");
        anstream::eprintln!("{fix_label}fix:{fix_label:#} {hint}{fix}{hint:#}");
    } else {
        anstream::eprintln!("error: {message}");
        anstream::eprintln!("fix: {fix}");
    }
}

/// Render a relative age such as `just now`, `5h ago`, `2d ago`, or `1w ago`.
///
/// Prefers the ISO-8601-ish `ts` string; falls back to a file modification
/// time when `ts` is absent or unparsable.
pub fn format_age(ts: Option<&str>, fallback_mtime: Option<SystemTime>) -> String {
    let parsed = ts.and_then(parse_timestamp);
    let reference = parsed.or_else(|| fallback_mtime.map(DateTime::<Utc>::from));
    match reference {
        Some(then) => format_age_since(Utc::now(), then),
        None => "unknown".to_string(),
    }
}

fn parse_timestamp(ts: &str) -> Option<DateTime<Utc>> {
    let ts = ts.trim();
    if ts.is_empty() {
        return None;
    }
    if let Ok(parsed) = DateTime::parse_from_rfc3339(ts) {
        return Some(parsed.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(ts, format) {
            return Some(Utc.from_utc_datetime(&naive));
        }
    }
    for format in ["%Y-%m-%d", "%Y/%m/%d"] {
        if let Ok(date) = NaiveDate::parse_from_str(ts, format) {
            return date
                .and_hms_opt(0, 0, 0)
                .map(|naive| Utc.from_utc_datetime(&naive));
        }
    }
    None
}

fn format_age_since(now: DateTime<Utc>, then: DateTime<Utc>) -> String {
    let seconds = now.signed_duration_since(then).num_seconds();
    if seconds <= 0 {
        return "just now".to_string();
    }
    if seconds < 60 {
        return "just now".to_string();
    }
    if seconds < 60 * 60 {
        return format!("{}m ago", seconds / 60);
    }
    if seconds < 24 * 60 * 60 {
        return format!("{}h ago", seconds / 3600);
    }
    let days = seconds / (24 * 60 * 60);
    if days < 7 {
        return format!("{days}d ago");
    }
    if days < 35 {
        return format!("{}w ago", days / 7);
    }
    if days < 365 {
        return format!("{}mo ago", days / 30);
    }
    format!("{}y ago", days / 365)
}

/// Apply `style` to `text` when stdout color is enabled, otherwise return it
/// unchanged.
pub fn paint(text: &str, style: Style) -> String {
    if color_enabled() {
        format!("{style}{text}{style:#}")
    } else {
        text.to_string()
    }
}

/// `● PASS` / `● FAIL` pill, colored when the terminal supports it.
pub fn status_pill(pass: bool) -> String {
    status_pill_labeled(if pass { "PASS" } else { "FAIL" }, pass)
}

/// Labeled status pill, e.g. `status_pill_labeled("DRIFT", false)`.
pub fn status_pill_labeled(label: &str, pass: bool) -> String {
    let style = Style::new().bold().fg_color(Some(if pass {
        AnsiColor::Green.into()
    } else {
        AnsiColor::Red.into()
    }));
    paint(&format!("● {label}"), style)
}

/// Map a textual check status to a pill (`pass`/`ok`/`clean` vs the rest).
pub fn check_status_pill(status: &str) -> String {
    let normalized = status.trim().to_ascii_lowercase();
    let pass = matches!(normalized.as_str(), "pass" | "ok" | "clean" | "green");
    status_pill_labeled(&normalized.to_ascii_uppercase(), pass)
}

/// Render a left-aligned plain-text table with a header and dashed rule.
///
/// Returns the table without a trailing newline.
pub fn format_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let columns = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return String::new();
    }

    fn cell(row: &[String], index: usize) -> &str {
        row.get(index).map(String::as_str).unwrap_or("")
    }

    let mut widths = vec![0usize; columns];
    for (index, header) in headers.iter().take(columns).enumerate() {
        widths[index] = widths[index].max(display_width(header));
    }
    for row in rows {
        for (index, width) in widths.iter_mut().enumerate() {
            *width = (*width).max(display_width(cell(row, index)));
        }
    }

    let header_style = Style::new().bold();
    let mut lines = Vec::with_capacity(rows.len() + 2);
    let header_line = (0..columns)
        .map(|index| {
            let text = headers.get(index).copied().unwrap_or("");
            paint(&pad(text, widths[index]), header_style)
        })
        .collect::<Vec<_>>()
        .join("  ");
    lines.push(header_line.trim_end().to_string());
    lines.push(
        widths
            .iter()
            .map(|width| "-".repeat(*width))
            .collect::<Vec<_>>()
            .join("  "),
    );
    for row in rows {
        let line = (0..columns)
            .map(|index| pad(cell(row, index), widths[index]))
            .collect::<Vec<_>>()
            .join("  ");
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

fn display_width(text: &str) -> usize {
    // Strip ANSI SGR sequences so styled cells still align in a terminal.
    let mut width = 0;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        width += 1;
    }
    width
}

fn pad(text: &str, width: usize) -> String {
    let mut out = text.to_string();
    let current = display_width(text);
    if current < width {
        out.push_str(&" ".repeat(width - current));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn age_formatting() {
        let now = Utc::now();
        let age = |duration: Duration| format_age_since(now, now - duration);
        assert_eq!(age(Duration::seconds(5)), "just now");
        assert_eq!(age(Duration::minutes(5)), "5m ago");
        assert_eq!(age(Duration::hours(5)), "5h ago");
        assert_eq!(age(Duration::days(2)), "2d ago");
        assert_eq!(age(Duration::days(8)), "1w ago");
        assert_eq!(age(Duration::days(45)), "1mo ago");
        assert_eq!(age(Duration::days(400)), "1y ago");
        assert_eq!(age(Duration::seconds(-30)), "just now");
    }

    #[test]
    fn age_from_timestamp_and_fallback() {
        let two_days_ago = (Utc::now() - Duration::days(2)).to_rfc3339();
        assert_eq!(format_age(Some(&two_days_ago), None), "2d ago");

        let three_hours_ago = Utc::now() - Duration::hours(3);
        assert_eq!(
            format_age(None, Some(SystemTime::from(three_hours_ago))),
            "3h ago"
        );

        let date_only = (Utc::now() - Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        assert_eq!(format_age(Some(&date_only), None), "1d ago");

        assert_eq!(format_age(Some("not a date"), None), "unknown");
        assert_eq!(format_age(None, None), "unknown");
    }

    #[test]
    fn error_json_envelope_is_stable() {
        let err = LoomError::config("bad yaml at `check.mode`", "set it to strict");
        let value = error_json(&err);
        assert_eq!(value["ok"], serde_json::json!(false));
        assert_eq!(value["error"]["kind"], serde_json::json!("config"));
        assert_eq!(value["error"]["exitCode"], serde_json::json!(2));
        assert_eq!(
            value["error"]["message"],
            serde_json::json!("bad yaml at `check.mode`")
        );
        assert_eq!(value["error"]["fix"], serde_json::json!("set it to strict"));
        assert!(value["error"].get("tool").is_none());

        let external = LoomError::external_tool("agent-browser", "not found", "install it");
        let value = error_json(&external);
        assert_eq!(value["error"]["exitCode"], serde_json::json!(4));
        assert_eq!(value["error"]["tool"], serde_json::json!("agent-browser"));

        let missing = LoomError::not_found("system `x` not found", "loom list");
        assert_eq!(
            error_json(&missing)["error"]["exitCode"],
            serde_json::json!(3)
        );
    }

    #[test]
    fn output_mode_helpers() {
        assert_eq!(OutputMode::from_json(true), OutputMode::Json);
        assert!(OutputMode::from_json(true).is_json());
        assert!(!OutputMode::from_json(false).is_json());
        assert_eq!(OutputMode::default(), OutputMode::Human);
    }

    #[test]
    fn table_alignment() {
        let table = format_table(
            &["SLUG", "TOKENS", "UPDATED"],
            &[
                vec!["penny".into(), "28".into(), "2d ago".into()],
                vec!["stripe-ref".into(), "68".into(), "1w ago".into()],
            ],
        );
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("SLUG"));
        assert!(lines[1].starts_with("----"));
        assert!(lines[2].starts_with("penny"));
        assert!(lines[3].starts_with("stripe-ref"));
        // Every line has no trailing whitespace.
        assert!(lines.iter().all(|line| line.trim_end() == *line));
        assert!(table.contains("TOKENS"));
    }

    #[test]
    fn table_handles_empty_input() {
        assert_eq!(format_table(&[], &[]), "");
        let table = format_table(&["A"], &[]);
        assert_eq!(table, "A\n-");
    }

    #[test]
    fn pills_are_plain_when_not_a_tty() {
        // Tests capture stdout, so color is disabled.
        assert_eq!(status_pill(true), "● PASS");
        assert_eq!(status_pill(false), "● FAIL");
        assert_eq!(check_status_pill("pass"), "● PASS");
        assert_eq!(check_status_pill("violation"), "● VIOLATION");
    }

    #[test]
    fn display_width_ignores_ansi() {
        let styled = "\u{1b}[1mbold\u{1b}[0m";
        assert_eq!(display_width(styled), 4);
        assert_eq!(display_width("plain"), 5);
    }
}
