//! Subprocess integration test harness (`harness = false`) so the worker child never emits
//! libtest output on stdout alongside framed binary IPC responses.

use std::time::{Duration, Instant};

use sr_render::{
    resolve_worker_idle_timeout, run_render_worker, svg_to_png_direct, RenderError,
    RenderWorkerPool, WorkerPoolConfig,
};

const WORKER_ENV_KEY: &str = "SR_RENDER_TEST_WORKER";
const PNG_MAGIC: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

const SAMPLE_SVG_A: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="#1e2124"/><text x="60" y="36" text-anchor="middle" font-family="DejaVu Sans, Arial, Helvetica, sans-serif" font-size="16" font-weight="700" fill="#f2f3f5">ALPHA</text></svg>"##;
const SAMPLE_SVG_B: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="80"><rect width="140" height="80" fill="#37003c"/><circle cx="70" cy="40" r="24" fill="#ef1c2e"/></svg>"##;

fn make_pool(idle_timeout: Duration) -> RenderWorkerPool {
    let config = WorkerPoolConfig::current_exe()
        .expect("resolve current_exe")
        .with_args(std::iter::empty::<&str>())
        .with_idle_timeout(idle_timeout)
        .with_env(WORKER_ENV_KEY, "1");
    RenderWorkerPool::with_config(config)
}

async fn wait_for_worker_exit(pool: &RenderWorkerPool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pool.worker_pid().is_none() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    pool.worker_pid().is_none()
}

async fn run_suite() {
    // (a) PNG matches direct render byte-for-byte.
    let expected_a = svg_to_png_direct(SAMPLE_SVG_A).expect("direct render A");
    let expected_b = svg_to_png_direct(SAMPLE_SVG_B).expect("direct render B");
    assert_eq!(&expected_a[..8], &PNG_MAGIC);
    assert_eq!(&expected_b[..8], &PNG_MAGIC);

    let pool = make_pool(Duration::from_secs(10));
    let actual_a = pool
        .render_svg(SAMPLE_SVG_A)
        .await
        .expect("worker render A");
    assert_eq!(actual_a, expected_a, "worker PNG must match direct render");
    let pid1 = pool.worker_pid().expect("worker PID must be active");
    assert_ne!(pid1, std::process::id(), "worker must run in a child PID");
    println!("test match_direct_render ... ok (pid={pid1})");

    // (b) Consecutive and concurrent renders reuse the same child PID.
    let (res_b, res_a) = tokio::join!(pool.render_svg(SAMPLE_SVG_B), pool.render_svg(SAMPLE_SVG_A));
    assert_eq!(res_b.expect("worker render B"), expected_b);
    assert_eq!(res_a.expect("worker render A2"), expected_a);
    let pid2 = pool.worker_pid().expect("worker PID still active");
    assert_eq!(pid2, pid1, "consecutive renders must reuse same worker PID");
    println!("test reuse_same_pid_consecutive_and_concurrent ... ok (pid1={pid1}, pid2={pid2})");

    // (b2) Batch render handles empty, single, and multi-SVG requests on the same worker PID.
    assert!(pool.render_svg_batch(&[]).await.unwrap().is_empty());
    assert_eq!(
        pool.render_svg_batch(&[SAMPLE_SVG_A]).await.unwrap(),
        vec![expected_a.clone()]
    );
    let batch = pool
        .render_svg_batch(&[SAMPLE_SVG_A, SAMPLE_SVG_B, SAMPLE_SVG_A, SAMPLE_SVG_B])
        .await
        .expect("worker batch render");
    assert_eq!(batch.len(), 4);
    assert_eq!(batch[0], expected_a);
    assert_eq!(batch[1], expected_b);
    assert_eq!(batch[2], expected_a);
    assert_eq!(batch[3], expected_b);
    assert_eq!(pool.worker_pid(), Some(pid1));
    println!("test batch_render_preserves_order_and_pid ... ok (pid={pid1})");

    // (d) Malformed SVG returns Err without killing worker; next valid SVG succeeds on same PID.
    let err = pool
        .render_svg("<svg><unclosed>")
        .await
        .expect_err("malformed SVG must return error");
    assert!(
        matches!(err, RenderError::WorkerError(_)),
        "expected WorkerError, got {err:?}"
    );
    let pid_after_err = pool
        .worker_pid()
        .expect("worker must remain alive after malformed SVG");
    assert_eq!(pid_after_err, pid1, "malformed SVG must not kill worker");
    let recovered = pool
        .render_svg(SAMPLE_SVG_B)
        .await
        .expect("next valid SVG succeeds");
    assert_eq!(recovered, expected_b);
    assert_eq!(pool.worker_pid(), Some(pid1));
    println!("test malformed_svg_recovers_on_same_pid ... ok (pid={pid_after_err}, err={err})");

    // Shutdown terminates worker and subsequent calls return Shutdown.
    pool.shutdown().await;
    assert_eq!(pool.worker_pid(), None);
    assert!(matches!(
        pool.render_svg(SAMPLE_SVG_A).await,
        Err(RenderError::Shutdown)
    ));
    println!("test graceful_shutdown ... ok");

    // (c) Short 150ms idle timeout causes child exit and next render respawns with a NEW PID.
    let idle_pool = make_pool(Duration::from_millis(150));
    let first = idle_pool
        .render_svg(SAMPLE_SVG_A)
        .await
        .expect("idle pool render 1");
    assert_eq!(first, expected_a);
    let first_pid = idle_pool.worker_pid().expect("first idle worker PID");

    let exited = wait_for_worker_exit(&idle_pool, Duration::from_secs(3)).await;
    assert!(
        exited,
        "worker PID {first_pid} did not exit after 150ms idle timeout"
    );

    let second = idle_pool
        .render_svg(SAMPLE_SVG_B)
        .await
        .expect("idle pool render 2");
    assert_eq!(second, expected_b);
    let second_pid = idle_pool.worker_pid().expect("second idle worker PID");
    assert_ne!(
        second_pid, first_pid,
        "respawned worker must have a new PID"
    );
    idle_pool.shutdown().await;
    assert_eq!(idle_pool.worker_pid(), None);
    println!(
        "test idle_exit_and_respawn_new_pid ... ok (first_pid={first_pid}, second_pid={second_pid})"
    );
    println!("worker_pool result: ok. 6 passed; 0 failed");
}

fn main() {
    if std::env::var_os(WORKER_ENV_KEY).is_some() {
        let idle = resolve_worker_idle_timeout();
        if let Err(err) = run_render_worker(idle) {
            eprintln!("sr-render test worker error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime");
    rt.block_on(run_suite());
}
