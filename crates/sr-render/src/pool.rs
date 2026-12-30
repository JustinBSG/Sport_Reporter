//! Async Tokio pool managing a single lazy, idle-exiting render worker subprocess.

use std::ffi::OsString;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::BufReader;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::error::RenderError;
use crate::protocol::{
    decode_batch_response_payload, encode_batch_request, read_response_async, write_frame_async,
    write_request_async, WorkerResponse, OP_RENDER, OP_SHUTDOWN,
};
use crate::worker::{resolve_worker_idle_timeout, WORKER_IDLE_ENV_VAR};

pub const DEFAULT_RENDER_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEFAULT_WORKER_ARG: &str = "--render-worker";
const SHUTDOWN_FORCE_KILL_TIMEOUT: Duration = Duration::from_millis(1_000);
const EXIT_CHECK_TIMEOUT: Duration = Duration::from_millis(500);
const IO_BUF_CAPACITY: usize = 64 * 1024;

pub type RenderFuture<'a> = Pin<Box<dyn Future<Output = Result<Vec<u8>, RenderError>> + Send + 'a>>;

/// Dyn-compatible async renderer trait so `sr-bot` can swap the worker pool or mocks cleanly.
pub trait SvgRenderer: Send + Sync {
    fn render_svg(&self, svg: &str) -> RenderFuture<'_>;
}

/// Configuration for [`RenderWorkerPool`].
#[derive(Debug, Clone)]
pub struct WorkerPoolConfig {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub idle_timeout: Duration,
    pub render_timeout: Duration,
    pub env: Vec<(OsString, OsString)>,
}

impl WorkerPoolConfig {
    /// Creates a config that launches `current_exe() --render-worker` with `SVG_WORKER_IDLE_MS`.
    pub fn current_exe() -> Result<Self, RenderError> {
        let program = std::env::current_exe()
            .map_err(|err| RenderError::worker_io("failed resolving current_exe", err))?;
        Ok(Self {
            program,
            args: vec![DEFAULT_WORKER_ARG.to_owned()],
            idle_timeout: resolve_worker_idle_timeout(),
            render_timeout: DEFAULT_RENDER_TIMEOUT,
            env: Vec::new(),
        })
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = idle_timeout;
        self
    }

    pub fn with_render_timeout(mut self, render_timeout: Duration) -> Self {
        self.render_timeout = render_timeout;
        self
    }

    pub fn with_env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }
}

struct WorkerHandle {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    pid: u32,
}

struct PoolState {
    worker: Option<WorkerHandle>,
    next_id: u32,
    shutting_down: bool,
}

struct PoolInner {
    config: WorkerPoolConfig,
    state: Mutex<PoolState>,
    active_pid: AtomicU32,
}

impl Drop for PoolInner {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.try_lock() {
            if let Some(mut handle) = state.worker.take() {
                let _ = handle.child.start_kill();
                let _ = handle.child.try_wait();
            }
        }
        self.active_pid.store(0, Ordering::Release);
    }
}

/// Async, cloneable handle to a serialized render worker subprocess pool.
///
/// The worker subprocess is spawned lazily on the first render request, exits after
/// `idle_timeout` of inactivity, and is automatically respawned on the next request.
#[derive(Clone)]
pub struct RenderWorkerPool {
    inner: Arc<PoolInner>,
}

impl RenderWorkerPool {
    /// Creates a pool launching `current_exe() --render-worker`.
    pub fn new() -> Result<Self, RenderError> {
        Ok(Self::with_config(WorkerPoolConfig::current_exe()?))
    }

    /// Creates a pool using custom launch/timeout settings.
    pub fn with_config(config: WorkerPoolConfig) -> Self {
        Self {
            inner: Arc::new(PoolInner {
                config,
                state: Mutex::new(PoolState {
                    worker: None,
                    next_id: 1,
                    shutting_down: false,
                }),
                active_pid: AtomicU32::new(0),
            }),
        }
    }

