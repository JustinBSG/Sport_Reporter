//! Framed binary IPC protocol for the render worker subprocess.
//!
//! Each frame starts with a 4-byte little-endian `u32` payload length (max 32 MiB):
//! - Request:  `[op: u8][id: u32 LE][payload bytes]`
//!   - `op = 1`: render SVG UTF-8 bytes
//!   - `op = 2`: shutdown cleanly (empty payload)
//!   - `op = 3`: render batch `[count: u32 LE]([svg_len: u32 LE][svg_bytes])*`
//! - Response: `[status: u8][id: u32 LE][pid: u32 LE][payload bytes]`
//!   - `status = 0`: raw PNG bytes (or batch payload `[count: u32 LE]([item_status: u8][len: u32 LE][bytes])*`)
//!   - `status = 1`: UTF-8 error message

use std::io::{self, Read, Write};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::RenderError;

pub const MAX_FRAME_LEN: usize = 32 * 1024 * 1024;
pub const OP_RENDER: u8 = 1;
pub const OP_SHUTDOWN: u8 = 2;
pub const OP_RENDER_BATCH: u8 = 3;
pub const STATUS_OK: u8 = 0;
pub const STATUS_ERROR: u8 = 1;

pub(crate) const REQ_HEADER_LEN: usize = 5;
pub(crate) const RESP_HEADER_LEN: usize = 9;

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

pub(crate) fn validate_frame_len(len: usize) -> Result<(), RenderError> {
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

/// Encodes a batch render request (`op = 3`).
pub fn encode_batch_request(id: u32, svgs: &[&str]) -> Result<Vec<u8>, RenderError> {
    let count = u32::try_from(svgs.len())
        .map_err(|_| RenderError::WorkerIo("batch count overflow".to_owned()))?;
    let mut body_len = REQ_HEADER_LEN + 4;
    for svg in svgs {
        let len = svg.len();
        body_len = body_len
            .checked_add(4 + len)
            .ok_or_else(|| RenderError::WorkerIo("batch frame length overflow".to_owned()))?;
    }
    validate_frame_len(body_len)?;

    let mut buf = Vec::with_capacity(4 + body_len);
    buf.extend_from_slice(&(body_len as u32).to_le_bytes());
    buf.push(OP_RENDER_BATCH);
    buf.extend_from_slice(&id.to_le_bytes());
    buf.extend_from_slice(&count.to_le_bytes());
    for svg in svgs {
        let bytes = svg.as_bytes();
        buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(bytes);
    }
    Ok(buf)
}

/// Decodes a batch render request payload (starting after `[op][id]`).
pub(crate) fn decode_batch_payload(payload: &[u8]) -> Result<Vec<&str>, RenderError> {
    if payload.len() < 4 {
        return Err(RenderError::WorkerIo(
            "batch request missing count".to_owned(),
        ));
    }
    let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    if count > (payload.len() - 4) / 4 {
        return Err(RenderError::WorkerIo(format!(
            "batch request count {count} exceeds payload capacity"
        )));
    }
    let mut offset = 4usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if offset + 4 > payload.len() {
            return Err(RenderError::WorkerIo(
                "truncated batch SVG length".to_owned(),
            ));
        }
        let len = u32::from_le_bytes([
            payload[offset],
            payload[offset + 1],
            payload[offset + 2],
            payload[offset + 3],
        ]) as usize;
        offset += 4;
        if offset + len > payload.len() {
            return Err(RenderError::WorkerIo(
                "truncated batch SVG payload".to_owned(),
            ));
        }
        let svg = std::str::from_utf8(&payload[offset..offset + len])
            .map_err(|err| RenderError::WorkerIo(format!("invalid batch SVG UTF-8: {err}")))?;
        out.push(svg);
        offset += len;
    }
    if offset != payload.len() {
        return Err(RenderError::WorkerIo(
            "trailing bytes in batch request".to_owned(),
        ));
    }
    Ok(out)
}

