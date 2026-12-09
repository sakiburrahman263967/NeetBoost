//! BDIX server list + async reachability probe.
//!
//! Probe = TCP connect time, then (for plain http) a tiny HTTP request to get
//! the status code and time-to-first-byte. https servers get TCP-connect only
//! for now (TLS probe comes later with rustls).

use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Semaphore};
use tokio::time::timeout;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Category {
    #[serde(rename = "M")]
    Media,
    #[serde(rename = "T")]
    LiveTv,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Server {
    pub title: String,
    pub url: String,
    pub cat: Category,
}

#[derive(Debug, Deserialize)]
struct ListFile {
    #[allow(dead_code)]
    version: u32,
    servers: Vec<Server>,
}

/// Parse the JSON server list (`{"version":1,"servers":[...]}`).
pub fn parse_list(json: &str) -> Result<Vec<Server>, serde_json::Error> {
    Ok(serde_json::from_str::<ListFile>(json)?.servers)
}

/// The list shipped with the app.
pub fn default_list() -> Vec<Server> {
    parse_list(include_str!("../../../assets/bdix_servers.json")).expect("bundled list is valid")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Online,
    Offline,
}

/// Where a server lives, to explain "works only on one ISP".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scope {
    /// 10.x / 172.16-31.x / 192.168.x — only reachable inside one ISP's network.
    PrivateIp,
    Public,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeResult {
    pub title: String,
    pub url: String,
    pub cat: Category,
    pub scope: Scope,
    pub status: Status,
    pub tcp_ms: Option<u32>,
    pub ttfb_ms: Option<u32>,
    pub http_code: Option<u16>,
}

impl ProbeResult {
    /// Best single latency number for ranking.
    pub fn ms(&self) -> Option<u32> {
        self.tcp_ms
    }
}

pub fn scope_of(url: &str) -> Scope {
    let host = Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_owned));
    match host.and_then(|h| h.parse::<IpAddr>().ok()) {
        Some(IpAddr::V4(ip)) if ip.is_private() => Scope::PrivateIp,
        _ => Scope::Public,
    }
}

#[derive(Debug, Clone)]
pub struct ProbeConfig {
    pub timeout: Duration,
    pub concurrency: usize,
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self { timeout: Duration::from_millis(3000), concurrency: 64 }
    }
}

fn ms(d: Duration) -> u32 {
    d.as_millis().min(u32::MAX as u128) as u32
}

/// Probe one server.
pub async fn probe(server: &Server, cfg: &ProbeConfig) -> ProbeResult {
    let mut r = ProbeResult {
        title: server.title.clone(),
        url: server.url.clone(),
        cat: server.cat,
        scope: scope_of(&server.url),
        status: Status::Offline,
        tcp_ms: None,
        ttfb_ms: None,
        http_code: None,
    };
    let Ok(u) = Url::parse(&server.url) else { return r };
    let Some(host) = u.host_str() else { return r };
    let https = u.scheme() == "https";
    let port = u.port_or_known_default().unwrap_or(80);

    let t0 = Instant::now();
    let conn = timeout(cfg.timeout, TcpStream::connect((host, port))).await;
    let Ok(Ok(mut stream)) = conn else { return r };
    r.tcp_ms = Some(ms(t0.elapsed()));
    r.status = Status::Online;

    if https {
        drop(stream);
        // Reachability probe only: no data is sent, so certificate errors are tolerated.
        let t1 = Instant::now();
        let resp = probe_client().get(&server.url).header("Range", "bytes=0-0").timeout(cfg.timeout).send().await;
        if let Ok(resp) = resp {
            r.ttfb_ms = Some(ms(t1.elapsed()));
            r.http_code = Some(resp.status().as_u16());
        }
        return r;
    }

    let path = match u.query() {
        Some(q) => format!("{}?{}", u.path(), q),
        None => u.path().to_string(),
    };
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: NetBoost/0.1\r\nRange: bytes=0-0\r\nConnection: close\r\n\r\n"
    );
    let t1 = Instant::now();
    if timeout(cfg.timeout, stream.write_all(req.as_bytes())).await.is_err() {
        return r;
    }
    let mut buf = [0u8; 64];
    if let Ok(Ok(n)) = timeout(cfg.timeout, stream.read(&mut buf)).await {
        if n > 0 {
            r.ttfb_ms = Some(ms(t1.elapsed()));
            r.http_code = parse_status(&buf[..n]);
        }
    }
    r
}

