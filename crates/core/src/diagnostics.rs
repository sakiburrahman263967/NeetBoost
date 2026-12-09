//! Network diagnostics: DNS speed compare (raw UDP query, no resolver crate), port check,
//! public-IP info parsing and Bangladeshi ISP detection.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

// ---------------------------------------------------------------- DNS

pub fn build_dns_query(id: u16, name: &str) -> Option<Vec<u8>> {
    let mut q = Vec::new();
    q.extend(id.to_be_bytes());
    q.extend([0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD, 1 question
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 || !label.is_ascii() {
            return None;
        }
        q.push(label.len() as u8);
        q.extend(label.bytes());
    }
    q.push(0);
    q.extend([0, 1, 0, 1]); // A, IN
    Some(q)
}

fn skip_name(buf: &[u8], mut pos: usize) -> Result<usize, String> {
    loop {
        let b = *buf.get(pos).ok_or("TRUNCATED")?;
        if b == 0 {
            return Ok(pos + 1);
        }
        if b & 0xC0 == 0xC0 {
            return Ok(pos + 2);
        }
        pos += 1 + b as usize;
    }
}

fn be16(buf: &[u8], at: usize) -> Result<u16, String> {
    Ok(u16::from_be_bytes([*buf.get(at).ok_or("TRUNCATED")?, *buf.get(at + 1).ok_or("TRUNCATED")?]))
}

pub fn parse_dns_response(id: u16, buf: &[u8]) -> Result<Vec<Ipv4Addr>, String> {
    if be16(buf, 0)? != id {
        return Err("ID MISMATCH".into());
    }
    let flags = be16(buf, 2)?;
    if flags & 0x8000 == 0 {
        return Err("NOT A RESPONSE".into());
    }
    if flags & 0xF != 0 {
        return Err(format!("RCODE {}", flags & 0xF));
    }
    let (qd, an) = (be16(buf, 4)?, be16(buf, 6)?);
    let mut pos = 12;
    for _ in 0..qd {
        pos = skip_name(buf, pos)? + 4;
    }
    let mut out = Vec::new();
    for _ in 0..an {
        pos = skip_name(buf, pos)?;
        let (typ, rdlen) = (be16(buf, pos)?, be16(buf, pos + 8)? as usize);
        pos += 10;
        if pos + rdlen > buf.len() {
            return Err("TRUNCATED".into());
        }
        if typ == 1 && rdlen == 4 {
            out.push(Ipv4Addr::new(buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]));
        }
        pos += rdlen;
    }
    Ok(out)
}

/// One A-record query to `server`. Returns round-trip time and the addresses.
pub async fn dns_query(server: SocketAddr, name: &str, wait: Duration) -> Result<(Duration, Vec<Ipv4Addr>), String> {
    let id = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.subsec_nanos()) & 0xFFFF) as u16;
    let q = build_dns_query(id, name).ok_or("BAD NAME")?;
    let bind = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let sock = UdpSocket::bind(bind).await.map_err(|e| e.to_string())?;
    sock.connect(server).await.map_err(|e| e.to_string())?;
    let t = Instant::now();
    sock.send(&q).await.map_err(|e| e.to_string())?;
    let mut buf = [0u8; 1500];
    let n = timeout(wait, sock.recv(&mut buf)).await.map_err(|_| "TIMEOUT".to_string())?.map_err(|e| e.to_string())?;
    let rtt = t.elapsed();
    Ok((rtt, parse_dns_response(id, &buf[..n])?))
}

#[derive(Debug, Clone, PartialEq)]
pub struct DnsResult {
    pub name: String,
    pub avg_ms: Option<f64>,
    pub ok: u32,
    pub failed: u32,
}

/// Query each server `tries` times; fastest average first, unreachable last.
pub async fn dns_compare(servers: &[(&str, SocketAddr)], domain: &str, tries: u32, wait: Duration) -> Vec<DnsResult> {
    let mut out = Vec::new();
    for (name, addr) in servers {
        let (mut sum, mut ok, mut failed) = (0.0, 0u32, 0u32);
        for _ in 0..tries {
            match dns_query(*addr, domain, wait).await {
                Ok((rtt, ips)) if !ips.is_empty() => {
                    sum += rtt.as_secs_f64() * 1000.0;
                    ok += 1;
                }
                _ => failed += 1,
            }
        }
        out.push(DnsResult { name: name.to_string(), avg_ms: (ok > 0).then(|| sum / ok as f64), ok, failed });
    }
    out.sort_by(|a, b| match (a.avg_ms, b.avg_ms) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    });
    out
}

pub fn public_dns_servers() -> Vec<(&'static str, SocketAddr)> {
    vec![
        ("GOOGLE 8.8.8.8", "8.8.8.8:53".parse().unwrap()),
        ("CLOUDFLARE 1.1.1.1", "1.1.1.1:53".parse().unwrap()),
        ("QUAD9 9.9.9.9", "9.9.9.9:53".parse().unwrap()),
        ("OPENDNS 208.67.222.222", "208.67.222.222:53".parse().unwrap()),
    ]
}

// ---------------------------------------------------------------- port check

/// (open, connect time ms)
pub async fn port_check(host: &str, port: u16, wait: Duration) -> (bool, Option<u32>) {
    let t = Instant::now();
    match timeout(wait, TcpStream::connect((host, port))).await {
        Ok(Ok(_)) => (true, Some(t.elapsed().as_millis() as u32)),
        _ => (false, None),
    }
}

// ---------------------------------------------------------------- IP / ISP info

#[derive(Debug, Clone, PartialEq)]
pub struct IpInfo {
    pub ip: String,
    pub isp: String,
    pub city: String,
    pub country: String,
}

