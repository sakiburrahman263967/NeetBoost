//! RAM / CPU / storage / battery from /proc, /sys and statvfs (works on Linux + Android).

use std::fs;

#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub total_kb: u64,
    pub available_kb: u64,
    pub free_kb: u64,
}

impl Memory {
    pub fn used_kb(&self) -> u64 {
        self.total_kb.saturating_sub(self.available_kb)
    }
    pub fn used_pct(&self) -> f64 {
        if self.total_kb == 0 { 0.0 } else { self.used_kb() as f64 * 100.0 / self.total_kb as f64 }
    }
}

pub fn parse_meminfo(text: &str) -> Option<Memory> {
    let get = |key: &str| -> Option<u64> {
        text.lines()
            .find(|l| l.starts_with(key))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    };
    let free = get("MemFree:")?;
    Some(Memory {
        total_kb: get("MemTotal:")?,
        // Very old kernels (Android 4/5 era) lack MemAvailable: estimate.
        available_kb: get("MemAvailable:")
            .unwrap_or_else(|| free + get("Buffers:").unwrap_or(0) + get("Cached:").unwrap_or(0)),
        free_kb: free,
    })
}

pub fn memory() -> Option<Memory> {
    parse_meminfo(&fs::read_to_string("/proc/meminfo").ok()?)
}

/// Raw jiffies for one CPU line: (busy, total).
pub type CpuTimes = (u64, u64);

/// Parse /proc/stat: first entry = all cores, then per core.
pub fn parse_proc_stat(text: &str) -> Vec<CpuTimes> {
    text.lines()
        .filter(|l| l.starts_with("cpu"))
        .filter_map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
            if v.len() < 4 {
                return None;
            }
            let total: u64 = v.iter().take(8).sum(); // user..steal
            let idle = v[3] + v.get(4).copied().unwrap_or(0); // idle + iowait
            Some((total.saturating_sub(idle), total))
        })
        .collect()
}

/// Usage % per entry between two snapshots (index 0 = overall).
pub fn cpu_usage(prev: &[CpuTimes], cur: &[CpuTimes]) -> Vec<f64> {
    prev.iter()
        .zip(cur)
        .map(|(p, c)| {
            let dt = c.1.saturating_sub(p.1);
            if dt == 0 { 0.0 } else { c.0.saturating_sub(p.0) as f64 * 100.0 / dt as f64 }
        })
        .collect()
}

pub fn cpu_times() -> Vec<CpuTimes> {
    fs::read_to_string("/proc/stat").map(|t| parse_proc_stat(&t)).unwrap_or_default()
}

/// Current frequency of a core in MHz (not available on every device).
pub fn cpu_freq_mhz(core: usize) -> Option<u32> {
    let khz: u32 = fs::read_to_string(format!("/sys/devices/system/cpu/cpu{core}/cpufreq/scaling_cur_freq"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(khz / 1000)
}

/// Hottest thermal zone in °C, if readable.
pub fn cpu_temp_c() -> Option<f32> {
    let mut best: Option<f32> = None;
    for e in fs::read_dir("/sys/class/thermal").ok()?.flatten() {
        if !e.file_name().to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        if let Ok(s) = fs::read_to_string(e.path().join("temp")) {
            if let Ok(v) = s.trim().parse::<f32>() {
                let c = if v > 200.0 { v / 1000.0 } else { v }; // milli-degrees on most devices
                if (0.0..150.0).contains(&c) {
                    best = Some(best.map_or(c, |b| b.max(c)));
                }
            }
        }
    }
    best
}

#[derive(Debug, Clone, PartialEq)]
pub struct Storage {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

/// Filesystem space for `path` (use "/data" on Android, "/" on desktop).
pub fn storage(path: &str) -> Option<Storage> {
    let c = std::ffi::CString::new(path).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let frsize = s.f_frsize as u64;
    Some(Storage { total_bytes: s.f_blocks as u64 * frsize, free_bytes: s.f_bavail as u64 * frsize })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Battery {
    pub level_pct: u8,
    pub charging: bool,
}

pub fn battery() -> Option<Battery> {
    for e in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let p = e.path();
        if fs::read_to_string(p.join("type")).ok()?.trim() != "Battery" {
            continue;
        }
        let level = fs::read_to_string(p.join("capacity")).ok()?.trim().parse().ok()?;
        let st = fs::read_to_string(p.join("status")).unwrap_or_default();
        return Some(Battery { level_pct: level, charging: st.trim() == "Charging" });
    }
    None
}

pub fn fmt_bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (b as f64, 0);
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{b} B") } else { format!("{v:.1} {}", U[i]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo() {
        let m = parse_meminfo("MemTotal: 4000000 kB\nMemFree: 500000 kB\nMemAvailable: 1000000 kB\n").unwrap();
        assert_eq!(m.used_kb(), 3_000_000);
        assert_eq!(m.used_pct(), 75.0);
    }

    #[test]
    fn meminfo_old_kernel_without_available() {
        let m = parse_meminfo("MemTotal: 1000 kB\nMemFree: 100 kB\nBuffers: 50 kB\nCached: 150 kB\n").unwrap();
        assert_eq!(m.available_kb, 300);
    }

    #[test]
    fn cpu_usage_math() {
        let a = parse_proc_stat("cpu 100 0 100 800 0 0 0 0\ncpu0 100 0 100 800 0 0 0 0\n");
        let b = parse_proc_stat("cpu 200 0 200 1000 0 0 0 0\ncpu0 100 0 100 900 0 0 0 0\n");
        let u = cpu_usage(&a, &b);
        assert_eq!(u[0], 50.0); // 200 busy of 400
        assert_eq!(u[1], 0.0);
    }

    #[test]
    fn bytes_fmt() {
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1536), "1.5 KB");
        assert_eq!(fmt_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn live_reads_dont_panic() {
        let _ = (memory(), cpu_times(), cpu_temp_c(), battery(), cpu_freq_mhz(0));
        assert!(storage("/").unwrap().total_bytes > 0);
    }
}
