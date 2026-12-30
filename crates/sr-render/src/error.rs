//! Error types for SVG rendering and worker IPC.

use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    InvalidSvg(String),
    InvalidDimensions { width: u32, height: u32 },
    Encode(String),
    WorkerIo(String),
    WorkerError(String),
    WorkerTimeout(Duration),
    Shutdown,
}

impl RenderError {
    pub(crate) fn worker_io(context: &str, err: impl fmt::Display) -> Self {
        Self::WorkerIo(format!("{context}: {err}"))
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSvg(msg) => write!(f, "invalid SVG: {msg}"),
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid SVG dimensions: {width}x{height}")
            }
            Self::Encode(msg) => write!(f, "PNG encode error: {msg}"),
            Self::WorkerIo(msg) => write!(f, "SVG worker I/O error: {msg}"),
            Self::WorkerError(msg) => write!(f, "SVG worker render error: {msg}"),
            Self::WorkerTimeout(timeout) => {
                write!(
                    f,
                    "SVG worker render timed out after {}ms",
                    timeout.as_millis()
                )
            }
            Self::Shutdown => write!(f, "SVG worker shut down"),
        }
    }
}

impl std::error::Error for RenderError {}
