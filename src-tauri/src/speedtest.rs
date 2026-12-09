use crate::{icmp, stats};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const BASE: &str = "https://speed.cloudflare.com";
const DOWN_STREAMS: usize = 6;
const DOWN_SECS: u64 = 10;
const UP_STREAMS: usize = 4;
const UP_SECS: u64 = 8;
const WARMUP: Duration = Duration::from_secs(1);
const DOWN_SIZES: [u64; 4] = [1_000_000, 5_000_000, 10_000_000, 25_000_000];
const UP_CHUNK_START: usize = 64_000;
const UP_CHUNK_MAX: usize = 4_000_000;

/// Grow the upload chunk while requests finish fast; stay small on slow uplinks so they still finish in time.
pub fn next_chunk(cur: usize, secs: f64) -> usize {
    if secs < 0.5 { (cur * 2).min(UP_CHUNK_MAX) } else { cur }
}

#[derive(Debug, Clone, Serialize)]
pub struct QuickResult {
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub idle_ping_ms: f64,
    pub jitter_ms: f64,
    pub loss_pct: f64,
    pub loaded_ping_ms: f64,
    pub grade: stats::Grade,
    pub gateway_loss_pct: Option<f64>,
    pub gateway_rtts_ms: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub pct: u8,
    pub live_mbps: Option<f64>,
    /// Latest HTTP ping: idle during "ping", under load during "download" (the UI marks lag spikes with it).
    pub ping_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub enum TestError {
    Offline,
    /// Server rate-limited us (HTTP 429): a retry later will work.
    Busy,
    Server(String),
}

impl std::fmt::Display for TestError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            TestError::Offline => write!(f, "Not connected to the internet"),
            TestError::Busy => write!(f, "The speed test server is busy. Try again in a minute."),
            TestError::Server(e) => write!(f, "Speed test server problem: {e}"),
        }
    }
}

pub async fn run(progress: impl Fn(Progress) + Send + Sync + 'static) -> Result<QuickResult, TestError> {
    run_against(BASE, Duration::from_secs(5), progress).await
}

fn map_err(e: reqwest::Error) -> TestError {
    // No HTTP status = never reached the server (no route, reset by firewall/captive portal, timeout).
    match e.status() {
        None => TestError::Offline,
        Some(s) if s.as_u16() == 429 => TestError::Busy,
        Some(_) => TestError::Server(e.to_string()),
    }
}

/// One small request; time to full response = HTTP round trip.
async fn http_ping(c: &reqwest::Client, base: &str) -> Result<f64, reqwest::Error> {
    let t = Instant::now();
    c.get(format!("{base}/__down?bytes=0")).send().await?.error_for_status()?.bytes().await?;
    Ok(t.elapsed().as_secs_f64() * 1000.0)
}

pub async fn run_against(
    base: &str,
    connect_timeout: Duration,
    progress: impl Fn(Progress) + Send + Sync + 'static,
) -> Result<QuickResult, TestError> {
    let progress = Arc::new(progress);
    let c = reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| TestError::Server(e.to_string()))?;

    // Phase 1: idle ping; first request decides "offline".
    progress(Progress { phase: "ping", pct: 0, live_mbps: None, ping_ms: None });
    let first = tokio::time::timeout(connect_timeout * 2, http_ping(&c, base))
        .await
        .map_err(|_| TestError::Offline)?
        .map_err(map_err)?;
    let mut idle = vec![first];
    for i in 1..20 {
        let ms = http_ping(&c, base).await.ok();
        if let Some(ms) = ms { idle.push(ms); }
        progress(Progress { phase: "ping", pct: (i * 5) as u8, live_mbps: None, ping_ms: ms });
    }
    // ICMP loss to internet and gateway, in parallel, before load.
    let gw = icmp::default_gateway();
    let inet = tokio::task::spawn_blocking(|| icmp::ping("1.1.1.1".parse().unwrap(), 100, 1000));
    // Many routers ignore ping: probe 5 first, skip the gateway check if none answer.
    let gwp = tokio::task::spawn_blocking(move || {
        let g = gw?;
        let probe = icmp::ping(g, 5, 500);
        if probe.received == 0 { return None; }
        let mut rest = icmp::ping(g, 95, 500);
        rest.sent += probe.sent;
        rest.received += probe.received;
        rest.rtts_ms.splice(0..0, probe.rtts_ms);
        Some(rest)
    });
    let inet = inet.await.unwrap_or_default();
    let gwp = gwp.await.ok().flatten();

    // Phase 2: download with loaded-latency probe.
    let (down_mbps, loaded) = download(&c, base, progress.clone()).await?;
    let loaded_ms = stats::median(&loaded).unwrap_or(0.0);

    // Phase 3: upload.
    let up_mbps = upload(&c, base, progress.clone()).await?;

    // Shown ping/jitter come from ICMP (what games feel); bufferbloat compares HTTP idle vs HTTP loaded.
    let http_idle = stats::median(&idle).unwrap_or(0.0);
    let icmp_ping = stats::median(&inet.rtts_ms);
    let added = if loaded.is_empty() { 0.0 } else { (loaded_ms - http_idle).max(0.0) };
    let shown_ping = icmp_ping.unwrap_or(http_idle);
    Ok(QuickResult {
        down_mbps,
        up_mbps,
        idle_ping_ms: shown_ping,
        jitter_ms: stats::jitter(&inet.rtts_ms).or(stats::jitter(&idle)).unwrap_or(0.0),
        loss_pct: stats::loss_pct(inet.sent, inet.received),
        loaded_ping_ms: shown_ping + added,
        grade: stats::bufferbloat_grade(0.0, added),
        gateway_loss_pct: gwp.as_ref().map(|p| stats::loss_pct(p.sent, p.received)),
        gateway_rtts_ms: gwp.map(|p| p.rtts_ms).unwrap_or_default(),
    })
}