fn parse_status(buf: &[u8]) -> Option<u16> {
    let s = std::str::from_utf8(buf).ok()?;
    let line = s.lines().next()?;
    if !line.starts_with("HTTP/") {
        return None;
    }
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Probe many servers concurrently. Results are sent on `tx` as they finish;
/// the full list is also returned, sorted online-first by latency.
pub async fn scan(
    servers: Vec<Server>,
    cfg: ProbeConfig,
    tx: Option<mpsc::UnboundedSender<ProbeResult>>,
) -> Vec<ProbeResult> {
    let sem = Arc::new(Semaphore::new(cfg.concurrency.max(1)));
    let cfg = Arc::new(cfg);
    let mut set = tokio::task::JoinSet::new();
    for s in servers {
        let sem = sem.clone();
        let cfg = cfg.clone();
        let tx = tx.clone();
        set.spawn(async move {
            let _p = sem.acquire_owned().await.expect("semaphore open");
            let r = probe(&s, &cfg).await;
            if let Some(tx) = tx {
                let _ = tx.send(r.clone());
            }
            r
        });
    }
    let mut out = Vec::new();
    while let Some(Ok(r)) = set.join_next().await {
        out.push(r);
    }
    sort_results(&mut out);
    out
}

pub fn sort_results(v: &mut [ProbeResult]) {
    v.sort_by_key(|r| match r.status {
        Status::Online => (0, r.ms().unwrap_or(u32::MAX)),
        Status::Offline => (1, 0),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn bundled_list_has_414() {
        let l = default_list();
        assert_eq!(l.len(), 414);
        assert_eq!(l.iter().filter(|s| s.cat == Category::LiveTv).count(), 74);
    }

    #[test]
    fn scope_detection() {
        assert_eq!(scope_of("http://10.1.1.1/Data"), Scope::PrivateIp);
        assert_eq!(scope_of("http://172.16.50.4"), Scope::PrivateIp);
        assert_eq!(scope_of("http://192.168.100.5/x"), Scope::PrivateIp);
        assert_eq!(scope_of("http://103.58.73.6"), Scope::Public);
        assert_eq!(scope_of("http://ftpbd.net"), Scope::Public);
    }

    #[test]
    fn status_line() {
        assert_eq!(parse_status(b"HTTP/1.1 206 Partial Content\r\n"), Some(206));
        assert_eq!(parse_status(b"garbage"), None);
    }

    #[tokio::test]
    async fn probes_local_server_and_dead_port() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = [0u8; 512];
                    let _ = s.read(&mut b).await;
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await;
                });
            }
        });
        let live = Server { title: "live".into(), url: format!("http://127.0.0.1:{port}/"), cat: Category::Media };
        // port 1 on loopback: nothing listens
        let dead = Server { title: "dead".into(), url: "http://127.0.0.1:1/".into(), cat: Category::Media };
        let res = scan(vec![dead, live], ProbeConfig::default(), None).await;
        assert_eq!(res[0].title, "live");
        assert_eq!(res[0].status, Status::Online);
        assert_eq!(res[0].http_code, Some(200));
        assert!(res[0].tcp_ms.is_some() && res[0].ttfb_ms.is_some());
        assert_eq!(res[1].status, Status::Offline);
    }

    #[test]
    fn url_normalizing() {
        assert_eq!(normalize_url("FTP.Example.com/").as_deref(), Some("http://ftp.example.com"));
        assert_eq!(normalize_url("http://10.1.1.1/Data/").as_deref(), Some("http://10.1.1.1/Data/"));
        assert_eq!(normalize_url("https://a.b/x?y=1").as_deref(), Some("https://a.b/x?y=1"));
        assert_eq!(normalize_url("ftp://a.b"), None);
        assert_eq!(normalize_url("not a url"), None);
        assert_eq!(normalize_url(""), None);
    }

    #[test]
    fn bulk_import_dedupes_and_counts() {
        let existing = vec![Server { title: "old".into(), url: "http://10.0.0.1".into(), cat: Category::Media }];
        let text = "# comment\nMy FTP | 172.16.1.5/movies\nhttp://10.0.0.1/\nCool TV, http://tv.example.com:8080/live\nhttp://tv.example.com:8080/live\nbroken line here\nftp.dhaka.net\n";
        let r = parse_bulk(text, Category::LiveTv, &existing);
        assert_eq!(r.duplicates, 2);
        assert_eq!(r.invalid, 1);
        let t: Vec<_> = r.added.iter().map(|s| (s.title.as_str(), s.url.as_str())).collect();
        assert_eq!(t, vec![("My FTP", "http://172.16.1.5/movies"), ("Cool TV", "http://tv.example.com:8080/live"), ("ftp.dhaka.net", "http://ftp.dhaka.net")]);
        assert!(r.added.iter().all(|s| s.cat == Category::LiveTv));
    }

    #[test]
    fn remote_list_rules() {
        let ok = r#"{"version":5,"servers":[{"title":"a","url":"http://a.b","cat":"M"}]}"#;
        assert_eq!(parse_remote(ok, 4).unwrap().0, 5);
        assert_eq!(parse_remote(ok, 5), Err("ALREADY UP TO DATE".into()));
        assert!(parse_remote(r#"{"version":9,"servers":[]}"#, 1).is_err());
        assert!(parse_remote(r#"{"version":9,"servers":[{"title":"x","url":"javascript:1","cat":"M"}]}"#, 1).is_err());
        assert!(parse_remote("nope", 0).is_err());
        assert_eq!(bundled_version(), 1);
    }

    #[test]
    fn finds_file_links() {
        let html = r#"<a href="../">up</a><a href="notes.txt">n</a><a href='Movies/Film.2020.MKV?x=1'>f</a>"#;
        assert_eq!(find_file_link(html, "http://h/dir/").as_deref(), Some("http://h/dir/Movies/Film.2020.MKV?x=1"));
        assert_eq!(find_file_link("<a href=\"a.txt\">", "http://h/"), None);
    }

    async fn spawn_http(routes: fn(&str) -> (String, Vec<u8>)) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut b = [0u8; 2048];
                    let n = s.read(&mut b).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&b[..n]).to_string();
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (ctype, body) = routes(&path);
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                    let _ = s.write_all(head.as_bytes()).await;
                    for ch in body.chunks(65536) {
                        if s.write_all(ch).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn server_speed_follows_directory_link() {
        let port = spawn_http(|p| {
            if p == "/dir/" {
                ("text/html".into(), b"<a href=\"big.mkv\">big</a>".to_vec())
            } else if p == "/dir/big.mkv" {
                ("application/octet-stream".into(), vec![7u8; 6_000_000])
            } else {
                ("text/html".into(), b"<html>nothing</html>".to_vec())
            }
        })
        .await;
        let v = server_speed(&format!("http://127.0.0.1:{port}/dir/"), 4_000_000, Duration::from_secs(5)).await.unwrap();
        assert!(v > 1.0, "loopback should be fast, got {v}");
        let e = server_speed(&format!("http://127.0.0.1:{port}/empty"), 1_000_000, Duration::from_secs(3)).await;
        assert_eq!(e, Err("NO FILE FOUND".into()));
    }

}


// ---------------------------------------------------------------- shared HTTP client

fn probe_client() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent("NetBoost/0.1")
            .danger_accept_invalid_certs(true) // reachability/speed probing of ISP servers, never sends user data
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .expect("http client")
    })
}

