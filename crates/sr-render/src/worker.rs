//! Blocking idle-exit render worker loop running over stdin/stdout without Tokio overhead.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::error::RenderError;
use crate::protocol::{
    decode_request, encode_response, read_frame_sync, write_frame_sync, WorkerRequest,
    WorkerResponse,
};
use crate::renderer::RenderEngine;

pub const DEFAULT_WORKER_IDLE_TIMEOUT_MS: u64 = 20_000;
pub const DEFAULT_WORKER_IDLE_TIMEOUT: Duration =
    Duration::from_millis(DEFAULT_WORKER_IDLE_TIMEOUT_MS);
pub const WORKER_IDLE_ENV_VAR: &str = "SVG_WORKER_IDLE_MS";

/// Parses `SVG_WORKER_IDLE_MS` value, falling back to `DEFAULT_WORKER_IDLE_TIMEOUT` when absent,
/// unparseable, or zero.
pub fn parse_idle_timeout_ms(raw: Option<&str>) -> Duration {
    raw.and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&ms| ms > 0)
        .map_or(DEFAULT_WORKER_IDLE_TIMEOUT, Duration::from_millis)
}

/// Resolves the idle timeout from the `SVG_WORKER_IDLE_MS` environment variable.
pub fn resolve_worker_idle_timeout() -> Duration {
    let raw = std::env::var(WORKER_IDLE_ENV_VAR).ok();
    parse_idle_timeout_ms(raw.as_deref())
}

/// Runs the blocking render worker loop over process stdin/stdout until EOF, shutdown frame, or
/// idle timeout.
pub fn run_render_worker(idle_timeout: Duration) -> Result<(), RenderError> {
    run_render_worker_with_io(io::stdin(), io::stdout(), idle_timeout)
}

/// Runs the render worker loop over arbitrary blocking streams (useful for unit tests).
pub fn run_render_worker_with_io<R, W>(
    mut reader: R,
    mut writer: W,
    idle_timeout: Duration,
) -> Result<(), RenderError>
where
    R: Read + Send + 'static,
    W: Write,
{
    let (tx, rx) = mpsc::channel::<Result<WorkerRequest, RenderError>>();
    thread::Builder::new()
        .name("sr-render-stdin".to_owned())
        .spawn(move || loop {
            match read_frame_sync(&mut reader) {
                Ok(Some(frame)) => {
                    let decoded = decode_request(&frame);
                    let is_err = decoded.is_err();
                    let is_shutdown = matches!(decoded, Ok(WorkerRequest::Shutdown { .. }));
                    if tx.send(decoded).is_err() || is_err || is_shutdown {
                        break;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    let _ = tx.send(Err(err));
                    break;
                }
            }
        })
        .map_err(|err| RenderError::worker_io("failed spawning worker stdin reader thread", err))?;

    let pid = std::process::id();
    let mut engine: Option<RenderEngine> = None;

    loop {
        match rx.recv_timeout(idle_timeout) {
            Ok(Ok(WorkerRequest::Render { id, svg })) => {
                let engine = engine.get_or_insert_with(RenderEngine::new);
                let resp = match engine.svg_to_png(&svg) {
                    Ok(png) => WorkerResponse::Ok { id, pid, png },
                    Err(err) => WorkerResponse::Error {
                        id,
                        pid,
                        message: err.to_string(),
                    },
                };
                let framed = encode_response(&resp)?;
                write_frame_sync(&mut writer, &framed)?;
            }
            Ok(Ok(WorkerRequest::Shutdown { .. })) => return Ok(()),
            Ok(Err(err)) => return Err(err),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}
