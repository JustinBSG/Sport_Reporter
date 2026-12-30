//! SVG-to-PNG chart and card rendering backed by `resvg` with an idle-exiting worker subprocess.

pub mod band_pool;
pub mod error;
mod exact_grad;
pub mod font;
pub mod png_enc;
pub mod pool;
pub mod protocol;
pub mod renderer;
pub mod worker;

pub use error::RenderError;
pub use font::{
    detect_font_config, global_font_config, global_font_database, load_font_database,
    CachingFontResolver, FontConfig,
};
pub use pool::{
    RenderFuture, RenderWorkerPool, SvgRenderer, WorkerPoolConfig, DEFAULT_RENDER_TIMEOUT,
    DEFAULT_WORKER_ARG,
};
pub use protocol::{
    decode_request, decode_response, encode_batch_request, encode_request, encode_response,
    read_frame_async, read_frame_sync, read_frame_sync_into, read_response_async,
    write_frame_async, write_frame_sync, write_request_async, write_response_sync, WorkerRequest,
    WorkerResponse, MAX_FRAME_LEN, OP_RENDER, OP_RENDER_BATCH, OP_SHUTDOWN, STATUS_ERROR,
    STATUS_OK,
};
pub use renderer::{global_render_engine, svg_to_png_direct, RenderEngine};
pub use worker::{
    parse_idle_timeout_ms, resolve_worker_idle_timeout, run_render_worker,
    run_render_worker_with_io, DEFAULT_WORKER_IDLE_TIMEOUT, DEFAULT_WORKER_IDLE_TIMEOUT_MS,
    WORKER_IDLE_ENV_VAR,
};

/// Escapes XML special characters (`&`, `<`, `>`, `"`, `'`), matching `src/core/svgRenderer.ts`.
pub fn escape_xml(raw: &str) -> String {
    if !raw
        .bytes()
        .any(|b| matches!(b, b'&' | b'<' | b'>' | b'"' | b'\''))
    {
        return raw.to_owned();
    }

    let mut out = String::with_capacity(raw.len() + 8);
    let mut start = 0;
    for (idx, b) in raw.bytes().enumerate() {
        let replacement = match b {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            b'"' => "&quot;",
            b'\'' => "&apos;",
            _ => continue,
        };
        out.push_str(&raw[start..idx]);
        out.push_str(replacement);
        start = idx + 1;
    }
    out.push_str(&raw[start..]);
    out
}