/// Decodes a batch render response payload (starting after `[status][id][pid]`).
pub(crate) fn decode_batch_response_payload(
    payload: &[u8],
    expected_count: usize,
) -> Result<Vec<Vec<u8>>, RenderError> {
    if payload.len() < 4 {
        return Err(RenderError::WorkerIo(
            "batch response missing count".to_owned(),
        ));
    }
    let count = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    if count != expected_count {
        return Err(RenderError::WorkerIo(format!(
            "batch response count mismatch: expected {expected_count}, got {count}"
        )));
    }
    if count > (payload.len() - 4) / 5 {
        return Err(RenderError::WorkerIo(format!(
            "batch response count {count} exceeds payload capacity"
        )));
    }
    let mut offset = 4usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if offset + 5 > payload.len() {
            return Err(RenderError::WorkerIo(
                "truncated batch item header".to_owned(),
            ));
        }
        let item_status = payload[offset];
        let len = u32::from_le_bytes([
            payload[offset + 1],
            payload[offset + 2],
            payload[offset + 3],
            payload[offset + 4],
        ]) as usize;
        offset += 5;
        if offset + len > payload.len() {
            return Err(RenderError::WorkerIo(
                "truncated batch item payload".to_owned(),
            ));
        }
        let bytes = &payload[offset..offset + len];
        offset += len;
        match item_status {
            STATUS_OK => out.push(bytes.to_vec()),
            STATUS_ERROR => {
                let msg = std::str::from_utf8(bytes).map_err(|err| {
                    RenderError::WorkerIo(format!("invalid batch error UTF-8: {err}"))
                })?;
                return Err(RenderError::WorkerError(msg.to_owned()));
            }
            other => {
                return Err(RenderError::WorkerIo(format!(
                    "unknown batch item status: {other}"
                )));
            }
        }
    }
    if offset != payload.len() {
        return Err(RenderError::WorkerIo(
            "trailing bytes in batch response".to_owned(),
        ));
    }
    Ok(out)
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

/// Reads a single length-prefixed frame synchronously into a reusable `buf`.
///
/// Returns `Ok(false)` only on clean EOF before the first byte of the length prefix.
pub fn read_frame_sync_into<R: Read>(
    reader: &mut R,
    buf: &mut Vec<u8>,
) -> Result<bool, RenderError> {
    let mut len_buf = [0u8; 4];
    let got = loop {
        match reader.read(&mut len_buf) {
            Ok(0) => return Ok(false),
            Ok(n) => break n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(RenderError::worker_io("failed reading frame length", err)),
        }
    };
    if got < 4 {
        reader
            .read_exact(&mut len_buf[got..])
            .map_err(|err| RenderError::worker_io("truncated frame length", err))?;
    }

    let len = u32::from_le_bytes(len_buf) as usize;
    validate_frame_len(len)?;

    buf.resize(len, 0);
    reader
        .read_exact(buf)
        .map_err(|err| RenderError::worker_io("truncated frame body", err))?;
    Ok(true)
}

/// Reads a single length-prefixed frame synchronously.
///
/// Returns `Ok(None)` only on clean EOF before the first byte of the length prefix.
pub fn read_frame_sync<R: Read>(reader: &mut R) -> Result<Option<Vec<u8>>, RenderError> {
    let mut body = Vec::new();
    if read_frame_sync_into(reader, &mut body)? {
        Ok(Some(body))
    } else {
        Ok(None)
    }
}