    /// Returns the currently live worker subprocess PID, reaping exited children when idle.
    pub fn worker_pid(&self) -> Option<u32> {
        if let Ok(mut state) = self.inner.state.try_lock() {
            if let Some(handle) = state.worker.as_mut() {
                match handle.child.try_wait() {
                    Ok(None) => return Some(handle.pid),
                    Ok(Some(_)) | Err(_) => {
                        state.worker = None;
                        self.inner.active_pid.store(0, Ordering::Release);
                        return None;
                    }
                }
            }
            self.inner.active_pid.store(0, Ordering::Release);
            return None;
        }

        let pid = self.inner.active_pid.load(Ordering::Acquire);
        (pid != 0).then_some(pid)
    }

    /// Renders `svg` to PNG bytes on the isolated worker subprocess.
    ///
    /// Concurrent callers are serialized in FIFO order through Tokio's fair `Mutex`.
    /// If the worker hits its idle exit boundary right as a request is dispatched, the pool
    /// respawns a fresh worker and retries once.
    pub async fn render_svg(&self, svg: &str) -> Result<Vec<u8>, RenderError> {
        let mut state = self.inner.state.lock().await;
        if state.shutting_down {
            return Err(RenderError::Shutdown);
        }

        let id = allocate_request_id(&mut state.next_id);
        let payload = svg.as_bytes();

        let mut attempts = 0u8;
        loop {
            attempts += 1;
            self.ensure_worker(&mut state)?;

            let result = self.round_trip_render(&mut state, id, payload).await;

            match result {
                Ok(png) => return Ok(png),
                Err(RoundTripOutcome::WorkerRenderError(msg)) => {
                    return Err(RenderError::WorkerError(msg));
                }
                Err(RoundTripOutcome::Timeout) => {
                    self.kill_and_clear(&mut state).await;
                    return Err(RenderError::WorkerTimeout(self.inner.config.render_timeout));
                }
                Err(RoundTripOutcome::Io {
                    err,
                    allow_idle_retry,
                }) => {
                    let exited_cleanly = self.reap_and_clear(&mut state).await;
                    if allow_idle_retry && exited_cleanly && attempts < 2 && !state.shutting_down {
                        tracing::debug!(
                            id,
                            "SVG worker exited cleanly at idle boundary; retrying once"
                        );
                        continue;
                    }
                    return Err(err);
                }
            }
        }
    }

    /// Renders multiple SVGs concurrently inside the isolated worker subprocess in one IPC round
    /// trip, preserving input order.
    pub async fn render_svg_batch(&self, svgs: &[&str]) -> Result<Vec<Vec<u8>>, RenderError> {
        if svgs.is_empty() {
            return Ok(Vec::new());
        }
        if svgs.len() == 1 {
            return Ok(vec![self.render_svg(svgs[0]).await?]);
        }

        let mut state = self.inner.state.lock().await;
        if state.shutting_down {
            return Err(RenderError::Shutdown);
        }

        let id = allocate_request_id(&mut state.next_id);
        let framed = encode_batch_request(id, svgs)?;
        let expected_count = svgs.len();

        let mut attempts = 0u8;
        loop {
            attempts += 1;
            self.ensure_worker(&mut state)?;

            let result = self
                .round_trip_batch(&mut state, id, &framed, expected_count)
                .await;

            match result {
                Ok(pngs) => return Ok(pngs),
                Err(RoundTripOutcome::WorkerRenderError(msg)) => {
                    return Err(RenderError::WorkerError(msg));
                }
                Err(RoundTripOutcome::Timeout) => {
                    self.kill_and_clear(&mut state).await;
                    return Err(RenderError::WorkerTimeout(self.inner.config.render_timeout));
                }
                Err(RoundTripOutcome::Io {
                    err,
                    allow_idle_retry,
                }) => {
                    let exited_cleanly = self.reap_and_clear(&mut state).await;
                    if allow_idle_retry && exited_cleanly && attempts < 2 && !state.shutting_down {
                        tracing::debug!(
                            id,
                            "SVG worker exited cleanly at idle boundary; retrying batch once"
                        );
                        continue;
                    }
                    return Err(err);
                }
            }
        }
    }

