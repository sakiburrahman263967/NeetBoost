use crate::Result;
use std::{fmt::Write, fs, path::Path};

pub fn save_isp_report(directory: &Path, data: &[(String, f64)], plan: f64) -> Result<()> {
    let pdf = isp_report(data, plan)?;
    let temp = directory.join("isp-report.pdf.tmp");
    fs::write(&temp, pdf)?;
    fs::rename(temp, directory.join("isp-report.pdf"))?;
    Ok(())
}

fn isp_report(data: &[(String, f64)], plan: f64) -> Result<Vec<u8>> {
    if !plan.is_finite() || plan <= 0.0 {
        return Err("Set your ISP plan in Mbps before creating a report".into());
    }
    if data.is_empty() {
        return Err("No successful international downloads in the last 30 days".into());
    }
    if data.iter().any(|(_, speed)| !speed.is_finite() || *speed <= 0.0) {
        return Err("Report contains an invalid speed".into());
    }
    let sum = data.iter().map(|(_, speed)| speed).sum::<f64>();
    let avg = sum / data.len() as f64;
    let peak = data.iter().map(|(_, speed)| *speed).fold(0.0, f64::max);
    let scale = peak.max(plan);

    let mut page = String::new();
    text(&mut page, 48, 781, 22, "NETBOOST | ISP SPEED REPORT");
    text(&mut page, 48, 754, 12, "INTERNATIONAL DOWNLOADS - LAST 30 DAYS");
    text(&mut page, 48, 720, 12, &format!("Tests: {}    Plan: {plan:.1} Mbps", data.len()));
    text(&mut page, 48, 699, 12, &format!("Average: {avg:.1} Mbps    Best: {peak:.1} Mbps"));
    text(&mut page, 48, 678, 12, &format!("Average delivered: {:.1}% of plan", (avg / plan) * 100.0));
    if let (Some((first, _)), Some((last, _))) = (data.first(), data.last()) {
        text(&mut page, 48, 650, 10, &format!("{first} through {last} UTC"));
    }

    let chart_x = 50.0;
    let chart_y = 385.0;
    let width = 495.0;
    let height = 220.0;
    writeln!(page, "0.85 0.82 0.76 RG 0.5 w").unwrap();
    for row in 0..=4 {
        let y = chart_y + (height / 4.0) * row as f64;
        writeln!(page, "{chart_x} {y:.2} m {:.2} {y:.2} l S", chart_x + width).unwrap();
    }
    let goal = chart_y + height * plan / scale;
    writeln!(page, "0.70 0.21 0.17 RG 1 w [4 3] 0 d\n{chart_x} {goal:.2} m {:.2} {goal:.2} l S\n[] 0 d",
        chart_x + width).unwrap();
    let step = width / data.len().saturating_sub(1).max(1) as f64;
    writeln!(page, "0.18 0.36 0.54 RG 1.5 w").unwrap();
    if data.len() == 1 {
        let y = chart_y + height * data[0].1 / scale;
        writeln!(page, "{:.2} {y:.2} m {:.2} {y:.2} l S", chart_x + 2.0, chart_x + 14.0).unwrap();
    } else {
        for (index, (_, speed)) in data.iter().enumerate() {
            let x = chart_x + step * index as f64;
            let y = chart_y + height * (speed / scale);
            writeln!(page, "{x:.2} {y:.2} {}", if index == 0 { "m" } else { "l" }).unwrap();
        }
        writeln!(page, "S").unwrap();
    }
    text(&mut page, 48, 357, 10, "BLUE: MEASURED DOWNLOAD  |  DASHED RED: PACKAGE SPEED");
    text(&mut page, 48, 325, 10, "Report summarizes successful downloads observed on this device.");
    text(&mut page, 48, 310, 10, "Endpoint, device, local networking and internet load can affect results.");

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".into(),
        format!("<< /Length {} >>\nstream\n{page}endstream", page.len()),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj\n{object}\nendobj", index + 1).unwrap();
    }
    let xref = pdf.len();
    writeln!(pdf, "xref\n0 {}\n0000000000 65535 f ", offsets.len() + 1).unwrap();
    for offset in offsets {
        writeln!(pdf, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(pdf, "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF").unwrap();
    Ok(pdf.into_bytes())
}

fn text(page: &mut String, x: i32, y: i32, size: i32, value: &str) {
    let mut escaped = String::new();
    for ch in value.chars() {
        match ch {
            '(' | ')' | '\\' => {
                escaped.push('\\');
                escaped.push(ch);
            }
            ' '..='~' => escaped.push(ch),
            _ => escaped.push('?'),
        }
    }
    writeln!(page, "BT /F1 {size} Tf {x} {y} Td ({escaped}) Tj ET").unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_contains_actual_average_and_valid_xref_offsets() {
        let rows = vec![("2026-11-15".into(), 10.0), ("2026-12-09".into(), 20.0)];
        let bytes = isp_report(&rows, 25.0).unwrap();
        let pdf = String::from_utf8(bytes).unwrap();
        assert!(pdf.contains("Average: 15.0 Mbps"));
        assert!(pdf.contains("60.0% of plan"));
        let start = pdf.split("startxref\n").nth(1).unwrap().lines().next().unwrap().parse::<usize>().unwrap();
        assert_eq!(&pdf[start..start + 4], "xref");
        for (index, line) in pdf[start..].lines().skip(3).take(5).enumerate() {
            let offset = line[..10].parse::<usize>().unwrap();
            assert!(pdf[offset..].starts_with(&format!("{} 0 obj", index + 1)));
        }
        assert!(isp_report(&[], 25.0).is_err());
    }
}
