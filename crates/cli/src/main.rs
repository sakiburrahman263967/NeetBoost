use netboost_core::bdix::{self, Category, ProbeConfig, Status};
use std::time::Duration;
use tokio::sync::mpsc;

fn usage() {
    eprintln!("netboost speed [--down URL] [--up URL] [--host H] [--secs N]\nnetboost meter [SECONDS]\nnetboost sys");
    eprintln!(
        "netboost bdix [--tv|--media] [--timeout MS] [--jobs N] [--list FILE.json] [--online-only]"
    );
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("bdix") => {}
        Some("speed") => return speed_cmd(args.collect()).await,
        Some("sys") => return sys_cmd().await,
        Some("meter") => return meter_cmd(args.next().and_then(|v| v.parse().ok()).unwrap_or(5)).await,
        _ => return usage(),
    }
    let mut cfg = ProbeConfig::default();
    let (mut only, mut online_only, mut file) = (None, false, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--tv" => only = Some(Category::LiveTv),
            "--media" => only = Some(Category::Media),
            "--online-only" => online_only = true,
            "--timeout" => cfg.timeout = Duration::from_millis(args.next().and_then(|v| v.parse().ok()).unwrap_or(3000)),
            "--jobs" => cfg.concurrency = args.next().and_then(|v| v.parse().ok()).unwrap_or(64),
            "--list" => file = args.next(),
            _ => return usage(),
        }
    }
    let mut servers = match file {
        Some(f) => bdix::parse_list(&std::fs::read_to_string(&f).expect("read list")).expect("parse list"),
        None => bdix::default_list(),
    };
    if let Some(c) = only {
        servers.retain(|s| s.cat == c);
    }
    let total = servers.len();
    eprintln!("Scanning {total} servers (timeout {:?}, {} parallel)...", cfg.timeout, cfg.concurrency);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let h = tokio::spawn(bdix::scan(servers, cfg, Some(tx)));
    let mut done = 0;
    while let Some(_r) = rx.recv().await {
        done += 1;
        if done % 50 == 0 || done == total {
            eprintln!("  {done}/{total}");
        }
    }
    let res = h.await.expect("scan task");
    let on = res.iter().filter(|r| r.status == Status::Online).count();

    println!("{:>3} {:<42} {:>7} {:>7} {:>4}  {}", "#", "SERVER", "TCP ms", "TTFB", "HTTP", "SCOPE");
    for (i, r) in res.iter().enumerate() {
        if online_only && r.status != Status::Online {
            continue;
        }
        let f = |v: Option<u32>| v.map_or("-".into(), |x| x.to_string());
        println!(
            "{:>3} {:<42} {:>7} {:>7} {:>4}  {}",
            i + 1,
            r.title.chars().take(42).collect::<String>(),
            f(r.tcp_ms),
            f(r.ttfb_ms),
            r.http_code.map_or("-".into(), |c| c.to_string()),
            match r.scope { bdix::Scope::PrivateIp => "private-ISP", bdix::Scope::Public => "public" }
        );
    }
    println!("\nOnline {on} / Offline {} / Total {total}", total - on);
}

async fn speed_cmd(a: Vec<String>) {
    use netboost_core::speedtest::{self, SpeedConfig};
    let get = |k: &str, d: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned().unwrap_or(d.into());
    let down = get("--down", "https://speed.cloudflare.com/__down?bytes=100000000");
    let up = get("--up", "https://speed.cloudflare.com/__up");
    let host = get("--host", "speed.cloudflare.com");
    let secs: u64 = get("--secs", "8").parse().unwrap_or(8);
    let cfg = SpeedConfig { duration: Duration::from_secs(secs), ramp: Duration::from_secs((secs / 4).max(1)), ..Default::default() };

    match speedtest::tcp_ping(&host, 443, 10, Duration::from_secs(2)).await {
        Some(p) => println!("PING   min {:.0} / avg {:.0} / max {:.0} ms   jitter {:.1} ms   loss {:.0}%", p.min_ms, p.avg_ms, p.max_ms, p.jitter_ms, p.loss_pct),
        None => println!("PING   failed (host unreachable)"),
    }
    match speedtest::download(&down, &cfg).await {
        Ok(v) => println!("DOWN   {v:.2} Mbps"),
        Err(e) => println!("DOWN   failed: {e}"),
    }
    match speedtest::upload(&up, &cfg).await {
        Ok(v) => println!("UP     {v:.2} Mbps"),
        Err(e) => println!("UP     failed: {e}"),
    }
}

async fn meter_cmd(secs: u64) {
    use netboost_core::netmeter::{fmt_rate, parse_proc_net_dev, Meter};
    let mut m = Meter::new(0.6);
    let t0 = std::time::Instant::now();
    for _ in 0..=secs {
        let Ok(txt) = std::fs::read_to_string("/proc/net/dev") else { return eprintln!("/proc/net/dev not readable") };
        let (rx, tx) = parse_proc_net_dev(&txt);
        let s = m.update(rx, tx, t0.elapsed().as_secs_f64());
        println!("DOWN {:>11}   UP {:>11}", fmt_rate(s.down), fmt_rate(s.up));
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn sys_cmd() {
    use netboost_core::sysinfo::*;
    if let Some(m) = memory() {
        println!("RAM     {} used / {} total ({:.0}%), {} available", fmt_bytes(m.used_kb() * 1024), fmt_bytes(m.total_kb * 1024), m.used_pct(), fmt_bytes(m.available_kb * 1024));
    }
    let a = cpu_times();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let u = cpu_usage(&a, &cpu_times());
    if let Some(all) = u.first() {
        println!("CPU     {all:.0}% overall, {} cores", u.len().saturating_sub(1));
    }
    if let Some(t) = cpu_temp_c() { println!("TEMP    {t:.0} C"); }
    if let Some(f) = cpu_freq_mhz(0) { println!("FREQ    {f} MHz (core 0)"); }
    if let Some(s) = storage("/") { println!("DISK    {} free / {}", fmt_bytes(s.free_bytes), fmt_bytes(s.total_bytes)); }
    match battery() { Some(b) => println!("BATTERY {}%{}", b.level_pct, if b.charging { " charging" } else { "" }), None => println!("BATTERY n/a") }
}
