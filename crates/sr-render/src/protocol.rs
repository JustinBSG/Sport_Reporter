//! Framed binary IPC protocol for the render worker subprocess.
//!
//! Each frame starts with a 4-byte little-endian `u32` payload length (max 32 MiB):
//! - Request:  `[op: u8][id: u32 LE][payload bytes]`
//!   - `op = 1`: render SVG UTF-8 bytes
//!   - `op = 2`: shutdown cleanly (empty payload)
//! - Response: `[status: u8][id: u32 LE][pid: u32 LE][payload bytes]`
//!   - `status = 0`: raw PNG bytes
//!   - `status = 1`: UTF-8 error message

use std::io::{self, Read, Write};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::RenderError;

pub const MAX_FRAME_LEN: usize = 32 * 1024 * 1024;
pub const OP_RENDER: u8 = 1;
pub const OP_SHUTDOWN: u8 = 2;
pub const STATUS_OK: u8 = 0;
pub const STATUS_ERROR: u8 = 1;

const REQ_HEADER_LEN: usize = 5;
const RESP_HEADER_LEN: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerRequest {
    Render { id: u32, svg: String },
    Shutdown { id: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerResponse {
    Ok { id: u32, pid: u32, png: Vec<u8> },
    Error { id: u32, pid: u32, message: String },
}

impl WorkerResponse {
    pub fn id(&self) -> u32 {
        match self {
            Self::Ok { id, .. } | Self::Error { id, .. } => *id,
        }
    }

    pub fn pid(&self) -> u32 {
        match self {
            Self::Ok { pid, .. } | Self::Error { pid, .. } => *pid,
        }
    }
}

fn validate_frame_len(len: usize) -> Result<(), RenderError> {
    if len == 0 || len > MAX_FRAME_LEN {
        return Err(RenderError::WorkerIo(format!(
            "invalid IPC frame length {len} (expected 1..={MAX_FRAME_LEN})"
        )));
    }
    Ok(())
}

/// Encodes a worker request into a length-prefixed frame ready to write atomically.
pub fn encode_request(req: &WorkerRequest) -> Result<Vec<u8>, RenderError> {
    let (op, id, payload) = match req {
        WorkerRequest::Render { id, svg } => (OP_RENDER, *id, svg.as_bytes()),
        WorkerRequest::Shutdown { id } => (OP_SHUTDOWN, *id, &[][..]),
    };

    let body_len = REQ_HEADER_LEN
        .checked_add(payload.len())
        .ok_or_else(|| RenderError::WorkerIo("request frame length overflow".to_owned()))?;
    validate_frame_len(body_len)?;

    let mut buf = Vec::with_capacity(4 + body_len);
    buf.extend_from_slice(&(body_len as u32).to_le_bytes());
    buf.push(op);
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(payload);
    Ok(buf)
}

/// Decodes a request frame body (without the 4-byte length prefix).
pub fn decode_request(frame: &[u8]) -> Result<WorkerRequest, RenderError> {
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
            let svg = std::str::from_utf8(payload)
                .map_err(|err| RenderError::WorkerIo(format!("invalid SVG UTF-8 payload: {err}")))?
                .to_owned();
            Ok(WorkerRequest::Render { id, svg })
        }
        OP_SHUTDOWN => {
            if !payload.is_empty() {
                return Err(RenderError::WorkerIo(format!(
                    "shutdown request expected empty payload, got {} bytes",
                    payload.len()
                )));
            }
            Ok(WorkerRequest::Shutdown { id })
        }
        other => Err(RenderError::WorkerIo(format!(
            "unknown worker request opcode: {other}"
        ))),
    }
}

