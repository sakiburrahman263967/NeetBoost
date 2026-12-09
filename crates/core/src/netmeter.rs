//! Live network speed from /proc/net/dev counters (or any rx/tx byte source,
//! e.g. Android TrafficStats via JNI later).

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Speed {
    /// bytes per second
    pub down: f64,
    pub up: f64,
}

/// Sum rx/tx bytes of all interfaces except loopback.
pub fn parse_proc_net_dev(text: &str) -> (u64, u64) {
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in text.lines().skip(2) {
        let Some((name, rest)) = line.split_once(':') else { continue };
        if name.trim() == "lo" {
            continue;
        }
        let f: Vec<u64> = rest.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if f.len() >= 9 {
            rx += f[0];
            tx += f[8];
        }
    }
    (rx, tx)
}

/// Turns successive counter readings into smoothed speed.
pub struct Meter {
    last: Option<(u64, u64, f64)>,
    smooth: Speed,
    alpha: f64,
}

impl Meter {
    /// `alpha` in (0,1]: 1 = no smoothing.
    pub fn new(alpha: f64) -> Self {
        Self { last: None, smooth: Speed::default(), alpha: alpha.clamp(0.01, 1.0) }
    }

    /// Feed counters at time `t` (seconds). Counter reset/wrap is treated as 0 delta.
    pub fn update(&mut self, rx: u64, tx: u64, t: f64) -> Speed {
        if let Some((prx, ptx, pt)) = self.last {
            let dt = t - pt;
            if dt > 0.0 {
                let raw = Speed {
                    down: rx.saturating_sub(prx) as f64 / dt,
                    up: tx.saturating_sub(ptx) as f64 / dt,
                };
                self.smooth = Speed {
                    down: self.alpha * raw.down + (1.0 - self.alpha) * self.smooth.down,
                    up: self.alpha * raw.up + (1.0 - self.alpha) * self.smooth.up,
                };
            }
        }
        self.last = Some((rx, tx, t));
        self.smooth
    }
}

/// "1.2 MB/s" style formatting.
pub fn fmt_rate(bps: f64) -> String {
    if bps >= 1_048_576.0 {
        format!("{:.2} MB/s", bps / 1_048_576.0)
    } else if bps >= 1024.0 {
        format!("{:.1} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 9999 10 0 0 0 0 0 0 9999 10 0 0 0 0 0 0
  eth0: 1000 10 0 0 0 0 0 0 500 5 0 0 0 0 0 0
wlan0: 2000 20 0 0 0 0 0 0 300 3 0 0 0 0 0 0
";

    #[test]
    fn parses_and_skips_loopback() {
        assert_eq!(parse_proc_net_dev(SAMPLE), (3000, 800));
    }

    #[test]
    fn computes_speed_and_handles_reset() {
        let mut m = Meter::new(1.0);
        assert_eq!(m.update(0, 0, 0.0), Speed::default());
        let s = m.update(2048, 1024, 2.0);
        assert_eq!((s.down, s.up), (1024.0, 512.0));
        let s = m.update(10, 10, 3.0); // counter reset
        assert_eq!((s.down, s.up), (0.0, 0.0));
    }

    #[test]
    fn smoothing_dampens() {
        let mut m = Meter::new(0.5);
        m.update(0, 0, 0.0);
        let s = m.update(1000, 0, 1.0);
        assert_eq!(s.down, 500.0);
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_rate(500.0), "500 B/s");
        assert_eq!(fmt_rate(2048.0), "2.0 KB/s");
        assert_eq!(fmt_rate(3.0 * 1_048_576.0), "3.00 MB/s");
    }
}
