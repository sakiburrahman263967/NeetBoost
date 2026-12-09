//! Speed test: TCP ping (latency/jitter/loss), multi-stream download & upload.

use bytes::Bytes;
use futures_util::stream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout};

#[derive(Debug, Clone, PartialEq)]
pub struct PingStats {
    pub min_ms: f64,
    pub avg_ms: f64,
    pub max_ms: f64,
    pub jitter_ms: f64,
    pub loss_pct: f64,
    pub sent: u32,
}

/// Latency stats from samples (None = lost probe). Jitter = mean |Δ| of consecutive samples.
pub fn ping_stats(samples: &[Option<f64>]) -> Option<PingStats> {
    let ok: Vec<f64> = samples.iter().flatten().copied().collect();
    if ok.is_empty() {
        return None;
    }
    let sum: f64 = ok.iter().sum();
    let jitter = if ok.len() > 1 {
        ok.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (ok.len() - 1) as f64
    } else {
        0.0
    };
    Some(PingStats {
        min_ms: ok.iter().cloned().fold(f64::MAX, f64::min),
        avg_ms: sum / ok.len() as f64,
        max_ms: ok.iter().cloned().fold(0.0, f64::max),
        jitter_ms: jitter,
        loss_pct: (samples.len() - ok.len()) as f64 * 100.0 / samples.len() as f64,
        sent: samples.len() as u32,
    })
}

/// TCP-connect "ping" (no raw sockets needed, works on Android without root).
pub async fn tcp_ping(host: &str, port: u16, count: u32, per_try: Duration) -> Option<PingStats> {
    let mut samples = Vec::new();
    for _ in 0..count {
        let t = Instant::now();
        let ok = matches!(timeout(per_try, TcpStream::connect((host, port))).await, Ok(Ok(_)));
        samples.push(ok.then(|| t.elapsed().as_secs_f64() * 1000.0));
        sleep(Duration::from_millis(50)).await;
    }
    ping_stats(&samples)
}

#[derive(Debug, Clone)]
pub struct SpeedConfig {
    pub streams: usize,
    pub duration: Duration,
    /// Initial period ignored (TCP slow start).
    pub ramp: Duration,
}

impl Default for SpeedConfig {
    fn default() -> Self {
        Self { streams: 4, duration: Duration::from_secs(10), ramp: Duration::from_secs(2) }
    }
}

pub fn mbps(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.0 { 0.0 } else { bytes as f64 * 8.0 / 1_000_000.0 / secs }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent("NetBoost/0.1")
        .connect_timeout(Duration::from_secs(5))
        .build()
        .expect("client")
}

/// Shared driver: run `streams` workers until the deadline, measure bytes after ramp.
async fn drive<F, Fut>(cfg: &SpeedConfig, counter: Arc<AtomicU64>, stop: Arc<AtomicBool>, worker: F) -> f64
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let mut tasks = Vec::new();
    for _ in 0..cfg.streams.max(1) {
        tasks.push(tokio::spawn(worker()));
    }
    sleep(cfg.ramp).await;
    let (b0, t0) = (counter.load(Ordering::Relaxed), Instant::now());
    sleep(cfg.duration.saturating_sub(cfg.ramp)).await;
    let (b1, secs) = (counter.load(Ordering::Relaxed), t0.elapsed().as_secs_f64());
    stop.store(true, Ordering::Relaxed);
    for t in tasks {
        t.abort();
    }
    mbps(b1.saturating_sub(b0), secs)
}

/// Download speed in Mbit/s. `url` should serve a large body (re-requested if it ends).
pub async fn download(url: &str, cfg: &SpeedConfig) -> Result<f64, String> {
    let c = client();
    // fail fast if the server is not usable
    let probe = c.get(url).send().await.map_err(|e| e.to_string())?;
    if !probe.status().is_success() {
        return Err(format!("HTTP {}", probe.status()));
    }
    drop(probe);
    let counter = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (u, cn, st) = (url.to_string(), counter.clone(), stop.clone());
    let speed = drive(cfg, counter.clone(), stop.clone(), move || {
        let (c, u, cn, st) = (c.clone(), u.clone(), cn.clone(), st.clone());
        async move {
            while !st.load(Ordering::Relaxed) {
                let Ok(mut r) = c.get(&u).send().await else { return };
                while let Ok(Some(chunk)) = r.chunk().await {
                    cn.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    if st.load(Ordering::Relaxed) {
                        return;
                    }
                }
            }
        }
    })
    .await;
    if counter.load(Ordering::Relaxed) == 0 {
        return Err("no data received".into());
    }
    Ok(speed)
}

/// Upload speed in Mbit/s. POSTs generated data; bytes are counted as they are handed to the socket.
pub async fn upload(url: &str, cfg: &SpeedConfig) -> Result<f64, String> {
    let c = client();
    let counter = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (u, cn, st) = (url.to_string(), counter.clone(), stop.clone());
    let speed = drive(cfg, counter.clone(), stop.clone(), move || {
        let (c, u, cn, st) = (c.clone(), u.clone(), cn.clone(), st.clone());
        async move {
            while !st.load(Ordering::Relaxed) {
                const CHUNK: usize = 64 * 1024;
                const N: usize = 160; // ~10 MB per request
                let (cn2, st2) = (cn.clone(), st.clone());
                let body = stream::unfold(0usize, move |i| {
                    let (cn, st) = (cn2.clone(), st2.clone());
                    async move {
                        if i >= N || st.load(Ordering::Relaxed) {
                            return None;
                        }
                        cn.fetch_add(CHUNK as u64, Ordering::Relaxed);
                        Some((Ok::<_, std::io::Error>(Bytes::from(vec![0x5Au8; CHUNK])), i + 1))
                    }
                });
                let req = c
                    .post(&u)
                    .header("Content-Length", CHUNK * N)
                    .body(reqwest::Body::wrap_stream(body));
                if req.send().await.is_err() {
                    return;
                }
            }
        }
    })
    .await;
    if counter.load(Ordering::Relaxed) == 0 {
        return Err("no data sent".into());
    }
    Ok(speed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_math() {
        let s = ping_stats(&[Some(10.0), Some(20.0), None, Some(15.0)]).unwrap();
        assert_eq!((s.min_ms, s.max_ms), (10.0, 20.0));
        assert_eq!(s.avg_ms, 15.0);
        assert_eq!(s.jitter_ms, 7.5); // (10 + 5) / 2
        assert_eq!(s.loss_pct, 25.0);
        assert!(ping_stats(&[None, None]).is_none());
    }

    #[test]
    fn mbps_math() {
        assert_eq!(mbps(1_250_000, 1.0), 10.0);
        assert_eq!(mbps(5, 0.0), 0.0);
    }

    #[tokio::test]
    async fn download_against_local_server() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = [0u8; 1024];
                    let _ = s.read(&mut b).await;
                    let n = 20_000_000usize;
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {n}\r\n\r\n").as_bytes()).await;
                    let chunk = vec![1u8; 65536];
                    let mut sent = 0;
                    while sent < n {
                        if s.write_all(&chunk).await.is_err() { break; }
                        sent += chunk.len();
                    }
                });
            }
        });
        let cfg = SpeedConfig { streams: 2, duration: Duration::from_millis(1200), ramp: Duration::from_millis(300) };
        let v = download(&format!("http://127.0.0.1:{port}/"), &cfg).await.unwrap();
        assert!(v > 10.0, "loopback should be fast, got {v}");
    }
}