/// Encodes a worker response into a length-prefixed frame ready to write atomically.
pub fn encode_response(resp: &WorkerResponse) -> Result<Vec<u8>, RenderError> {
    let (status, id, pid, payload) = match resp {
        WorkerResponse::Ok { id, pid, png } => (STATUS_OK, *id, *pid, png.as_slice()),
        WorkerResponse::Error { id, pid, message } => (STATUS_ERROR, *id, *pid, message.as_bytes()),
    };

    let body_len = RESP_HEADER_LEN
        .checked_add(payload.len())
        .ok_or_else(|| RenderError::WorkerIo("response frame length overflow".to_owned()))?;
    validate_frame_len(body_len)?;

    let mut buf = Vec::with_capacity(4 + body_len);
    buf.extend_from_slice(&(body_len as u32).to_le_bytes());
    buf.push(status);
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&pid.to_le_bytes());
    buf.extend_from_slice(payload);
    Ok(buf)
}

/// Decodes a response frame body (without the 4-byte length prefix).
pub fn decode_response(frame: &[u8]) -> Result<WorkerResponse, RenderError> {
    validate_frame_len(frame.len())?;
    if frame.len() < RESP_HEADER_LEN {
        return Err(RenderError::WorkerIo(format!(
            "response frame too short: {} bytes",
            frame.len()
        )));
    }

    let status = frame[0];
    let id = u32::from_le_bytes([frame[1], frame[2], frame[3], frame[4]]);
    let pid = u32::from_le_bytes([frame[5], frame[6], frame[7], frame[8]]);
    let payload = &frame[RESP_HEADER_LEN..];

    match status {
        STATUS_OK => Ok(WorkerResponse::Ok {
            id,
            pid,
            png: payload.to_vec(),
        }),
        STATUS_ERROR => {
            let message = std::str::from_utf8(payload)
                .map_err(|err| {
                    RenderError::WorkerIo(format!("invalid error UTF-8 payload: {err}"))
                })?
                .to_owned();
            Ok(WorkerResponse::Error { id, pid, message })
        }
        other => Err(RenderError::WorkerIo(format!(
            "unknown worker response status: {other}"
        ))),
    }
}

/// Reads a single length-prefixed frame synchronously.
///
/// Returns `Ok(None)` only on clean EOF before the first byte of the length prefix.
pub fn read_frame_sync<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, RenderError> {
    let mut len_buf = [0u8; 4];
    loop {
        match reader.read(&mut len_buf[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(RenderError::worker_io("failed reading frame length", err)),
        }
    }
    reader
        .read_exact(&mut len_buf[1..])
        .map_err(|err| RenderError::worker_io("truncated frame length", err))?;

    let len = u32::from_le_bytes(len_buf) as usize;
    validate_frame_len(len)?;

    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|err| RenderError::worker_io("truncated frame body", err))?;
    Ok(Some(body))
}

/// Writes an already length-prefixed frame synchronously and flushes the stream.
pub fn write_frame_sync<W: Write>(writer: &mut W, framed: &[u8]) -> Result<(), RenderError> {
    writer
        .write_all(framed)
        .map_err(|err| RenderError::worker_io("failed writing frame", err))?;
    writer
        .flush()
        .map_err(|err| RenderError::worker_io("failed flushing frame", err))
}

/// Reads a single length-prefixed frame asynchronously.
///
/// Returns `Ok(None)` only on clean EOF before the first byte of the length prefix.
pub async fn read_frame_async<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Vec<u8>>, RenderError> {
    let mut len_buf = [0u8; 4];
    let first = reader
        .read(&mut len_buf[..1])
        .await
        .map_err(|err| RenderError::worker_io("failed reading frame length", err))?;
    if first == 0 {
        return Ok(None);
    }
    reader
        .read_exact(&mut len_buf[1..])
        .await
        .map_err(|err| RenderError::worker_io("truncated frame length", err))?;

    let len = u32::from_le_bytes(len_buf) as usize;
    validate_frame_len(len)?;

    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|err| RenderError::worker_io("truncated frame body", err))?;
    Ok(Some(body))
}

/// Writes an already length-prefixed frame asynchronously and flushes the stream.
pub async fn write_frame_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    framed: &[u8],
) -> Result<(), RenderError> {
    writer
        .write_all(framed)
        .await
        .map_err(|err| RenderError::worker_io("failed writing frame", err))?;
    writer
        .flush()
        .await
        .map_err(|err| RenderError::worker_io("failed flushing frame", err))
}
