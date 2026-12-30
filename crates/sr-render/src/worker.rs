//! Blocking idle-exit render worker loop running over buffered stdin/stdout without Tokio overhead.

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use crate::error::RenderError;
use crate::protocol::{
    decode_batch_payload, read_frame_sync_into, validate_frame_len, write_response_sync, OP_RENDER,
    OP_RENDER_BATCH, OP_SHUTDOWN, REQ_HEADER_LEN, STATUS_ERROR, STATUS_OK,
};
use crate::renderer::RenderEngine;

pub const DEFAULT_WORKER_IDLE_TIMEOUT_MS: u64 = 20_000;
pub const DEFAULT_WORKER_IDLE_TIMEOUT: Duration =
    Duration::from_millis(DEFAULT_WORKER_IDLE_TIMEOUT_MS);
pub const WORKER_IDLE_ENV_VAR: &str = "SVG_WORKER_IDLE_MS";
const IO_BUF_CAPACITY: usize = 64 * 1024;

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
    reader: R,
    writer: W,
    idle_timeout: Duration,
) -> Result<(), RenderError>
where
    R: Read + Send + 'static,
    W: Write,
{
    let mut reader = BufReader::with_capacity(IO_BUF_CAPACITY, reader);
    let mut writer = BufWriter::with_capacity(IO_BUF_CAPACITY, writer);

    // Ping-pong frame buffers between stdin reader thread and render loop to eliminate per-chart allocs.
    let (tx, rx) = mpsc::channel::<Result<Vec<u8>, RenderError>>();
    let (free_tx, free_rx) = mpsc::channel::<Vec<u8>>();
    let _ = free_tx.send(Vec::with_capacity(64 * 1024));
    let _ = free_tx.send(Vec::with_capacity(64 * 1024));

    thread::Builder::new()
        .name("sr-render-stdin".to_owned())
        .spawn(move || loop {
            let mut buf = free_rx.recv().unwrap_or_else(|_| Vec::new());
            match read_frame_sync_into(&mut reader, &mut buf) {
                Ok(true) => {
                    let is_shutdown = buf.first().copied() == Some(OP_SHUTDOWN);
                    if tx.send(Ok(buf)).is_err() || is_shutdown {
                        break;
                    }
                }
                Ok(false) => break,
                Err(err) => {
                    let _ = tx.send(Err(err));
                    break;
                }
            }
        })
        .map_err(|err| RenderError::worker_io("failed spawning worker stdin reader thread", err))?;

    let pid = std::process::id();
    let mut engine: Option<RenderEngine> = None;
    let mut png_buf: Vec<u8> = Vec::with_capacity(512 * 1024);
    let mut batch_buf: Vec<u8> = Vec::new();

    loop {
        match rx.recv_timeout(idle_timeout) {
            Ok(Ok(frame)) => {
                validate_frame_len(frame.len())?;
                if frame.len() < REQ_HEADER_LEN {
                    return Err(RenderError::WorkerIo(format!(
                        "request frame too short: {} bytes",
                        frame.len()
                    )));
                }
                let op = frame[0];
                let id = u32::from_le_bytes([frame[1], frame[2], frame[3], frame[4]]);
                let payload = &frame[REQ_HEADER_LEN..];

                match op {
                    OP_RENDER => {
                        let svg = std::str::from_utf8(payload).map_err(|err| {
                            RenderError::WorkerIo(format!("invalid SVG UTF-8 payload: {err}"))
                        })?;
                        let engine = engine.get_or_insert_with(RenderEngine::new);
                        match engine.svg_to_png_into(svg, &mut png_buf) {
                            Ok(()) => {
                                write_response_sync(&mut writer, STATUS_OK, id, pid, &png_buf)?
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                write_response_sync(
                                    &mut writer,
                                    STATUS_ERROR,
                                    id,
                                    pid,
                                    msg.as_bytes(),
                                )?;
                            }
                        }
                    }
                    OP_RENDER_BATCH => {
                        let svgs = decode_batch_payload(payload)?;
                        let engine = engine.get_or_insert_with(RenderEngine::new);
                        let results = engine.render_batch(&svgs);
                        batch_buf.clear();
                        batch_buf.extend_from_slice(&(results.len() as u32).to_le_bytes());
                        for item in results {
                            match item {
                                Ok(png) => {
                                    batch_buf.push(STATUS_OK);
                                    batch_buf.extend_from_slice(&(png.len() as u32).to_le_bytes());
                                    batch_buf.extend_from_slice(&png);
                                }
                                Err(err) => {
                                    let msg = err.to_string();
                                    batch_buf.push(STATUS_ERROR);
                                    batch_buf.extend_from_slice(&(msg.len() as u32).to_le_bytes());
                                    batch_buf.extend_from_slice(msg.as_bytes());
                                }
                            }
                        }
                        write_response_sync(&mut writer, STATUS_OK, id, pid, &batch_buf)?;
                    }
                    OP_SHUTDOWN => {
                        if !payload.is_empty() {
                            return Err(RenderError::WorkerIo(format!(
                                "shutdown request expected empty payload, got {} bytes",
                                payload.len()
                            )));
                        }
                        return Ok(());
                    }
                    other => {
                        return Err(RenderError::WorkerIo(format!(
                            "unknown worker request opcode: {other}"
                        )));
                    }
                }
                let _ = free_tx.send(frame);
            }
            Ok(Err(err)) => return Err(err),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}
