pub use reqwest::Client as HttpClient;
use crate::Result;
use futures_util::{stream, StreamExt};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr},
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    time::{Duration, Instant},
};
use tokio::{net::TcpStream, time::timeout};

pub const CLOUD: &str = "https://speed.cloudflare.com/";
const MAX_LIST_BYTES: usize = 512 * 1024;
pub type Cancel = Arc<AtomicBool>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Server {
    pub title: String,
    pub url: String,
    pub cat: Category,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Category {
    #[serde(rename = "M")]
    Media,
    #[serde(rename = "T")]
    Tv,
}

#[derive(Deserialize)]
struct ServerFile {
    version: u32,
    servers: Vec<Server>,
}

pub fn bundled() -> Result<Vec<Server>> {
    parse_list(include_bytes!("../../../assets/bdix_servers.json"))
}

pub fn parse_list(bytes: &[u8]) -> Result<Vec<Server>> {
    if bytes.len() > MAX_LIST_BYTES {
        return Err("Server list exceeds 512 KiB".into());
    }
    let file: ServerFile = serde_json::from_slice(bytes)?;
    if file.version != 1 || file.servers.is_empty() || file.servers.len() > 2000 {
        return Err("Unsupported or empty server list".into());
    }
    let mut urls = HashSet::new();
    for server in &file.servers {
        if server.title.trim().is_empty() || server.title.len() > 300 {
            return Err("Invalid server title".into());
        }
        endpoint(&server.url)?;
        if !urls.insert(server.url.trim()) {
            return Err("Duplicate server URL".into());
        }
    }
    Ok(file.servers)
}

pub fn endpoint(value: &str) -> Result<Url> {
    let mut url = Url::parse(value.trim())?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port() == Some(0)
    {
        return Err("Enter an HTTP(S) URL without credentials".into());
    }
    url.set_fragment(None);
    Ok(url)
}

pub fn parse_import(text: &str, category: Category) -> Result<Vec<Server>> {
    if text.len() > 128 * 1024 {
        return Err("Import exceeds 128 KiB".into());
    }
    let mut parsed = Vec::new();
    let mut seen = HashSet::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if parsed.len() >= 500 {
            return Err("Import up to 500 unique URLs at a time".into());
        }
        let (title, url) = line.split_once('|').map_or(("", line), |(title, url)| (title.trim(), url.trim()));
        let url = endpoint(url).map_err(|error| format!("Line {}: {error}", index + 1))?.to_string();
        let title = if title.is_empty() { url.clone() } else { title.to_owned() };
        if title.len() > 300 {
            return Err(format!("Line {}: server title is too long", index + 1).into());
        }
        if seen.insert(url.clone()) {
            parsed.push(Server { title, url, cat: category });
        }
    }
    if parsed.is_empty() {
        return Err("Paste a URL or a title and URL on each line".into());
    }
    Ok(parsed)
}

pub fn private_ipv4(value: &str) -> bool {
    endpoint(value)
        .ok()
        .and_then(|url| url.host_str()?.parse::<Ipv4Addr>().ok())
        .is_some_and(|ip| ip.is_private())
}

pub fn client() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(12))
        .build()?)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Probe {
    pub url: String,
    pub reachable: bool,
    pub status: Option<u16>,
    pub response_ms: Option<f64>,
    pub detail: String,
}

async fn probe(client: &Client, server: &Server) -> Probe {
    let started = Instant::now();
    let result = client
        .get(&server.url)
        .timeout(Duration::from_secs(3))
        .header("Range", "bytes=0-0")
        .send()
        .await;
    match result {
        Ok(response) => Probe {
            url: server.url.clone(),
            reachable: true,
            status: Some(response.status().as_u16()),
            response_ms: Some(started.elapsed().as_secs_f64() * 1000.0),
            detail: response.status().to_string(),
        },
        Err(error) => Probe {
            url: server.url.clone(),
            reachable: false,
            status: None,
            response_ms: None,
            detail: if error.is_timeout() {
                "Timed out".into()
            } else if error.is_connect() {
                "Connection or TLS failed".into()
            } else {
                "HTTP request failed".into()
            },
        },
    }
}

