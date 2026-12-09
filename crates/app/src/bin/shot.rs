//! Headless render of the UI to PNG (software renderer) — used to review the design without a display.
//! All numbers/rows shown are SAMPLE data for layout review, except Home RAM/CPU/disk (read live).
use netboost_app::*;
use netboost_core::bdix::{default_list, probe_sample};
use netboost_core::i18n::Lang;
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ModelRc, PhysicalSize, PlatformError, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

struct P(Rc<MinimalSoftwareWindow>);
impl Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn main() {
    let stem = std::env::args().nth(1).unwrap_or("shot".into());
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win.clone()))).unwrap();
    let ui = MainWindow::new().unwrap();
    win.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
    win.set_size(PhysicalSize::new(780, 1688));

    // ---- sample data
    let list = default_list();
    let res = probe_sample(&list);
    apply_summary(&ui, &res, res.len());
    ui.set_server_count(list.len() as i32);
    let favs: HashSet<String> = res.iter().filter(|r| r.title.len() > 3).skip(1).take(2).map(|r| r.url.clone()).collect();
    let speeds: HashMap<String, String> = res.iter().take(2).map(|r| (r.url.clone(), "11.8 MB/S".to_string())).collect();
    ui.set_rows(rows_model(make_rows(&ListState { servers: &list, results: &res, favs: &favs, speeds: &speeds, status: 0, ty: 0, query: "" })));
    ui.set_sp_ping("18 MS".into());
    ui.set_sp_jitter("2.4 MS".into());
    ui.set_sp_loss("0%".into());
    ui.set_sp_down("42.6 MBPS".into());
    ui.set_sp_up("8.1 MBPS".into());
    ui.set_speed_big("42.6".into());
    ui.set_speed_small("MBPS DOWN".into());
    ui.set_speed_progress(0.43);
    ui.set_chart_path(chart_path(&[22.0, 31.0, 18.0, 40.0, 36.0, 12.0, 44.0, 42.6]).into());
    ui.set_chart_note("LAST 8 TESTS - BEST 44.0".into());
    ui.set_speed_alert("ALERT: SPEED FELL BELOW HALF OF USUAL".into());
    ui.set_insights("TESTS 8  AVG 30.7  BEST 44.0  WORST 12.0\nPEAK 18-23H 17.5   OFF-PEAK 02-07H 38.2\nBEST HOUR 03:00 (44.0 MBPS)\nPLAN 20 MBPS: 153% DELIVERED".into());
    let hist: Vec<HistRow> = (0..14)
        .map(|i| HistRow { when: format!("12-{:02} {:02}:{:02}", 9 - i / 3, 21 - (i % 3) * 7, 10 * (i % 5)).into(), down: format!("{:.1}", 12.0 + ((i * 9) % 31) as f32).into(), up: format!("{:.1}", 3.0 + (i % 5) as f32).into(), ping: format!("{}", 17 + i % 6).into() })
        .collect();
    ui.set_hist_rows(ModelRc::new(VecModel::from(hist)));
    ui.set_plan_mbps(20);
    ui.set_clean_msg("NOT DONE: ANDROID ONLY".into());
    ui.set_diag_out("SAMPLE OUTPUT (LAYOUT ONLY)\nDNS SPEED FOR google.com\n1. CLOUDFLARE 1.1.1.1 ..... 9 MS\n2. GOOGLE 8.8.8.8 ..... 14 MS\n3. QUAD9 9.9.9.9 ..... 31 MS\n4. OPENDNS 208.67.222.222 ..... NO ANSWER\n\nFASTEST: CLOUDFLARE 1.1.1.1".into());
    ui.set_about("NETBOOST 0.1.0\nHISTORY FILE: netboost.db\nRAM / CPU / NET METER, SPEED TEST,\nBDIX CHECKER, DIAGNOSTICS.\nNO ADS, NO TRACKING.".into());
    bind_home(&ui);
    ui.show().unwrap();

    let snap = |ui: &MainWindow, name: &str| {
        refresh_now(ui);
        slint::platform::update_timers_and_animations();
        let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(780, 1688);
        win.request_redraw();
        win.draw_if_needed(|r| {
            r.render(buf.make_mut_slice(), 780);
        });
        let path = format!("{stem}_{name}.png");
        let f = std::fs::File::create(&path).unwrap();
        let mut enc = png::Encoder::new(f, 780, 1688);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().unwrap();
        let bytes: Vec<u8> = buf.as_slice().iter().flat_map(|p| [p.r, p.g, p.b]).collect();
        w.write_image_data(&bytes).unwrap();
        println!("wrote {path}");
    };

    for (page, name) in [(0, "home"), (1, "speed_chart"), (2, "bdix"), (3, "tools"), (4, "settings"), (5, "diag")] {
        ui.set_page(page);
        snap(&ui, name);
    }
    ui.set_page(1);
    ui.set_hist_view(1);
    snap(&ui, "speed_list");
    ui.set_hist_view(0);
    ui.set_page(2);
    ui.set_adding(true);
    ui.set_add_text("My FTP | 172.16.1.5/movies\nftp.example.net".into());
    ui.set_add_msg("ADDED 0   DUPLICATE 1   INVALID 0".into());
    snap(&ui, "add");
    ui.set_adding(false);
    // Bangla
    apply_lang(&ui, Lang::Bn);
    for (page, name) in [(0, "bn_home"), (2, "bn_bdix"), (4, "bn_settings")] {
        ui.set_page(page);
        snap(&ui, name);
    }
}
