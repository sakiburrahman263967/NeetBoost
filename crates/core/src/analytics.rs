//! Pure analysis over speed-test history: summary, hourly profile, peak vs off-peak,
//! best time, plan checker, speed-drop detection.

use crate::db::SpeedRow;
use crate::timeutil::hour_of;

pub const PEAK_HOURS: std::ops::RangeInclusive<usize> = 18..=23;
pub const OFFPEAK_HOURS: std::ops::RangeInclusive<usize> = 2..=7;

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub avg_down: f64,
    pub best_down: f64,
    pub worst_down: f64,
    pub avg_up: Option<f64>,
    pub avg_ping: Option<f64>,
}

fn mean(v: impl Iterator<Item = f64>) -> Option<f64> {
    let (s, n) = v.fold((0.0, 0usize), |(s, n), x| (s + x, n + 1));
    (n > 0).then(|| s / n as f64)
}

pub fn summarize(rows: &[SpeedRow]) -> Option<Summary> {
    let downs: Vec<f64> = rows.iter().filter_map(|r| r.down_mbps).collect();
    if downs.is_empty() {
        return None;
    }
    Some(Summary {
        count: downs.len(),
        avg_down: mean(downs.iter().copied())?,
        best_down: downs.iter().cloned().fold(f64::MIN, f64::max),
        worst_down: downs.iter().cloned().fold(f64::MAX, f64::min),
        avg_up: mean(rows.iter().filter_map(|r| r.up_mbps)),
        avg_ping: mean(rows.iter().filter_map(|r| r.ping_ms)),
    })
}

/// Average download per local hour of day (None where no tests were taken).
pub fn hourly_profile(rows: &[SpeedRow], offset: i64) -> [Option<f64>; 24] {
    let mut sum = [0.0f64; 24];
    let mut n = [0usize; 24];
    for r in rows {
        if let Some(d) = r.down_mbps {
            let h = hour_of(r.ts, offset);
            sum[h] += d;
            n[h] += 1;
        }
    }
    std::array::from_fn(|h| (n[h] > 0).then(|| sum[h] / n[h] as f64))
}

/// (peak average, off-peak average) from an hourly profile; None if either side has no data.
pub fn peak_vs_offpeak(p: &[Option<f64>; 24]) -> Option<(f64, f64)> {
    let avg = |r: std::ops::RangeInclusive<usize>| mean(r.filter_map(|h| p[h]));
    Some((avg(PEAK_HOURS)?, avg(OFFPEAK_HOURS)?))
}

/// Hour (0-23) with the best average download.
pub fn best_hour(p: &[Option<f64>; 24]) -> Option<(usize, f64)> {
    p.iter()
        .enumerate()
        .filter_map(|(h, v)| v.map(|v| (h, v)))
        .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
}

/// How much of the promised plan the user actually gets, in percent.
pub fn plan_percent(avg_down: f64, plan_mbps: f64) -> Option<f64> {
    (plan_mbps > 0.0).then(|| avg_down * 100.0 / plan_mbps)
}

/// True when `latest` is below `factor` x the median of at least 5 earlier results.
pub fn is_speed_drop(history: &[f64], latest: f64, factor: f64) -> bool {
    if history.len() < 5 {
        return false;
    }
    let mut h = history.to_vec();
    h.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let med = if h.len() % 2 == 1 { h[h.len() / 2] } else { (h[h.len() / 2 - 1] + h[h.len() / 2]) / 2.0 };
    latest < med * factor
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ts: i64, down: f64) -> SpeedRow {
        SpeedRow { ts, mode: "normal".into(), network_type: None, isp: None, server: None, ping_ms: Some(20.0), jitter_ms: None, down_mbps: Some(down), up_mbps: Some(4.0), loss_pct: None }
    }

    #[test]
    fn summary_values() {
        assert!(summarize(&[]).is_none());
        let s = summarize(&[row(0, 10.0), row(1, 30.0), row(2, 20.0)]).unwrap();
        assert_eq!((s.count, s.avg_down, s.best_down, s.worst_down), (3, 20.0, 30.0, 10.0));
        assert_eq!(s.avg_up, Some(4.0));
        assert_eq!(s.avg_ping, Some(20.0));
    }

    #[test]
    fn peak_offpeak_and_best_hour() {
        let h = 3600;
        // UTC+6: ts 12h UTC = 18:00 local (peak); ts 22h UTC = 04:00 local next day (off-peak)
        let rows = [row(12 * h, 8.0), row(13 * h, 12.0), row(22 * h, 40.0), row(23 * h, 50.0)];
        let p = hourly_profile(&rows, 6 * h);
        assert_eq!(p[18], Some(8.0));
        assert_eq!(p[4], Some(40.0));
        let (peak, off) = peak_vs_offpeak(&p).unwrap();
        assert_eq!((peak, off), (10.0, 45.0)); // peak = mean(8,12), off = mean(40,50)
        assert_eq!(best_hour(&p), Some((5, 50.0)));
        assert!(peak_vs_offpeak(&hourly_profile(&[row(12 * h, 8.0)], 6 * h)).is_none());
    }

    #[test]
    fn plan_and_drop() {
        assert_eq!(plan_percent(10.0, 20.0), Some(50.0));
        assert_eq!(plan_percent(10.0, 0.0), None);
        let hist = [20.0, 22.0, 18.0, 21.0, 19.0];
        assert!(is_speed_drop(&hist, 8.0, 0.5));
        assert!(!is_speed_drop(&hist, 15.0, 0.5));
        assert!(!is_speed_drop(&hist[..4], 1.0, 0.5)); // not enough history
    }
}