/// Writes a worker response frame header + payload directly without copying `payload`.
pub fn write_response_sync<W: Write>(
    writer: &mut W,
    status: u8,
    id: u32,
    pid: u32,
    payload: &[u8],
) -> Result<(), RenderError> {
    let body_len = RESP_HEADER_LEN
        .checked_add(payload.len())
        .ok_or_else(|| RenderError::WorkerIo("response frame length overflow".to_owned()))?;
    validate_frame_len(body_len)?;

    let mut hdr = [0u8; 4 + RESP_HEADER_LEN];
    hdr[0..4].copy_from_slice(&(body_len as u32).to_le_bytes());
    hdr[4] = status;
    hdr[5..9].copy_from_slice(&id.to_le_bytes());
    hdr[9..13].copy_from_slice(&pid.to_le_bytes());

    writer
        .write_all(&hdr)
        .map_err(|err| RenderError::worker_io("failed writing response header", err))?;
    writer
        .write_all(payload)
        .map_err(|err| RenderError::worker_io("failed writing response payload", err))?;
    writer
        .flush()
        .map_err(|err| RenderError::worker_io("failed flushing response", err))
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

/// Writes a request frame header + payload asynchronously without copying `payload`.
pub async fn write_request_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    op: u8,
    id: u32,
    payload: &[u8],
) -> Result<(), RenderError> {
    let body_len = REQ_HEADER_LEN
        .checked_add(payload.len())
        .ok_or_else(|| RenderError::WorkerIo("request frame length overflow".to_owned()))?;
    validate_frame_len(body_len)?;

    let mut hdr = [0u8; 4 + REQ_HEADER_LEN];
    hdr[0..4].copy_from_slice(&(body_len as u32).to_le_bytes());
    hdr[4] = op;
    hdr[5..9].copy_from_slice(&id.to_le_bytes());

    writer
        .write_all(&hdr)
        .await
        .map_err(|err| RenderError::worker_io("failed writing request header", err))?;
    if !payload.is_empty() {
        writer
            .write_all(payload)
            .await
            .map_err(|err| RenderError::worker_io("failed writing request payload", err))?;
    }
    writer
        .flush()
        .await
        .map_err(|err| RenderError::worker_io("failed flushing request", err))
}

/// Reads a single length-prefixed frame asynchronously.
///
/// Returns `Ok(None)` only on clean EOF before the first byte of the length prefix.
pub async fn read_frame_async<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Vec<u8>>, RenderError> {
    let mut len_buf = [0u8; 4];
    let got = reader
        .read(&mut len_buf)
        .await
        .map_err(|err| RenderError::worker_io("failed reading frame length", err))?;
    if got == 0 {
        return Ok(None);
    }
    if got < 4 {
        reader
            .read_exact(&mut len_buf[got..])
            .await
            .map_err(|err| RenderError::worker_io("truncated frame length", err))?;
    }

    let len = u32::from_le_bytes(len_buf) as usize;
    validate_frame_len(len)?;

    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .await
        .map_err(|err| RenderError::worker_io("truncated frame body", err))?;
    Ok(Some(body))
}

/// Reads a worker response directly into `WorkerResponse` without copying the PNG payload.
pub async fn read_response_async<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<WorkerResponse>, RenderError> {
    let mut prefix = [0u8; 4 + RESP_HEADER_LEN];
    let got = reader
        .read(&mut prefix[..4])
        .await
        .map_err(|err| RenderError::worker_io("failed reading frame length", err))?;
    if got == 0 {
        return Ok(None);
    }
    if got < 4 {
        reader
            .read_exact(&mut prefix[got..4])
            .await
            .map_err(|err| RenderError::worker_io("truncated frame length", err))?;
    }

    let body_len = u32::from_le_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
    validate_frame_len(body_len)?;
    if body_len < RESP_HEADER_LEN {
        return Err(RenderError::WorkerIo(format!(
            "response frame too short: {body_len} bytes"
        )));
    }

    reader
        .read_exact(&mut prefix[4..])
        .await
        .map_err(|err| RenderError::worker_io("truncated response header", err))?;

    let status = prefix[4];
    let id = u32::from_le_bytes([prefix[5], prefix[6], prefix[7], prefix[8]]);
    let pid = u32::from_le_bytes([prefix[9], prefix[10], prefix[11], prefix[12]]);
    let payload_len = body_len - RESP_HEADER_LEN;

    let mut payload = vec![0u8; payload_len];
    if payload_len > 0 {
        reader
            .read_exact(&mut payload)
            .await
            .map_err(|err| RenderError::worker_io("truncated response payload", err))?;
    }

    match status {
        STATUS_OK => Ok(Some(WorkerResponse::Ok {
            id,
            pid,
            png: payload,
        })),
        STATUS_ERROR => {
            let message = String::from_utf8(payload).map_err(|err| {
                RenderError::WorkerIo(format!("invalid error UTF-8 payload: {err}"))
            })?;
            Ok(Some(WorkerResponse::Error { id, pid, message }))
        }
        other => Err(RenderError::WorkerIo(format!(
            "unknown worker response status: {other}"
        ))),
    }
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
