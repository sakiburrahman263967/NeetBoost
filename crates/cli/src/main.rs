use netboost_core::{meter::Meter, net, platform::{Desktop, Platform}, Result};
use std::{sync::atomic::AtomicBool, time::{Duration, Instant}};

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let cancel = AtomicBool::new(false);
    match args.next().as_deref() {
        Some("bdix") => {
            let online_only = args.any(|arg| arg == "--online-only");
            let servers = net::bundled()?;
            net::scan(&net::client()?, &servers, &cancel, 32, |result| {
                if !online_only || result.reachable {
                    println!("{}  {}", result.detail, result.url);
                }
            }).await;
        }
        Some("speed") => {
            let url = args.next().unwrap_or_else(|| format!("{}__down?bytes=8000000", net::CLOUD));
            let upload = args.next();
            let result = net::measure(&net::client()?, "normal", &url, upload.as_deref(), &cancel).await;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        Some("meter") => {
            let mut meter = Meter::default();
            for _ in 0..10 {
                if let Some((_, rx, tx)) = meter.sample(Instant::now(), Desktop.traffic()?) {
                    println!("DOWN {:0.1} KB/s  UP {:0.1} KB/s", rx / 1000.0, tx / 1000.0);
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        Some("sys") => println!("{}", Desktop.tools()?),
        Some("dns") => {
            let host = args.next().ok_or("Enter a DNS hostname")?;
            for ip in net::dns_lookup(&host).await? {
                println!("{ip}");
            }
        }
        Some("list") => {
            let servers = net::bundled()?;
            println!("{} bundled servers", servers.len());
        }
        _ => {
            println!("netboost list | bdix [--online-only] | speed [download-url [upload-url]] | meter | sys | dns <hostname>");
        }
    }
    Ok(())
}
