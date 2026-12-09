//! Running processes by memory (from /proc). On Android 8+ an app can only see itself,
//! so the list is full on desktop/old Android and limited on new Android.

use std::fs;

#[derive(Debug, Clone, PartialEq)]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    pub rss_kb: u64,
}

/// Parse /proc/<pid>/status text. Kernel threads have no VmRSS and return None.
pub fn parse_status(pid: u32, text: &str) -> Option<ProcInfo> {
    let field = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).map(str::trim);
    let name = field("Name:")?.to_string();
    let rss_kb = field("VmRSS:")?.split_whitespace().next()?.parse().ok()?;
    Some(ProcInfo { pid, name, rss_kb })
}

/// Top `n` processes by resident memory.
pub fn top(n: usize) -> Vec<ProcInfo> {
    let mut v: Vec<ProcInfo> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            parse_status(pid, &fs::read_to_string(e.path().join("status")).ok()?)
        })
        .collect();
    v.sort_by(|a, b| b.rss_kb.cmp(&a.rss_kb));
    v.truncate(n);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status() {
        let t = "Name:\tcom.app.chat\nState:\tS\nVmRSS:\t  123456 kB\n";
        assert_eq!(parse_status(7, t), Some(ProcInfo { pid: 7, name: "com.app.chat".into(), rss_kb: 123456 }));
        assert_eq!(parse_status(2, "Name:\tkthreadd\nState:\tS\n"), None);
    }

    #[test]
    fn lists_own_process_sorted() {
        let v = top(1000);
        assert!(v.iter().any(|p| p.pid == std::process::id()));
        assert!(v.windows(2).all(|w| w[0].rss_kb >= w[1].rss_kb));
    }
}
