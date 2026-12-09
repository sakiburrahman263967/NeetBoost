//! End-to-end check of the UI bindings: real Slint component (headless), real SQLite file,
//! callbacks invoked exactly as a tap would. No network is used.
use netboost_app::*;
use netboost_core::bdix::{default_list, scope_of, ProbeResult, Status};
use netboost_core::db::{Db, SpeedRow};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Model, PlatformError};
use std::rc::Rc;

struct P(Rc<MinimalSoftwareWindow>);
impl Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.0.clone())
    }
}

fn result(url: &str, title: &str, on: bool) -> ProbeResult {
    ProbeResult { title: title.into(), url: url.into(), cat: netboost_core::bdix::Category::Media, scope: scope_of(url), status: if on { Status::Online } else { Status::Offline }, tcp_ms: on.then_some(7), ttfb_ms: None, http_code: None }
}

fn row_urls(ui: &MainWindow) -> Vec<String> {
    let m = ui.get_rows();
    (0..m.row_count()).map(|i| m.row_data(i).unwrap().url.to_string()).collect()
}

#[test]
fn full_flow() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(win))).unwrap();

    let dir = std::env::temp_dir().join(format!("nb_flow_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dbp = dir.join("nb.db");
    let dbs = dbp.to_str().unwrap();

    let ui = MainWindow::new().unwrap();
    bind_all(&ui);
    open_db(&ui, dbs);
    // the bundled 414 entries contain one duplicate (":80/Data4" == "/Data4"), removed on load
    assert_eq!(ui.get_server_count(), 413);
    assert_eq!(ui.get_rows().row_count(), 413);

    // ---- paste import: 1 added, 1 duplicate, 1 invalid
    ui.invoke_import_servers("Mine | 10.7.7.7/x\n10.7.7.7/x\nbad line here".into(), false);
    assert!(ui.get_add_msg().contains("ADDED 1") && ui.get_add_msg().contains("DUPLICATE 1") && ui.get_add_msg().contains("INVALID 1"), "{}", ui.get_add_msg());
    assert_eq!(ui.get_server_count(), 414);
    assert!(!ui.get_adding());
    let mine = "http://10.7.7.7/x";

    // ---- favourite + filters + search
    ui.invoke_toggle_fav(mine.into());
    ui.set_status_filter(3);
    ui.invoke_filter_changed();
    assert_eq!(row_urls(&ui), vec![mine.to_string()]);
    ui.set_status_filter(0);
    ui.set_query("mine".into());
    ui.invoke_filter_changed();
    assert_eq!(row_urls(&ui), vec![mine.to_string()]);
    ui.set_query("".into());
    ui.set_type_filter(2); // TV only: the custom entry is Media, so it must disappear
    ui.invoke_filter_changed();
    assert!(!row_urls(&ui).contains(&mine.to_string()));
    ui.set_type_filter(0);
    ui.invoke_filter_changed();

    // ---- scan results arrive: online ones ranked first, summary filled
    let bundled = default_list();
    let (dead_bundled, live_bundled) = (bundled[0].url.clone(), bundled[1].url.clone());
    set_results_for_test(&ui, vec![result(&live_bundled, "live", true), result(&dead_bundled, "dead", false), result(mine, "Mine", false)]);
    assert_eq!((ui.get_online(), ui.get_offline()), (1, 2));
    assert_eq!(row_urls(&ui)[0], live_bundled);
    assert_eq!(ui.get_rows().row_data(0).unwrap().rank, 1);

    // ---- purge needs two taps; first only arms
    ui.invoke_purge_offline();
    assert!(ui.get_purge_label().starts_with("SURE? 2"), "{}", ui.get_purge_label());
    assert_eq!(ui.get_server_count(), 414);
    ui.invoke_purge_offline();
    assert_eq!(ui.get_server_count(), 412);
    assert!(ui.get_purge_label().is_empty());
    ui.set_status_filter(3);
    ui.invoke_filter_changed();
    assert!(row_urls(&ui).is_empty(), "purged favourite must be gone");
    ui.set_status_filter(0);

    // ---- settings persisted, language applied
    ui.set_plan_mbps(30);
    ui.set_refresh_secs(5);
    ui.set_lang("bn".into());
    ui.global::<Theme>().set_lite(true);
    ui.invoke_settings_changed();
    assert_eq!(ui.global::<Strings>().get_nav_home(), "হোম");
    assert_eq!(ui.global::<Theme>().get_mono(), "Noto Sans Bengali");

    // ---- history export + ISP report need real rows: write some into the same SQLite file
    assert_eq!(ui.get_chart_note(), "NO HISTORY YET");
    ui.invoke_export_csv();
    assert_eq!(ui.get_chart_note(), "NO TESTS TO EXPORT");
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    {
        let db = Db::open(dbs).unwrap();
        for (i, d) in [12.0, 18.0, 15.0].iter().enumerate() {
            db.add_speed(&SpeedRow { ts: now - 3600 * (i as i64 + 1), mode: "normal".into(), network_type: None, isp: None, server: None, ping_ms: Some(20.0), jitter_ms: None, down_mbps: Some(*d), up_mbps: Some(4.0), loss_pct: Some(0.0) }).unwrap();
        }
    }
    ui.invoke_export_csv();
    assert!(ui.get_chart_note().starts_with("SAVED 3 TESTS"), "{}", ui.get_chart_note());
    let csv = std::fs::read_to_string(dir.join("netboost_history.csv")).unwrap();
    assert_eq!(csv.lines().count(), 4);
    ui.invoke_make_report();
    assert!(ui.get_chart_note().starts_with("REPORT SAVED"), "{}", ui.get_chart_note());
    let pdf = std::fs::read(dir.join("netboost_isp_report.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-1.4"));
    assert!(String::from_utf8_lossy(&pdf).contains("DELIVERED: 50%")); // avg 15 of 30 promised
    ui.set_plan_mbps(0);
    ui.invoke_make_report();
    assert_eq!(ui.get_chart_note(), "SET YOUR PLAN IN SETTINGS FIRST");

    // ---- restart: a fresh window reading the same file restores everything
    let ui2 = MainWindow::new().unwrap();
    bind_all(&ui2);
    open_db(&ui2, dbs);
    assert_eq!(ui2.get_server_count(), 412, "purge must survive restart");
    assert!(!row_urls(&ui2).contains(&dead_bundled) && !row_urls(&ui2).contains(&mine.to_string()));
    assert_eq!((ui2.get_plan_mbps(), ui2.get_refresh_secs()), (30, 5));
    assert_eq!(ui2.get_lang(), "bn");
    assert_eq!(ui2.global::<Strings>().get_nav_home(), "হোম");
    assert!(ui2.global::<Theme>().get_lite());
    assert!(ui2.get_insights().contains("TESTS 3"), "{}", ui2.get_insights());
    assert_eq!(ui2.get_hist_rows().row_count(), 3);

    let _ = std::fs::remove_dir_all(&dir);
}
