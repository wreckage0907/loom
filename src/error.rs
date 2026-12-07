use std::process::ExitCode;
use thiserror::Error;

/// Exit codes defined by the loom CLI contract:
/// 0 = pass
/// 1 = check / rule violation
/// 2 = usage / YAML schema / config error
/// 3 = missing system / file / binding
/// 4 = external tool failure (agent-browser, browser open)
pub mod exit_code {
    pub const OK: u8 = 0;
    pub const VIOLATION: u8 = 1;
    pub const USAGE_OR_CONFIG: u8 = 2;
    pub const NOT_FOUND: u8 = 3;
    pub const EXTERNAL_TOOL: u8 = 4;
}

#[derive(Debug, Error)]
pub enum LoomError {
    #[error("{message}")]
    Violation { message: String, fix: String },

    #[error("{message}")]
    Usage { message: String, fix: String },

    #[error("{message}")]
    Config { message: String, fix: String },

    #[error("{message}")]
    NotFound { message: String, fix: String },

    #[error("{message}")]
    ExternalTool {
        tool: String,
        message: String,
        fix: String,
    },

    #[error("{message}: {source}")]
    Io {
        message: String,
        fix: String,
        #[source]
        source: std::io::Error,
    },
}

impl LoomError {
    pub fn violation(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::Violation {
            message: message.into(),
            fix: fix.into(),
        }
    }

    pub fn usage(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::Usage {
            message: message.into(),
            fix: fix.into(),
        }
    }

    pub fn config(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::Config {
            message: message.into(),
            fix: fix.into(),
        }
    }

    pub fn not_found(message: impl Into<String>, fix: impl Into<String>) -> Self {
        Self::NotFound {
            message: message.into(),
            fix: fix.into(),
        }
    }

    pub fn external_tool(
        tool: impl Into<String>,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self::ExternalTool {
            tool: tool.into(),
            message: message.into(),
            fix: fix.into(),
        }
    }

    pub fn io(message: impl Into<String>, fix: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            message: message.into(),
            fix: fix.into(),
            source,
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Violation { .. } => exit_code::VIOLATION,
            Self::Usage { .. } | Self::Config { .. } => exit_code::USAGE_OR_CONFIG,
            Self::NotFound { .. } => exit_code::NOT_FOUND,
            Self::ExternalTool { .. } => exit_code::EXTERNAL_TOOL,
            Self::Io { source, .. } => {
                if source.kind() == std::io::ErrorKind::NotFound {
                    exit_code::NOT_FOUND
                } else {
                    exit_code::USAGE_OR_CONFIG
                }
            }
        }
    }

    pub fn to_exit_code(&self) -> ExitCode {
        ExitCode::from(self.exit_code())
    }

    pub fn fix_hint(&self) -> &str {
        match self {
            Self::Violation { fix, .. }
            | Self::Usage { fix, .. }
            | Self::Config { fix, .. }
            | Self::NotFound { fix, .. }
            | Self::ExternalTool { fix, .. }
            | Self::Io { fix, .. } => fix,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Violation { .. } => "violation",
            Self::Usage { .. } => "usage",
            Self::Config { .. } => "config",
            Self::NotFound { .. } => "not_found",
            Self::ExternalTool { .. } => "external_tool",
            Self::Io { .. } => "io",
        }
    }
}

pub type Result<T> = std::result::Result<T, LoomError>;