// ---------------------------------------------------------------- list management

/// Canonical form used to detect duplicates: scheme added, host lowercased, no trailing slash.
pub fn normalize_url(input: &str) -> Option<String> {
    let t = input.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    let with_scheme = if t.contains("://") { t.to_string() } else { format!("http://{t}") };
    let u = Url::parse(&with_scheme).ok()?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return None;
    }
    let mut s = u.to_string(); // Url already lowercases scheme + host
    if s.ends_with('/') && u.path() == "/" && u.query().is_none() {
        s.pop();
    }
    Some(s)
}

#[derive(Debug, Default, PartialEq)]
pub struct ImportReport {
    pub added: Vec<Server>,
    pub duplicates: usize,
    pub invalid: usize,
}

/// Parse pasted text. Each line: `URL`, `Title | URL`, `Title, URL` or `Title<TAB>URL`.
/// Lines starting with `#` are ignored. Servers already in `existing` (or repeated) count as duplicates.
pub fn parse_bulk(text: &str, cat: Category, existing: &[Server]) -> ImportReport {
    let mut seen: std::collections::HashSet<String> = existing.iter().filter_map(|s| normalize_url(&s.url)).collect();
    let mut rep = ImportReport::default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (title, url) = match line.rsplit_once(['|', '\t']).or_else(|| line.rsplit_once(", ")) {
            Some((t, u)) => (t.trim().to_string(), u.trim()),
            None => (String::new(), line),
        };
        let Some(norm) = normalize_url(url) else {
            rep.invalid += 1;
            continue;
        };
        if !seen.insert(norm.clone()) {
            rep.duplicates += 1;
            continue;
        }
        let title = if title.is_empty() {
            Url::parse(&norm).ok().and_then(|u| u.host_str().map(str::to_owned)).unwrap_or_else(|| norm.clone())
        } else {
            title
        };
        rep.added.push(Server { title, url: norm, cat });
    }
    rep
}