/// Returns (Mbps, latency samples taken under load).
/// Error replies (e.g. 429 bodies) are never counted as speed; a 429 makes the whole test `Busy`.
async fn download(c: &reqwest::Client, base: &str, progress: Arc<dyn Fn(Progress) + Send + Sync>) -> Result<(f64, Vec<f64>), TestError> {
    let loaded = Arc::new(Mutex::new(Vec::new()));
    let bytes = Arc::new(AtomicU64::new(0));
    let busy = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let end = start + Duration::from_secs(DOWN_SECS);
    let mut tasks = Vec::new();
    for _ in 0..DOWN_STREAMS {
        let (c, base, bytes, busy) = (c.clone(), base.to_string(), bytes.clone(), busy.clone());
        tasks.push(tokio::spawn(async move {
            let (mut i, mut cap) = (0, DOWN_SIZES.len() - 1);
            while Instant::now() < end {
                let k = i.min(cap);
                let size = DOWN_SIZES[k];
                i += 1;
                let Ok(mut resp) = c.get(format!("{base}/__down?bytes={size}")).send().await else { break };
                if !resp.status().is_success() {
                    // A busy IP may be refused big requests only: step down, give up only at the smallest size.
                    if resp.status().as_u16() == 429 && k > 0 { cap = k - 1; continue; }
                    if resp.status().as_u16() == 429 { busy.store(true, Ordering::Relaxed); }
                    break;
                }
                while let Ok(Some(chunk)) = resp.chunk().await {
                    if start.elapsed() > WARMUP { bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed); }
                    if Instant::now() >= end { break; }
                }
            }
        }));
    }
    // Loaded-latency probe while streams run.
    let (pc, pbase, pl) = (c.clone(), base.to_string(), loaded.clone());
    let probe = tokio::spawn(async move {
        tokio::time::sleep(WARMUP).await;
        while Instant::now() < end {
            if let Ok(ms) = http_ping(&pc, &pbase).await { pl.lock().unwrap().push(ms); }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
    while Instant::now() < end && !(busy.load(Ordering::Relaxed) && tasks.iter().all(|t| t.is_finished())) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let secs = start.elapsed().saturating_sub(WARMUP).as_secs_f64();
        let pct = (start.elapsed().as_secs_f64() / DOWN_SECS as f64 * 100.0).min(100.0) as u8;
        let ping_ms = loaded.lock().unwrap().last().copied();
        progress(Progress { phase: "download", pct, live_mbps: Some(stats::mbps(bytes.load(Ordering::Relaxed), secs)), ping_ms });
    }
    for t in tasks { let _ = t.await; }
    probe.abort();
    if busy.load(Ordering::Relaxed) { return Err(TestError::Busy); }
    let secs = (start.elapsed().saturating_sub(WARMUP)).as_secs_f64();
    let samples = loaded.lock().unwrap().clone();
    Ok((stats::mbps(bytes.load(Ordering::Relaxed), secs), samples))
}

async fn upload(c: &reqwest::Client, base: &str, progress: Arc<dyn Fn(Progress) + Send + Sync>) -> Result<f64, TestError> {
    let bytes = Arc::new(AtomicU64::new(0));
    let busy = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let end = start + Duration::from_secs(UP_SECS);
    let body = bytes::Bytes::from(vec![0u8; UP_CHUNK_MAX]);
    let mut tasks = Vec::new();
    for _ in 0..UP_STREAMS {
        let (c, base, bytes, body, busy) = (c.clone(), base.to_string(), bytes.clone(), body.clone(), busy.clone());
        tasks.push(tokio::spawn(async move {
            let mut size = UP_CHUNK_START;
            while Instant::now() < end {
                let t = Instant::now();
                let Ok(resp) = c.post(format!("{base}/__up")).body(body.slice(0..size)).send().await else { break };
                if !resp.status().is_success() {
                    if resp.status().as_u16() == 429 { busy.store(true, Ordering::Relaxed); }
                    break;
                }
                if start.elapsed() > WARMUP { bytes.fetch_add(size as u64, Ordering::Relaxed); }
                size = next_chunk(size, t.elapsed().as_secs_f64());
            }
        }));
    }
    while Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let secs = start.elapsed().saturating_sub(WARMUP).as_secs_f64();
        let pct = (start.elapsed().as_secs_f64() / UP_SECS as f64 * 100.0).min(100.0) as u8;
        progress(Progress { phase: "upload", pct, live_mbps: Some(stats::mbps(bytes.load(Ordering::Relaxed), secs)), ping_ms: None });
    }
    for t in tasks { let _ = t.await; }
    if busy.load(Ordering::Relaxed) { return Err(TestError::Busy); }
    Ok(stats::mbps(bytes.load(Ordering::Relaxed), start.elapsed().saturating_sub(WARMUP).as_secs_f64()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Local HTTP server that answers every request with 429.
    fn rate_limited_server() -> String { server(|_| false) }

    /// Local HTTP server: requests where `ok(request line)` is true get 200 + 1000 bytes, the rest 429.
    fn server(ok: fn(&str) -> bool) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                std::thread::spawn(move || {
                    use std::io::{Read, Write};
                    let mut s = s;
                    let mut buf = [0u8; 2048];
                    while let Ok(n) = s.read(&mut buf) {
                        if n == 0 { break; }
                        let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                        let line = req.lines().next().unwrap_or("");
                        let _ = if ok(line) {
                            s.write_all(&[b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n".as_slice(), &[0u8; 1000]].concat())
                        } else {
                            s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 17\r\n\r\nrate limited body")
                        };
                    }
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn big_chunks_refused_falls_back_to_small() {
        // Cloudflare may refuse >=10 MB requests from a busy IP while serving 1 MB ones.
        let base = server(|line| line.contains("bytes=1000000 "));
        let r = download(&reqwest::Client::new(), &base, Arc::new(|_| {})).await;
        assert!(matches!(r, Ok((m, _)) if m > 0.0), "{:?}", r.map(|x| x.0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rate_limited_download_is_an_error_not_a_speed() {
        let c = reqwest::Client::new();
        let started = Instant::now();
        let r = download(&c, &rate_limited_server(), Arc::new(|_| {})).await;
        assert!(started.elapsed() < Duration::from_secs(3), "should give up fast, not wait out the test");
        assert!(matches!(r, Err(TestError::Busy)), "{:?}", r.map(|x| x.0));
    }

    #[test]
    fn upload_chunk_adapts() {
        assert_eq!(next_chunk(64_000, 0.2), 128_000); // fast Ã¢â€ â€™ double
        assert_eq!(next_chunk(64_000, 3.0), 64_000); // slow Ã¢â€ â€™ keep small so slow uplinks still count
        assert_eq!(next_chunk(4_000_000, 0.1), 4_000_000); // capped
        assert!(UP_CHUNK_START <= 64_000);
    }

    #[tokio::test]
    async fn offline_fails_fast() {
        let t = Instant::now();
        let r = run_against("http://10.255.255.1", Duration::from_secs(2), |_| {}).await;
        assert!(matches!(r, Err(TestError::Offline)), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs network"]
    async fn live_quick_test() {
        let r = run(|_| {}).await.unwrap();
        println!("{r:#?}");
        assert!(r.down_mbps > 0.0);
    }
}
