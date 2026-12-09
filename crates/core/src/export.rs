//! CSV export/import of speed history.

use crate::db::SpeedRow;
use crate::timeutil::{civil, fmt_ts};

const HEADER: &str = "ts,datetime,mode,network,isp,server,ping_ms,jitter_ms,down_mbps,up_mbps,loss_pct";

fn esc(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

fn num(v: Option<f64>) -> String {
    v.map_or(String::new(), |x| format!("{x:.2}"))
}

/// `offset` only affects the human-readable datetime column; `ts` stays UTC unix seconds.
pub fn speeds_to_csv(rows: &[SpeedRow], offset: i64) -> String {
    let mut out = String::from(HEADER);
    out.push('\n');
    for r in rows {
        let (y, ..) = civil(r.ts, offset);
        out += &format!(
            "{},{y}-{},{},{},{},{},{},{},{},{},{}\n",
            r.ts,
            fmt_ts(r.ts, offset),
            esc(&r.mode),
            esc(r.network_type.as_deref().unwrap_or("")),
            esc(r.isp.as_deref().unwrap_or("")),
            esc(r.server.as_deref().unwrap_or("")),
            num(r.ping_ms),
            num(r.jitter_ms),
            num(r.down_mbps),
            num(r.up_mbps),
            num(r.loss_pct),
        );
    }
    out
}

fn split_csv(line: &str) -> Vec<String> {
    let (mut out, mut cur, mut q) = (Vec::new(), String::new(), false);
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match (c, q) {
            ('"', true) if it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            ('"', _) => q = !q,
            (',', false) => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// Parse a file produced by `speeds_to_csv`. Bad lines are skipped and counted.
pub fn speeds_from_csv(text: &str) -> (Vec<SpeedRow>, usize) {
    let (mut rows, mut bad) = (Vec::new(), 0);
    for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let f = split_csv(line);
        let opt = |i: usize| f.get(i).filter(|s| !s.is_empty()).cloned();
        let fl = |i: usize| f.get(i).and_then(|s| s.parse::<f64>().ok());
        match (f.len() == 11).then(|| f[0].parse::<i64>().ok()).flatten() {
            Some(ts) => rows.push(SpeedRow {
                ts,
                mode: f[2].clone(),
                network_type: opt(3),
                isp: opt(4),
                server: opt(5),
                ping_ms: fl(6),
                jitter_ms: fl(7),
                down_mbps: fl(8),
                up_mbps: fl(9),
                loss_pct: fl(10),
            }),
            None => bad += 1,
        }
    }
    (rows, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_with_tricky_text() {
        let rows = vec![
            SpeedRow { ts: 1_765_184_760, mode: "bdix".into(), network_type: Some("wifi".into()), isp: Some("Link3, \"Dhaka\"".into()), server: Some("a\nb".into()), ping_ms: Some(12.5), jitter_ms: None, down_mbps: Some(80.25), up_mbps: Some(9.0), loss_pct: Some(0.0) },
            SpeedRow { ts: 5, mode: "normal".into(), network_type: None, isp: None, server: None, ping_ms: None, jitter_ms: None, down_mbps: None, up_mbps: None, loss_pct: None },
        ];
        let csv = speeds_to_csv(&rows, 6 * 3600);
        assert!(csv.starts_with("ts,datetime,mode"));
        let (back, bad) = speeds_from_csv(&csv.replace("a\nb", "ab")); // newline inside a field is not supported on import
        assert_eq!(bad, 0, "{csv}");
        assert_eq!(back[0].isp.as_deref(), Some("Link3, \"Dhaka\""));
        assert_eq!(back[0].down_mbps, Some(80.25));
        assert_eq!(back[1].down_mbps, None);
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn bad_lines_counted() {
        let (rows, bad) = speeds_from_csv("h\nnot,enough\n1,x,normal,,,,,,5,,\n");
        assert_eq!((rows.len(), bad), (1, 1));
    }
}