pub async fn scan(
    client: &Client,
    servers: &[Server],
    cancel: &AtomicBool,
    parallel: usize,
    mut progress: impl FnMut(Probe),
) {
    // Iterate owned servers: a map over `&Server` makes the probe futures
    // borrow the iterator item, which the borrow checker rejects here
    // ("FnOnce is not general enough"). Owned items sidestep it entirely.
    let jobs = stream::iter(servers.iter().cloned().map(|server| async move {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let first = probe(client, &server).await;
        if first.reachable || cancel.load(Ordering::Relaxed) {
            Some(first)
        } else {
            Some(probe(client, &server).await)
        }
    }))
    .buffer_unordered(parallel.clamp(1, 64));
    futures_util::pin_mut!(jobs);
    while let Some(result) = jobs.next().await {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if let Some(result) = result {
            progress(result);
        }
    }
}

pub fn mbps(bytes: u64, elapsed: Duration) -> Option<f64> {
    (!elapsed.is_zero() && bytes > 0)
        .then(|| bytes as f64 * 8.0 / elapsed.as_secs_f64() / 1_000_000.0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Speed {
    pub mbps: f64,
    pub bytes: u64,
    pub seconds: f64,
}

pub async fn download(
    client: &Client,
    url: &str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Speed> {
    let url = endpoint(url)?;
    let start = Instant::now();
    let mut response = client.get(url).send().await?.error_for_status()?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("Expected a successful response, got HTTP {status}").into());
    }
    let mut bytes = 0;
    while bytes < limit {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let Some(chunk) = response.chunk().await? else {
            break;
        };
        bytes += chunk.len();
    }
    let elapsed = start.elapsed();
    Ok(Speed {
        mbps: mbps(bytes as u64, elapsed).ok_or("No bytes received")?,
        bytes: bytes as u64,
        seconds: elapsed.as_secs_f64(),
    })
}

/// The server must return a JSON bytes_received count for the complete request.
pub async fn verified_upload(client: &Client, url: &str, size: usize) -> Result<Speed> {
    upload_request(client,url,size,None).await
}

fn cloud_endpoint(url: &Url,path: &str) -> bool {
    url.scheme()=="https" && url.host_str()==Some("speed.cloudflare.com") && url.port_or_known_default()==Some(443)
        && url.path()==path
}

fn authorize(request:reqwest::RequestBuilder, trusted:bool, token:Option<&str>) -> reqwest::RequestBuilder {
    match token.filter(|token| trusted && !token.is_empty()) {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

async fn upload_request(client: &Client, url: &str, size: usize,token:Option<&str>) -> Result<Speed> {
    if size == 0 || size > 8_000_000 {
        return Err("Upload size must be between 1 byte and 8 MB".into());
    }
    let start = Instant::now();
    let mut target=endpoint(url)?;
    let cloud=cloud_endpoint(&target,"/__up");
    if cloud {target.set_query(Some(&format!("bytes={size}")));}
    let mut response = authorize(client.post(target),cloud,token)
        .header("Content-Type", "application/octet-stream")
        .body(vec![0; size])
        .send()
        .await?
        .error_for_status()?;
    if !response.status().is_success() {
        return Err("Upload server did not return a success status".into());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > 4096 - body.len() {
            return Err("Upload confirmation too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    if cloud {
        if response.status()!=reqwest::StatusCode::OK || !response.headers().contains_key("server-timing") {
            return Err("Cloudflare did not acknowledge the measurement".into());
        }
    } else {
        let reply: serde_json::Value=serde_json::from_slice(&body)?;
        if reply["bytes_received"].as_u64()!=Some(size as u64) {
            return Err("Server did not confirm the uploaded byte count".into());
        }
    }
    let elapsed = start.elapsed();
    Ok(Speed {
        mbps: mbps(size as u64, elapsed).ok_or("Upload elapsed time unavailable")?,
        bytes: size as u64,
        seconds: elapsed.as_secs_f64(),
    })
}

#[derive(Debug)]
pub struct Latency {
    pub median: Option<f64>,
    pub jitter: Option<f64>,
    pub failed: usize,
    pub attempts: usize,
}

fn summarize(samples: &[Option<f64>]) -> Latency {
    let mut successful = samples.iter().flatten().copied().collect::<Vec<_>>();
    let differences: Vec<_> = samples.windows(2).filter_map(|pair| {
        Some((pair[1]? - pair[0]?).abs())
    }).collect();
    successful.sort_by(f64::total_cmp);
    let len = successful.len();
    Latency {
        median: (len > 0).then(|| (successful[(len - 1) / 2] + successful[len / 2]) / 2.0),
        jitter: (!differences.is_empty())
            .then(|| differences.iter().sum::<f64>() / differences.len() as f64),
        failed: samples.len() - len,
        attempts: samples.len(),
    }
}

pub async fn tcp_latency(url: &str, attempts: usize, cancel: &AtomicBool) -> Result<Latency> {
    let url = endpoint(url)?;
    let host = url.host_str().ok_or("Missing host")?.trim_matches(['[', ']']);
    let port = url.port_or_known_default().ok_or("Missing port")?;
    let addresses: Vec<_> = timeout(Duration::from_secs(3), tokio::net::lookup_host((host, port)))
        .await??
        .collect();
    if addresses.is_empty() {
        return Err("DNS lookup returned no addresses".into());
    }
    let mut samples = Vec::new();
    let attempts=attempts.clamp(1,10);
    for index in 0..attempts {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let start = Instant::now();
        let connected = matches!(
            timeout(Duration::from_millis(1500), TcpStream::connect(addresses.as_slice())).await,
            Ok(Ok(_))
        );
        samples.push(connected.then(|| start.elapsed().as_secs_f64() * 1000.0));
        if index+1<attempts {tokio::time::sleep(Duration::from_millis(150)).await;}
    }
    Ok(summarize(&samples))
}

pub async fn traceroute(input: &str) -> Result<String> {
    let target = input.trim();
    if target.is_empty() { return Err("Enter a hostname or IP address".into()); }
    let ips = if let Ok(ip) = target.parse::<IpAddr>() {
        vec![ip]
    } else {
        dns_lookup(target).await?
    };
    let ip = ips.iter().find(|ip| ip.is_ipv4()).or_else(|| ips.first())
        .ok_or("DNS returned no addresses")?;
    let mut command = if cfg!(target_os = "windows") {
        let mut command = tokio::process::Command::new("tracert");
        command.args(["-d", "-h", "20", "-w", "1000"]);
        command
    } else {
        let mut command = tokio::process::Command::new("traceroute");
        command.args(["-n", "-m", "20", "-q", "1", "-w", "1"]);
        if ip.is_ipv6() { command.arg("-6"); }
        command
    };
    command.arg(ip.to_string()).kill_on_drop(true);
    let output = match timeout(Duration::from_secs(25), command.output()).await {
        Err(_) => return Err("Route trace timed out".into()),
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound =>
            return Err("This device has no system traceroute command".into()),
        Ok(result) => result?,
    };
    if !output.status.success() {
        return Err(format!("Route trace failed: {}", String::from_utf8_lossy(&output.stderr).trim()).into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub async fn public_network() -> Result<String> {
    let mut response=client()?.get("https://ipinfo.io/json").send().await?.error_for_status()?;
    let mut body=Vec::new();
    while let Some(chunk)=response.chunk().await? {
        if body.len()+chunk.len()>32768 {return Err("IP lookup response too large".into());}
        body.extend_from_slice(&chunk);
    }
    let data:serde_json::Value=serde_json::from_slice(&body)?;
    let ip:IpAddr=data["ip"].as_str().ok_or("Public IP unavailable")?.parse()?;
    Ok(format!("PUBLIC IP · {ip}\nASN / NETWORK · {}",data["org"].as_str().unwrap_or("Unavailable")))
}

pub async fn compare_dns(host: &str) -> Result<String> {
    let host = host.trim();
    if host.is_empty() || host.len() > 253 || host.contains(['/', ':', ' ']) {
        return Err("Enter a DNS hostname".into());
    }
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()?;
    let mut reports = Vec::new();
    let mut timings = Vec::new();
    let started = Instant::now();
    match dns_lookup(host).await {
        Ok(ips) if !ips.is_empty() => {
            let ms=started.elapsed().as_secs_f64()*1000.;
            timings.push((ms,"SYSTEM DNS"));
            reports.push(format!("SYSTEM DNS · {ms:.0} MS\n{}",ips.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")));
        }
        _ => reports.push("SYSTEM DNS · No address returned".into()),
    }
    for (name, base) in [
        ("CLOUDFLARE", "https://cloudflare-dns.com/dns-query"),
        ("GOOGLE", "https://dns.google/resolve"),
    ] {
        let started = Instant::now();
        let result: Result<Vec<String>> = async {
            let response = client.get(base)
                .query(&[("name", host), ("type", "A")])
                .header("accept", "application/dns-json")
                .send().await?.error_for_status()?;
            let body: serde_json::Value = response.json().await?;
            let ips = body["Answer"].as_array().into_iter().flatten()
                .filter_map(|answer| answer["data"].as_str())
                .filter(|value| value.parse::<Ipv4Addr>().is_ok())
                .map(str::to_owned).collect::<Vec<_>>();
            if ips.is_empty() {
                return Err("No IPv4 answers".into());
            }
            Ok(ips)
        }.await;
        match result {
            Ok(ips) => {
                let ms=started.elapsed().as_secs_f64()*1000.;
                timings.push((ms,name));
                reports.push(format!("{name}  ....  {ms:.0} MS\n{}",ips.join(", ")));
            }
            Err(error) => reports.push(format!("{name}  ....  {error}")),
        }
    }
    if let Some((_,name))=timings.iter().min_by(|a,b| a.0.total_cmp(&b.0)) {
        reports.push(format!("Fastest response this run: {name}. System DNS may be cached."));
    }
    Ok(reports.join("\n\n"))
}

pub async fn dns_lookup(host: &str) -> Result<Vec<IpAddr>> {
    let host = host.trim();
    if host.is_empty() || host.len() > 253 || host.contains(['/', ':', ' ']) {
        return Err("Enter a DNS hostname".into());
    }
    let mut result: Vec<_> = timeout(Duration::from_secs(4), tokio::net::lookup_host((host, 0)))
        .await??
        .map(|addr| addr.ip())
        .collect();
    result.sort_unstable();
    result.dedup();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_list_and_categories() {
        let servers = bundled().unwrap();
        assert_eq!(servers.len(), 414);
        assert_eq!(servers.iter().filter(|s| s.cat == Category::Tv).count(), 74);
    }

    #[test]
    fn url_policy() {
        assert!(endpoint("ftp://example.com").is_err());
        assert!(endpoint("http://user:password@example.com").is_err());
        assert!(private_ipv4("http://172.31.0.2:8080"));
        assert!(!private_ipv4("https://172.32.0.2"));
    }

    #[test]
    fn bulk_import_validates_each_line_and_deduplicates() {
        let rows = parse_import("Local | http://example.org:80\nhttp://example.org/\nhttps://example.net", Category::Tv).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Local");
        assert_eq!(rows[1].cat, Category::Tv);
        assert!(parse_import("https://example.org\nftp://example.net", Category::Media).is_err());
    }

    #[test]
    fn latency_uses_adjacent_successes() {
        let result = summarize(&[Some(10.0), Some(14.0), None, Some(20.0)]);
        assert_eq!(result.median, Some(14.0));
        assert_eq!(result.jitter, Some(4.0));
        assert_eq!(result.failed, 1);
        assert_eq!(summarize(&[None]).median, None);
    }

    #[test]
    fn rate_units() {
        assert_eq!(mbps(1_000_000, Duration::from_secs(1)), Some(8.0));
        assert_eq!(mbps(100, Duration::ZERO), None);
    }
}

// Each measured stream counts delivered response chunks after the first 64 KiB.
// The common clock starts when the first measured stream completes its warm-up.
async fn parallel_download(client: &Client, url: &str, cancel: &AtomicBool,token:Option<&str>,active:tokio::sync::watch::Sender<bool>) -> Result<Speed> {
    async fn lane(client: &Client,url: &str,cancel: &AtomicBool,token:Option<&str>,active:&tokio::sync::watch::Sender<bool>) -> Result<(Instant,Instant,u64)> {
        let url=endpoint(url)?;
        let cloud=cloud_endpoint(&url,"/__down");
        let mut response=authorize(client.get(url),cloud,token).header("Range","bytes=0-2065535").send().await?.error_for_status()?;
        if !response.status().is_success() {return Err("Download server returned a redirect".into());}
        let mut warm=0usize;
        let mut bytes=0usize;
        let mut start=None;
        while bytes<2_000_000 {
            if cancel.load(Ordering::Relaxed) {return Err("Cancelled".into());}
            let Some(chunk)=response.chunk().await? else {break};
            if start.is_none() {
                warm+=chunk.len();
                if warm>=65_536 {start=Some(Instant::now()); let _=active.send(true);}
                continue;
            }
            bytes+=chunk.len();
        }
        if bytes<32_768 {return Err("Insufficient data after warm-up. Use a direct file URL.".into());}
        Ok((start.ok_or("No measured interval")?,Instant::now(),bytes as u64))
    }
    let samples=futures_util::future::join_all((0..4).map(|_|lane(client,url,cancel,token,&active))).await;
    let mut start=None::<Instant>;
    let mut end=None::<Instant>;
    let mut count=0;
    for sample in samples {
        let (s,e,n)=sample?;
        start=Some(start.map_or(s,|old|old.min(s)));
        end=Some(end.map_or(e,|old|old.max(e)));
        count+=n;
    }
    let elapsed=end.ok_or("No completed streams")?.duration_since(start.ok_or("No download timing")?);
    Ok(Speed{mbps:mbps(count,elapsed).ok_or("No timed download")?,bytes:count,seconds:elapsed.as_secs_f64()})
}

async fn parallel_upload(client: &Client,url: &str,cancel: &AtomicBool,token:Option<&str>,active:tokio::sync::watch::Sender<bool>) -> Result<Speed> {
    // Warm up the endpoint. Its bytes and elapsed time are excluded.
    upload_request(client,url,65_536,token).await?;
    if cancel.load(Ordering::Relaxed) {return Err("Cancelled".into());}
    let start=Instant::now();
    let _=active.send(true);
    let (left,right)=tokio::try_join!(upload_request(client,url,1_000_000,token),upload_request(client,url,1_000_000,token))?;
    let bytes=left.bytes+right.bytes;
    let elapsed=start.elapsed();
    Ok(Speed{mbps:mbps(bytes,elapsed).ok_or("Upload timing unavailable")?,bytes,seconds:elapsed.as_secs_f64()})
}

async fn loaded_probe(url:&str,cancel:&AtomicBool,mut active:tokio::sync::watch::Receiver<bool>) -> Option<f64> {
    // The sender lives only for the transfer. A probe that finishes after it drops
    // cannot be identified as loaded latency.
    active.wait_for(|on|*on).await.ok()?;
    let probe=tcp_latency(url,1,cancel).await.ok()?;
    if active.has_changed().is_err() {None} else {probe.median}
}

pub async fn measure(
    client: &Client,
    mode: &str,
    url: &str,
    upload_url: Option<&str>,
    cancel: &AtomicBool,
) -> crate::db::SpeedRecord {
    measure_with_token(client,mode,url,upload_url,cancel,None).await
}

pub async fn measure_with_token(client:&Client,mode:&str,url:&str,upload_url:Option<&str>,
    cancel:&AtomicBool,token:Option<&str>) -> crate::db::SpeedRecord {
    let idle = tcp_latency(url, 5, cancel).await;
    let mut notes = Vec::new();
    let (ping, jitter, failed, attempts) = match idle {
        Ok(latency) => (latency.median, latency.jitter, latency.failed, latency.attempts),
        Err(error) => {
            notes.push(format!("TCP: {error}"));
            (None, None, 0, 0)
        }
    };
    let mut loaded_ping = None;
    let mut up = None;
    let mut down = None;
    if !cancel.load(Ordering::Relaxed) {
        let (signal,watch)=tokio::sync::watch::channel(false);
        let (result, loaded) = tokio::join!(
            parallel_download(client, url, cancel,token,signal),
            loaded_probe(url,cancel,watch)
        );
        match result {
            Ok(speed) if speed.bytes >= 128 * 1024 => {
                down = Some(speed.mbps);
                loaded_ping=loaded;
            }
            Ok(speed) => notes.push(format!("Only {} bytes received. Use a direct download URL.", speed.bytes)),
            Err(error) => notes.push(format!("Download: {error}")),
        }
    }
    if !cancel.load(Ordering::Relaxed) {
        if let Some(endpoint) = upload_url {
            let (signal,watch)=tokio::sync::watch::channel(false);
            let (sent, probe)=tokio::join!(parallel_upload(client,endpoint,cancel,token,signal),loaded_probe(endpoint,cancel,watch));
            if let (Ok(_),Some(ms))=(&sent,probe) {loaded_ping=Some(loaded_ping.map_or(ms,|old|old.max(ms)));}
            match sent {
                Ok(speed) => up = Some(speed.mbps),
                Err(error) => notes.push(format!("Upload: {error}")),
            }
        } else {
            notes.push("Upload needs a byte-confirming server".into());
        }
    }
    crate::db::SpeedRecord {
        mode: mode.into(),
        server: url.into(),
        transport: String::new(),
        isp: String::new(),
        down,
        up,
        ping,
        jitter,
        loaded_ping,
        failed,
        attempts,
        note: notes.join(" | "),
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::{io::{Read, Write}, net::TcpListener, thread};

    fn local_server(handler: impl FnOnce(std::net::TcpStream) + Send + 'static) -> (String, thread::JoinHandle<()>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let url = format!("http://{}/file", server.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match server.accept() {
                    Ok((stream, _)) => {
                        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                        handler(stream);
                        break;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("HTTP test server: {error}"),
                }
            }
        });
        (url, handle)
    }

    fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        while !bytes.windows(4).any(|part| part == b"\r\n\r\n") {
            let count = stream.read(&mut chunk).unwrap();
            assert!(count > 0);
            bytes.extend_from_slice(&chunk[..count]);
        }
        bytes
    }

    #[tokio::test]
    async fn measures_bytes_from_a_local_http_response() {
        let (url, worker) = local_server(|mut stream| {
            let _ = read_request(&mut stream);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nabcde").unwrap();
        });
        let result = download(&client().unwrap(), &url, 100, &AtomicBool::new(false)).await.unwrap();
        assert_eq!(result.bytes, 5);
        assert!(result.mbps > 0.0);
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn insists_on_server_upload_confirmation() {
        let (url, worker) = local_server(|mut stream| {
            let request = read_request(&mut stream);
            let end = request.windows(4).position(|part| part == b"\r\n\r\n").unwrap() + 4;
            let remaining = 16_usize.saturating_sub(request.len() - end);
            stream.read_exact(&mut vec![0; remaining]).unwrap();
            let json = b"{\"bytes_received\":15}";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", json.len()).unwrap();
            stream.write_all(json).unwrap();
        });
        let result = verified_upload(&client().unwrap(), &url, 16).await;
        assert!(result.unwrap_err().to_string().contains("did not confirm"));
        worker.join().unwrap();
    }
}
