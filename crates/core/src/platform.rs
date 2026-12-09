use crate::{meter::{linux_traffic, Traffic}, Result};
use std::{fs, path::Path};

#[derive(Clone, Debug)]
pub struct AppTraffic {
    pub uid: i32,
    pub packages: Vec<String>,
    pub wifi: Traffic,
    pub mobile: Option<Traffic>,
}

pub trait Platform: Send + Sync {
    fn traffic(&self) -> Result<Traffic>;
    fn feedback(&self, _sound: bool, _haptic: bool) -> Result<()> { Ok(()) }
    fn transport_days(&self) -> Result<Vec<(String,String,i64,i64)>> { Err("Daily network totals require Android Usage Access".into()) }
    fn recent_apps(&self) -> Result<Vec<String>> {Err("Recent app activity is available on Android with Usage Access".into())}
    fn transport(&self) -> String { String::new() }
    fn document_action(&self, _action: &str, _detail: &str) -> Result<bool> { Ok(false) }

    fn tools(&self) -> Result<String>;
    fn open_app_info(&self, package: &str) -> Result<()>;
    fn app_traffic(&self, _start:i64, _end:i64) -> Result<Vec<AppTraffic>> {
        Err("Per-app usage is available on Android after granting Usage Access".into())
    }
    fn open_usage_access(&self) -> Result<()> {
        Err("Usage Access settings are available on Android".into())
    }

    fn scan_wifi(&self) -> Result<String> {
        Err("Wi-Fi scanning is available on Android".into())
    }

    fn clear_app_cache(&self) -> Result<String> {
        Err("App cache cleanup is available on Android".into())
    }
    fn open_shared_storage(&self) -> Result<()> {
        Err("The Android folder picker is available on Android".into())
    }
    fn set_meter_notification(&self, _: bool) -> Result<()> {
        Err("Persistent meter notifications are available on Android".into())
    }
    fn schedule_speed_test(&self, _: Option<u32>) -> Result<bool> {
        Ok(false)
    }
    fn clean_background_app(&self, package: &str) -> Result<String> {
        let _ = package;
        Err("Background app control is available on Android".into())
    }
    fn open_player(&self, url: &str) -> Result<()>;
}

pub struct Desktop;

impl Platform for Desktop {
    fn traffic(&self) -> Result<Traffic> {
        let contents = fs::read_to_string("/proc/net/dev")
            .map_err(|_| "Network counters unavailable on this desktop")?;
        linux_traffic(&contents).ok_or_else(|| "Network counters unavailable".into())
    }

    fn tools(&self) -> Result<String> {
        Ok(format!("{}\n{}", system_readout(), processor_details()))
    }

    fn open_app_info(&self, _: &str) -> Result<()> {
        Err("App settings are available on Android".into())
    }

    fn clean_background_app(&self, _: &str) -> Result<String> {
        Err("Background app control is available on Android".into())
    }

    fn app_traffic(&self, _start:i64, _end:i64) -> Result<Vec<AppTraffic>> {
        Err("Per-app usage is available on Android".into())
    }

    fn open_usage_access(&self) -> Result<()> {
        Err("Usage Access settings are available on Android".into())
    }

    fn scan_wifi(&self) -> Result<String> {
        Err("Wi-Fi scanning is available on Android".into())
    }

    fn clear_app_cache(&self) -> Result<String> {
        Err("App cache cleanup is available on Android".into())
    }

    fn open_player(&self, _: &str) -> Result<()> {
        Err("Opening a media player is supported on Android".into())
    }
}

pub fn memory_kib(contents: &str) -> Option<(u64, u64)> {
    let field = |key: &str| -> Option<u64> {
        contents.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            (name == key).then(|| value.split_whitespace().next()?.parse().ok()).flatten()
        })
    };
    let total=field("MemTotal")?;
    let available=field("MemAvailable").or_else(|| Some(field("MemFree")?.saturating_add(field("Buffers")?)
        .saturating_add(field("Cached")?).saturating_add(field("SReclaimable").unwrap_or(0))
        .saturating_sub(field("Shmem").unwrap_or(0))))?;
    Some((total,available.min(total)))
}

