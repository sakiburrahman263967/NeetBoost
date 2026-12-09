use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    pub rx: u64,
    pub tx: u64,
}

#[derive(Default)]
pub struct Meter {
    previous: Option<(Instant, Traffic)>,
    smoothed: Option<(f64, f64)>,
}

impl Meter {
    pub fn sample(&mut self, now: Instant, current: Traffic) -> Option<(Traffic, f64, f64)> {
        let (then, previous) = self.previous.replace((now, current))?;
        let elapsed = now.saturating_duration_since(then);
        if elapsed.is_zero() || elapsed > Duration::from_secs(15)
            || current.rx < previous.rx || current.tx < previous.tx
        {
            self.smoothed = None;
            return None;
        }
        let delta = Traffic { rx: current.rx - previous.rx, tx: current.tx - previous.tx };
        let rx = delta.rx as f64 / elapsed.as_secs_f64();
        let tx = delta.tx as f64 / elapsed.as_secs_f64();
        let (rx, tx) = match self.smoothed {
            Some((old_rx, old_tx)) => (old_rx * 0.65 + rx * 0.35, old_tx * 0.65 + tx * 0.35),
            None => (rx, tx),
        };
        self.smoothed = Some((rx, tx));
        Some((delta, rx, tx))
    }
}

pub fn linux_traffic(contents: &str) -> Option<Traffic> {
    let mut counters = Traffic::default();
    let mut found = false;
    for line in contents.lines() {
        let Some((name, fields)) = line.split_once(':') else { continue };
        if name.trim() == "lo" { continue; }
        let mut values = fields.split_whitespace();
        let rx: u64 = values.next()?.parse().ok()?;
        let tx: u64 = values.nth(7)?.parse().ok()?;
        counters.rx = counters.rx.checked_add(rx)?;
        counters.tx = counters.tx.checked_add(tx)?;
        found = true;
    }
    found.then_some(counters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_counters_excluding_loopback() {
        assert_eq!(
            linux_traffic("lo: 999 0 0 0 0 0 0 0 999\nwlan0: 80 0 0 0 0 0 0 0 50"),
            Some(Traffic { rx: 80, tx: 50 })
        );
    }

    #[test]
    fn counter_reset_starts_a_new_baseline() {
        let mut meter = Meter::default();
        let now = Instant::now();
        assert!(meter.sample(now, Traffic { rx: 300, tx: 120 }).is_none());
        let (_, rx, tx) = meter.sample(now + Duration::from_secs(1), Traffic { rx: 500, tx: 130 }).unwrap();
        assert_eq!((rx, tx), (200.0, 10.0));
        assert!(meter.sample(now + Duration::from_secs(2), Traffic::default()).is_none());
        assert_eq!(meter.sample(now + Duration::from_secs(3), Traffic { rx: 10, tx: 20 }).unwrap().1, 10.0);
    }
}