/// Understands ipinfo.io (`ip`, `org`, `city`, `country`) and ip-api.com (`query`, `isp`, `city`, `country`).
pub fn parse_ip_info(json: &str) -> Option<IpInfo> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    Some(IpInfo {
        ip: s("ip").or_else(|| s("query"))?,
        isp: s("isp").or_else(|| s("org")).unwrap_or_default(),
        city: s("city").unwrap_or_default(),
        country: s("country").unwrap_or_default(),
    })
}

/// Best-effort match of an ISP/ASN description to a well-known Bangladeshi provider. Heuristic.
pub fn detect_bd_isp(desc: &str) -> Option<&'static str> {
    const MAP: [(&str, &str); 14] = [
        ("link3", "Link3"),
        ("carnival", "Carnival Internet"),
        ("amber", "Amber IT"),
        ("bdcom", "BDCOM Online"),
        ("dot internet", "Dot Internet"),
        ("grameenphone", "Grameenphone"),
        ("robi", "Robi"),
        ("axiata", "Robi"),
        ("banglalink", "Banglalink"),
        ("teletalk", "Teletalk"),
        ("summit", "Summit Communications"),
        ("btcl", "BTCL"),
        ("bangladesh telecommunications", "BTCL"),
        ("race online", "Race Online"),
    ];
    let d = desc.to_ascii_lowercase();
    MAP.iter().find(|(k, _)| d.contains(k)).map(|(_, v)| *v)
}

/// Fetch the public IP info. Needs internet access.
pub async fn fetch_ip_info() -> Result<IpInfo, String> {
    let c = reqwest::Client::builder().timeout(Duration::from_secs(6)).build().map_err(|e| e.to_string())?;
    let body = c.get("https://ipinfo.io/json").send().await.map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;
    parse_ip_info(&body).ok_or_else(|| "UNEXPECTED REPLY".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_layout() {
        let q = build_dns_query(0x1234, "a.bc.").unwrap();
        assert_eq!(&q[..2], &[0x12, 0x34]);
        assert_eq!(&q[12..], &[1, b'a', 2, b'b', b'c', 0, 0, 1, 0, 1]);
        assert!(build_dns_query(1, "bad..name").is_none());
        assert!(build_dns_query(1, &"x".repeat(64)).is_none());
    }

    fn answer(req: &[u8], ip: [u8; 4]) -> Vec<u8> {
        let mut r = req.to_vec();
        r[2] = 0x81;
        r[3] = 0x80;
        r[7] = 1; // ancount = 1
        r.extend([0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
        r.extend(ip);
        r
    }

    #[test]
    fn response_parsing_errors() {
        let q = build_dns_query(9, "x.com").unwrap();
        let good = answer(&q, [1, 2, 3, 4]);
        assert_eq!(parse_dns_response(9, &good).unwrap(), vec![Ipv4Addr::new(1, 2, 3, 4)]);
        assert_eq!(parse_dns_response(8, &good), Err("ID MISMATCH".into()));
        let mut nx = good.clone();
        nx[3] = 0x83; // NXDOMAIN
        assert_eq!(parse_dns_response(9, &nx), Err("RCODE 3".into()));
        assert_eq!(parse_dns_response(9, &good[..good.len() - 2]), Err("TRUNCATED".into()));
        assert!(parse_dns_response(9, &[1, 2]).is_err());
    }

    #[tokio::test]
    async fn dns_compare_with_mock_servers() {
        // fast mock answers, slow mock answers late, dead mock never answers
        async fn mock(delay_ms: u64, answer_it: bool) -> SocketAddr {
            let s = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let addr = s.local_addr().unwrap();
            tokio::spawn(async move {
                let mut b = [0u8; 512];
                while let Ok((n, from)) = s.recv_from(&mut b).await {
                    if !answer_it {
                        continue;
                    }
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    let _ = s.send_to(&answer(&b[..n], [9, 9, 9, 9]), from).await;
                }
            });
            addr
        }
        let (fast, slow, dead) = (mock(0, true).await, mock(60, true).await, mock(0, false).await);
        let r = dns_compare(&[("DEAD", dead), ("SLOW", slow), ("FAST", fast)], "example.com", 2, Duration::from_millis(300)).await;
        assert_eq!(r.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["FAST", "SLOW", "DEAD"]);
        assert_eq!((r[0].ok, r[0].failed), (2, 0));
        assert!(r[1].avg_ms.unwrap() >= 55.0);
        assert_eq!((r[2].ok, r[2].failed, r[2].avg_ms), (0, 2, None));
    }

    #[tokio::test]
    async fn port_check_open_and_closed() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(port_check("127.0.0.1", port, Duration::from_secs(1)).await.0);
        assert_eq!(port_check("127.0.0.1", 1, Duration::from_secs(1)).await, (false, None));
    }

    #[test]
    fn ip_info_and_isp_detection() {
        let a = parse_ip_info(r#"{"ip":"1.2.3.4","city":"Dhaka","country":"BD","org":"AS9999 Link3 Technologies Limited"}"#).unwrap();
        assert_eq!((a.ip.as_str(), a.city.as_str(), a.country.as_str()), ("1.2.3.4", "Dhaka", "BD"));
        assert_eq!(detect_bd_isp(&a.isp), Some("Link3"));
        let b = parse_ip_info(r#"{"query":"5.6.7.8","isp":"Grameenphone Ltd.","country":"Bangladesh"}"#).unwrap();
        assert_eq!(b.ip, "5.6.7.8");
        assert_eq!(detect_bd_isp(&b.isp), Some("Grameenphone"));
        assert_eq!(detect_bd_isp("Comcast Cable"), None);
        assert!(parse_ip_info("{}").is_none());
    }
}