pub fn system_readout() -> String {
    let ram = fs::read_to_string("/proc/meminfo").ok()
        .and_then(|content| memory_kib(&content))
        .map(|(total, available)| format!("{} MIB FREE / {} MIB TOTAL", available / 1024, total / 1024))
        .unwrap_or_else(|| "UNAVAILABLE".into());
    let cpu = std::thread::available_parallelism().map(|n| n.get().to_string())
        .unwrap_or_else(|_| "UNAVAILABLE".into());
    format!("RAM  ........  {ram}\nCPU  ........  {cpu} AVAILABLE THREADS\nARCH  .......  {}",
        std::env::consts::ARCH.to_uppercase())
}

pub fn default_data_dir() -> Result<std::path::PathBuf> {
    let root = std::env::var_os("XDG_DATA_HOME").map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|root| Path::new(&root).join(".local/share")))
        .ok_or("Application data directory unavailable")?;
    Ok(root.join("netboost"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_available_memory_when_present() {
        assert_eq!(memory_kib("MemTotal: 100 kB\nMemAvailable: 35 kB"), Some((100, 35)));
        assert_eq!(memory_kib("MemTotal: 100 kB\nMemFree: 20 kB"), None);
    }
}

pub fn processor_details() -> String {
    let read_freq = |base: &Path| {
        ["scaling_cur_freq", "cpuinfo_cur_freq"].iter()
            .find_map(|file| fs::read_to_string(base.join(file)).ok()?.trim().parse::<u64>().ok())
    };
    let mut frequencies = Vec::new();
    for core in 0..64 {
        let base = std::path::PathBuf::from(format!("/sys/devices/system/cpu/cpu{core}/cpufreq"));
        if let Some(khz) = read_freq(&base) {
            frequencies.push(format!("CPU {core}: {} MHz", khz / 1000));
        }
    }
    let thermal = fs::read_dir("/sys/class/thermal").ok().into_iter().flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("thermal_zone"))
        .filter_map(|entry| {
            let label = fs::read_to_string(entry.path().join("type")).ok()?;
            let temp = fs::read_to_string(entry.path().join("temp")).ok()?;
            let milli = temp.trim().parse::<i32>().ok()?;
            if !(1000..=175_000).contains(&milli) {
                return None;
            }
            Some(format!("{}: {:.1} °C", label.trim(), milli as f64 / 1000.0))
        })
        .take(8)
        .collect::<Vec<_>>();
    let frequencies = if frequencies.is_empty() { "UNAVAILABLE".into() } else { frequencies.join(" / ") };
    let thermal = if thermal.is_empty() { "UNAVAILABLE".into() } else { thermal.join(" / ") };
    format!("CPU FREQ  ...  {frequencies}\nTHERMALS  ...  {thermal}")
}

#[derive(Default)]
pub struct CpuMeter(std::collections::BTreeMap<u32,(u64,u64)>);

impl CpuMeter {
    pub fn update(&mut self, stat:&str) -> Vec<(u32,f64)> {
        let mut current=std::collections::BTreeMap::new();
        let mut result=Vec::new();
        for line in stat.lines() {
            let mut words=line.split_whitespace();
            let Some(core)=words.next().and_then(|w|w.strip_prefix("cpu")).and_then(|s|s.parse::<u32>().ok()) else {continue};
            // Guest time is already included in the user fields.
            let Some(times)=words.take(8).map(|s|s.parse::<u64>().ok()).collect::<Option<Vec<_>>>() else {continue};
            if times.len()<4 {continue;}
            let total=times.iter().copied().sum::<u64>();
            let idle=times[3]+times.get(4).copied().unwrap_or(0);
            if let Some(&(before,was_idle))=self.0.get(&core) {
                if total>before && idle>=was_idle && idle-was_idle<=total-before {
                    result.push((core,100.*(1.-(idle-was_idle) as f64/(total-before) as f64)));
                }
            }
            current.insert(core,(total,idle));
        }
        self.0=current;
        result
    }
}

#[cfg(test)]
mod cpu_tests {
    use super::*;
    #[test]
    fn per_core_excludes_guest_time_and_resets_after_reboot() {
        let mut cpu=CpuMeter::default();
        assert!(cpu.update("cpu0 10 0 5 10 0 0 0 0 8").is_empty());
        assert_eq!(cpu.update("cpu0 20 0 5 20 0 0 0 0 18"),vec![(0,50.)]);
        assert!(cpu.update("cpu0 0 0 0 1").is_empty());
    }
}