    /// Gracefully shuts down the worker subprocess, force-killing after 1 second if needed.
    ///
    /// Future calls to `render_svg` / `render_svg_batch` on this pool return
    /// [`RenderError::Shutdown`].
    pub async fn shutdown(&self) {
        let mut state = self.inner.state.lock().await;
        state.shutting_down = true;
        let Some(mut handle) = state.worker.take() else {
            self.inner.active_pid.store(0, Ordering::Release);
            return;
        };

        let id = allocate_request_id(&mut state.next_id);
        let _ = tokio::time::timeout(
            Duration::from_millis(250),
            write_request_async(&mut handle.stdin, OP_SHUTDOWN, id, &[]),
        )
        .await;
        drop(handle.stdin);

        if tokio::time::timeout(SHUTDOWN_FORCE_KILL_TIMEOUT, handle.child.wait())
            .await
            .is_err()
        {
            let _ = handle.child.kill().await;
        }
        self.inner.active_pid.store(0, Ordering::Release);
    }

    fn ensure_worker(&self, state: &mut PoolState) -> Result<(), RenderError> {
        if let Some(handle) = state.worker.as_mut() {
            match handle.child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(_)) | Err(_) => {
                    state.worker = None;
                    self.inner.active_pid.store(0, Ordering::Release);
                }
            }
        }

        let idle_ms = self.inner.config.idle_timeout.as_millis().max(1);
        let mut cmd = Command::new(&self.inner.config.program);
        cmd.args(&self.inner.config.args)
            .env(WORKER_IDLE_ENV_VAR, idle_ms.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        for (key, value) in &self.inner.config.env {
            cmd.env(key, value);
        }

        let mut child = cmd
            .spawn()
            .map_err(|err| RenderError::worker_io("failed spawning SVG worker subprocess", err))?;
        let pid = child.id().unwrap_or(0);
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| RenderError::WorkerIo("missing worker stdin pipe".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| RenderError::WorkerIo("missing worker stdout pipe".to_owned()))?;

        state.worker = Some(WorkerHandle {
            child,
            stdin,
            stdout: BufReader::with_capacity(IO_BUF_CAPACITY, stdout),
            pid,
        });
        self.inner.active_pid.store(pid, Ordering::Release);
        Ok(())
    }

    async fn round_trip_render(
        &self,
        state: &mut PoolState,
        expected_id: u32,
        svg_payload: &[u8],
    ) -> Result<Vec<u8>, RoundTripOutcome> {
        let timeout = self.inner.config.render_timeout;
        let handle = state
            .worker
            .as_mut()
            .expect("worker handle must exist before round-trip");

        let exchange = async {
            if let Err(err) =
                write_request_async(&mut handle.stdin, OP_RENDER, expected_id, svg_payload).await
            {
                return Err(RoundTripOutcome::Io {
                    err,
                    allow_idle_retry: true,
                });
            }

            let resp = match read_response_async(&mut handle.stdout).await {
                Ok(Some(resp)) => resp,
                Ok(None) => {
                    return Err(RoundTripOutcome::Io {
                        err: RenderError::WorkerIo(
                            "SVG worker closed stdout unexpectedly".to_owned(),
                        ),
                        allow_idle_retry: true,
                    });
                }
                Err(err) => {
                    return Err(RoundTripOutcome::Io {
                        err,
                        allow_idle_retry: false,
                    });
                }
            };

            if resp.id() != expected_id {
                return Err(RoundTripOutcome::Io {
                    err: RenderError::WorkerIo(format!(
                        "SVG worker response id mismatch: expected {expected_id}, got {}",
                        resp.id()
                    )),
                    allow_idle_retry: false,
                });
            }

            match resp {
                WorkerResponse::Ok { png, .. } => Ok(png),
                WorkerResponse::Error { message, .. } => {
                    Err(RoundTripOutcome::WorkerRenderError(message))
                }
            }
        };

        match tokio::time::timeout(timeout, exchange).await {
            Ok(outcome) => outcome,
            Err(_) => Err(RoundTripOutcome::Timeout),
        }
    }

    async fn round_trip_batch(
        &self,
        state: &mut PoolState,
        expected_id: u32,
        framed: &[u8],
        expected_count: usize,
    ) -> Result<Vec<Vec<u8>>, RoundTripOutcome> {
        let timeout = self.inner.config.render_timeout;
        let handle = state
            .worker
            .as_mut()
            .expect("worker handle must exist before round-trip");

        let exchange = async {
            if let Err(err) = write_frame_async(&mut handle.stdin, framed).await {
                return Err(RoundTripOutcome::Io {
                    err,
                    allow_idle_retry: true,
                });
            }

            let resp = match read_response_async(&mut handle.stdout).await {
                Ok(Some(resp)) => resp,
                Ok(None) => {
                    return Err(RoundTripOutcome::Io {
                        err: RenderError::WorkerIo(
                            "SVG worker closed stdout unexpectedly".to_owned(),
                        ),
                        allow_idle_retry: true,
                    });
                }
                Err(err) => {
                    return Err(RoundTripOutcome::Io {
                        err,
                        allow_idle_retry: false,
                    });
                }
            };

            if resp.id() != expected_id {
                return Err(RoundTripOutcome::Io {
                    err: RenderError::WorkerIo(format!(
                        "SVG worker batch response id mismatch: expected {expected_id}, got {}",
                        resp.id()
                    )),
                    allow_idle_retry: false,
                });
            }

            match resp {
                WorkerResponse::Ok { png, .. } => {
                    decode_batch_response_payload(&png, expected_count).map_err(|err| match err {
                        RenderError::WorkerError(msg) => RoundTripOutcome::WorkerRenderError(msg),
                        other => RoundTripOutcome::Io {
                            err: other,
                            allow_idle_retry: false,
                        },
                    })
                }
                WorkerResponse::Error { message, .. } => {
                    Err(RoundTripOutcome::WorkerRenderError(message))
                }
            }
        };

        match tokio::time::timeout(timeout, exchange).await {
            Ok(outcome) => outcome,
            Err(_) => Err(RoundTripOutcome::Timeout),
        }
    }

    async fn kill_and_clear(&self, state: &mut PoolState) {
        if let Some(mut handle) = state.worker.take() {
            let _ = handle.child.kill().await;
        }
        self.inner.active_pid.store(0, Ordering::Release);
    }

    async fn reap_and_clear(&self, state: &mut PoolState) -> bool {
        let Some(mut handle) = state.worker.take() else {
            self.inner.active_pid.store(0, Ordering::Release);
            return false;
        };
        drop(handle.stdin);
        let exited_cleanly =
            match tokio::time::timeout(EXIT_CHECK_TIMEOUT, handle.child.wait()).await {
                Ok(Ok(status)) => status.success(),
                Ok(Err(_)) => false,
                Err(_) => {
                    let _ = handle.child.kill().await;
                    false
                }
            };
        self.inner.active_pid.store(0, Ordering::Release);
        exited_cleanly
    }
}

impl SvgRenderer for RenderWorkerPool {
    fn render_svg(&self, svg: &str) -> RenderFuture<'_> {
        let svg = svg.to_owned();
        Box::pin(async move { RenderWorkerPool::render_svg(self, &svg).await })
    }
}

enum RoundTripOutcome {
    WorkerRenderError(String),
    Timeout,
    Io {
        err: RenderError,
        allow_idle_retry: bool,
    },
}

fn allocate_request_id(next_id: &mut u32) -> u32 {
    let id = *next_id;
    let bumped = id.wrapping_add(1);
    *next_id = if bumped == 0 { 1 } else { bumped };
    id
}