/// Remote list rules: version must be newer, 1..=5000 entries, every URL http(s). Returns the servers.
pub fn parse_remote(json: &str, local_version: u32) -> Result<(u32, Vec<Server>), String> {
    let f: ListFile = serde_json::from_str(json).map_err(|e| format!("BAD JSON: {e}"))?;
    if f.version <= local_version {
        return Err("ALREADY UP TO DATE".into());
    }
    if f.servers.is_empty() || f.servers.len() > 5000 {
        return Err("BAD LIST SIZE".into());
    }
    // machine-generated list: demand an explicit http(s) scheme (user imports are more lenient)
    let strict_ok = |u: &str| (u.starts_with("http://") || u.starts_with("https://")) && normalize_url(u).is_some();
    if !f.servers.iter().all(|s| strict_ok(&s.url)) {
        return Err("LIST HAS INVALID URL".into());
    }
    Ok((f.version, f.servers))
}

/// Version number of the bundled list.
pub fn bundled_version() -> u32 {
    serde_json::from_str::<ListFile>(include_str!("../../../assets/bdix_servers.json")).map_or(0, |f| f.version)
}

// ---------------------------------------------------------------- real download speed per server

const FILE_EXT: [&str; 14] = [
    ".mkv", ".mp4", ".avi", ".iso", ".zip", ".rar", ".7z", ".bin", ".img", ".exe", ".apk", ".tar", ".gz", ".ts",
];

/// First link in an HTML directory listing that looks like a big file.
pub fn find_file_link(html: &str, base: &str) -> Option<String> {
    let base = Url::parse(base).ok()?;
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("href=") {
        let start = from + i + 5;
        from = start;
        let q = lower.as_bytes().get(start).copied()?;
        if q != b'"' && q != b'\'' {
            continue;
        }
        let rest = &html[start + 1..];
        let Some(end) = rest.find(q as char) else { continue };
        let href = &rest[..end];
        let path = href.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
        if FILE_EXT.iter().any(|e| path.ends_with(e)) {
            return base.join(href).ok().map(|u| u.to_string());
        }
    }
    None
}

/// Download up to `max_bytes` (or `max_time`) and return MB/s measured from the first byte.
/// Directory pages are searched for a file link first; streams (live TV) are sampled directly.
pub async fn server_speed(url: &str, max_bytes: u64, max_time: Duration) -> Result<f64, String> {
    let c = probe_client();
    let resp = timeout(max_time, c.get(url).send()).await.map_err(|_| "TIMEOUT")?.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    let is_html = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/html"));
    let resp = if is_html {
        let body = timeout(max_time, resp.text()).await.map_err(|_| "TIMEOUT")?.map_err(|e| e.to_string())?;
        let link = find_file_link(&body, url).ok_or("NO FILE FOUND")?;
        let r = timeout(max_time, c.get(&link).send()).await.map_err(|_| "TIMEOUT")?.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("HTTP {}", r.status().as_u16()));
        }
        r
    } else {
        resp
    };
    let mut resp = resp;
    let (mut got, mut t0) = (0u64, None::<Instant>);
    let deadline = Instant::now() + max_time;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match timeout(left, resp.chunk()).await {
            Ok(Ok(Some(ch))) => {
                if t0.is_none() {
                    t0 = Some(Instant::now()); // clock starts at first byte, excluding connect/TTFB
                    continue;
                }
                got += ch.len() as u64;
                if got >= max_bytes {
                    break;
                }
            }
            Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
        }
    }
    let secs = t0.map_or(0.0, |t| t.elapsed().as_secs_f64());
    if got < 64 * 1024 || secs <= 0.0 {
        return Err("FILE TOO SMALL".into());
    }
    Ok(got as f64 / 1_000_000.0 / secs)
}

/// Deterministic fake results for UI layout review (NOT a real scan).
pub fn probe_sample(list: &[Server]) -> Vec<ProbeResult> {
    let mut v: Vec<ProbeResult> = list
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let on = (i * 7 + 3) % 5 < 2;
            ProbeResult {
                title: s.title.clone(),
                url: s.url.clone(),
                cat: s.cat,
                scope: scope_of(&s.url),
                status: if on { Status::Online } else { Status::Offline },
                tcp_ms: on.then(|| 4 + ((i * 13) % 90) as u32),
                ttfb_ms: None,
                http_code: on.then_some(200),
            }
        })
        .collect();
    sort_results(&mut v);
    v
}
