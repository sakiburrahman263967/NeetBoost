//! Writes a sample ISP report PDF (sample numbers, for checking the layout only).
use netboost_core::{analytics::Summary, report::*};

fn main() {
    let out = std::env::args().nth(1).unwrap_or("sample_report.pdf".into());
    let samples: Vec<_> = (0..30)
        .map(|i| (format!("12-{:02} {:02}:00", 1 + i / 3, 6 + (i % 3) * 7), 8.0 + ((i * 7) % 13) as f64, Some(3.0 + (i % 4) as f64), Some(18.0 + (i % 5) as f64)))
        .collect();
    let d = ReportData {
        period: "2026-12-01 to 2026-12-09 (SAMPLE DATA)".into(),
        isp: "Sample ISP".into(),
        plan_mbps: 20.0,
        summary: Summary { count: 30, avg_down: 13.8, best_down: 20.0, worst_down: 8.0, avg_up: Some(4.5), avg_ping: Some(20.0) },
        peak_offpeak: Some((11.2, 17.9)),
        samples,
    };
    std::fs::write(&out, isp_report_pdf(&d)).unwrap();
    println!("wrote {out}");
}
