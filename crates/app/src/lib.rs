slint::include_modules!();

mod strings_gen;

use netboost_core::bdix::{self, default_list, parse_bulk, scan, server_speed, Category, ProbeConfig, ProbeResult, Server, Status};
use netboost_core::db::{Db, SpeedRow};
use netboost_core::i18n::Lang;
use netboost_core::netmeter::{self, Meter};
use netboost_core::{analytics, diagnostics, export, platform, procs, report, sysinfo, timeutil};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

// ---------------------------------------------------------------- state (UI thread only)

struct HomeState {
    meter: Meter,
    cpu_prev: Vec<sysinfo::CpuTimes>,
    t0: std::time::Instant,
}

thread_local! {
    static TIMER: slint::Timer = slint::Timer::default();
    static STATE: RefCell<Option<HomeState>> = const { RefCell::new(None) };
    static HIST: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
    static DB: RefCell<Option<Db>> = const { RefCell::new(None) };
    static SERVERS: RefCell<Vec<Server>> = const { RefCell::new(Vec::new()) };
    static RESULTS: RefCell<Vec<ProbeResult>> = const { RefCell::new(Vec::new()) };
    static FAVS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static SPEEDS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
    static BUSY: Cell<bool> = const { Cell::new(false) };
    static PURGE_ARMED: Cell<bool> = const { Cell::new(false) };
    static OUT_DIR: RefCell<String> = const { RefCell::new(String::new()) };
}

#[cfg(target_os = "android")]
const DATA_PATH: &str = "/data";
#[cfg(not(target_os = "android"))]
const DATA_PATH: &str = "/";

fn now_ts() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().expect("runtime")
}

fn with_db<T>(f: impl FnOnce(&Db) -> T) -> Option<T> {
    DB.with(|d| d.borrow().as_ref().map(f))
}

// ---------------------------------------------------------------- ledger rows (pure, tested)

pub struct ListState<'a> {
    pub servers: &'a [Server],
    pub results: &'a [ProbeResult],
    pub favs: &'a HashSet<String>,
    pub speeds: &'a HashMap<String, String>,
    /// 0 all, 1 online, 2 offline, 3 favourites
    pub status: i32,
    /// 0 all, 1 media, 2 tv
    pub ty: i32,
    pub query: &'a str,
}

fn url_host(u: &str) -> String {
    u.trim_start_matches("http://").trim_start_matches("https://").trim_end_matches('/').to_string()
}

/// Rows for the ledger: scanned servers first (online by latency), then not-yet-scanned ones.
pub fn make_rows(s: &ListState) -> Vec<Row> {
    let known: HashMap<&str, &Server> = s.servers.iter().map(|x| (x.url.as_str(), x)).collect();
    let by_result: HashMap<&str, &ProbeResult> = s.results.iter().map(|r| (r.url.as_str(), r)).collect();
    let mut items: Vec<(&str, &str, Category, Option<&ProbeResult>)> = Vec::new();
    for r in s.results.iter().filter(|r| known.contains_key(r.url.as_str())) {
        items.push((&r.title, &r.url, r.cat, Some(r)));
    }
    for sv in s.servers.iter().filter(|x| !by_result.contains_key(x.url.as_str())) {
        items.push((&sv.title, &sv.url, sv.cat, None));
    }
    let q = s.query.trim().to_lowercase();
    let mut rank = 0;
    let mut out = Vec::new();
    for (title, url, cat, res) in items {
        let on = res.is_some_and(|r| r.status == Status::Online);
        let ok = match s.status {
            1 => on,
            2 => res.is_some_and(|r| r.status == Status::Offline),
            3 => s.favs.contains(url),
            _ => true,
        } && match s.ty {
            1 => cat == Category::Media,
            2 => cat == Category::LiveTv,
            _ => true,
        } && (q.is_empty() || title.to_lowercase().contains(&q) || url.to_lowercase().contains(&q));
        if !ok {
            continue;
        }
        if on {
            rank += 1;
        }
        let mut host = if url_host(url) == title { String::new() } else { url_host(url) };
        if let Some(sp) = s.speeds.get(url) {
            host = if host.is_empty() { sp.clone() } else { format!("{host}  -  {sp}") };
        }
        out.push(Row {
            n: SharedString::from(format!("{:02}", out.len() + 1)),
            title: title.into(),
            host: host.into(),
            ms: res.and_then(|r| r.tcp_ms).map_or("-".into(), |m| m.to_string()).into(),
            online: on,
            scanned: res.is_some(),
            rank: if on && rank <= 3 { rank } else { 0 },
            url: url.into(),
            fav: s.favs.contains(url),
        });
    }
    out
}

pub fn rows_model(rows: Vec<Row>) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(rows))
}

/// Fill the BDIX summary from (partial or final) results.
pub fn apply_summary(ui: &MainWindow, res: &[ProbeResult], total: usize) {
    let on: Vec<&ProbeResult> = res.iter().filter(|r| r.status == Status::Online).collect();
    ui.set_online(on.len() as i32);
    ui.set_offline((res.len() - on.len()) as i32);
    let ms: Vec<u32> = on.iter().filter_map(|r| r.tcp_ms).collect();
    ui.set_avg_ms(if ms.is_empty() { "-".into() } else { (ms.iter().sum::<u32>() / ms.len() as u32).to_string().into() });
    ui.set_fastest(on.first().map_or("-".into(), |r| r.title.clone().into()));
    let pct = if total == 0 { 0.0 } else { (res.len() as f32 / total as f32).min(1.0) };
    ui.set_progress(pct);
    ui.set_dial_big(format!("{}%", (pct * 100.0).round() as i32).into());
    ui.set_dial_small(if res.len() >= total { "DONE".into() } else { format!("{}/{}", res.len(), total).into() });
}

fn rebuild_rows(ui: &MainWindow) {
    let q = ui.get_query().to_string();
    let rows = SERVERS.with(|sv| {
        RESULTS.with(|rs| {
            FAVS.with(|fv| {
                SPEEDS.with(|sp| {
                    make_rows(&ListState {
                        servers: &sv.borrow(),
                        results: &rs.borrow(),
                        favs: &fv.borrow(),
                        speeds: &sp.borrow(),
                        status: ui.get_status_filter(),
                        ty: ui.get_type_filter(),
                        query: &q,
                    })
                })
            })
        })
    });
    ui.set_rows(rows_model(rows));
    ui.set_server_count(SERVERS.with(|s| s.borrow().len()) as i32);
}

fn disarm_purge(ui: &MainWindow) {
    PURGE_ARMED.with(|p| p.set(false));
    ui.set_purge_label("".into());
}

// ---------------------------------------------------------------- BDIX page

/// Bundled list, minus servers the user removed, plus the user's own.
fn load_servers() -> Vec<Server> {
    let hidden = with_db(|d| d.hidden_servers().unwrap_or_default()).unwrap_or_default();
    let custom = with_db(|d| d.custom_servers().unwrap_or_default()).unwrap_or_default();
    let mut seen = HashSet::new();
    default_list()
        .into_iter()
        .chain(custom)
        .filter(|s| !hidden.contains(&s.url) && seen.insert(bdix::normalize_url(&s.url).unwrap_or_else(|| s.url.clone())))
        .collect()
}

pub fn bind_bdix(ui: &MainWindow) {
    SERVERS.with(|s| *s.borrow_mut() = load_servers());
    rebuild_rows(ui);

    // dial tap: scan every server with live progress
    let weak = ui.as_weak();
    ui.on_start_scan(move || {
        if BUSY.with(|b| b.replace(true)) {
            return;
        }
        let list = SERVERS.with(|s| s.borrow().clone());
        let total = list.len();
        if let Some(ui) = weak.upgrade() {
            disarm_purge(&ui);
            ui.set_dial_small("SCANNING".into());
        }
        let weak = weak.clone();
        std::thread::spawn(move || {
            let rt = runtime();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let h = rt.spawn(scan(list, ProbeConfig::default(), Some(tx)));
            let mut seen: Vec<ProbeResult> = Vec::new();
            rt.block_on(async {
                while let Some(r) = rx.recv().await {
                    seen.push(r);
                    if seen.len() % 8 == 0 {
                        let (snap, w) = (seen.clone(), weak.clone());
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = w.upgrade() {
                                let mut s = snap;
                                bdix::sort_results(&mut s);
                                apply_summary(&ui, &s, total);
                            }
                        });
                    }
                }
            });
            let fin = rt.block_on(h).unwrap_or_default();
            let _ = slint::invoke_from_event_loop(move || {
                BUSY.with(|b| b.set(false));
                if let Some(ui) = weak.upgrade() {
                    apply_summary(&ui, &fin, total);
                    save_scan(&fin);
                    RESULTS.with(|r| *r.borrow_mut() = fin);
                    rebuild_rows(&ui);
                }
            });
        });
    });

    let weak = ui.as_weak();
    ui.on_filter_changed(move || {
        if let Some(ui) = weak.upgrade() {
            disarm_purge(&ui);
            rebuild_rows(&ui);
        }
    });

    // tap a row: real download speed of that server
    let weak = ui.as_weak();
    ui.on_row_tapped(move |url| {
        let url = url.to_string();
        if SPEEDS.with(|s| s.borrow().get(&url).is_some_and(|v| v == "...")) {
            return;
        }
        SPEEDS.with(|s| s.borrow_mut().insert(url.clone(), "...".into()));
        if let Some(ui) = weak.upgrade() {
            rebuild_rows(&ui);
        }
        let weak = weak.clone();
        std::thread::spawn(move || {
            let r = runtime().block_on(server_speed(&url, 4_000_000, Duration::from_secs(8)));
            let text = match r {
                Ok(v) => format!("{v:.1} MB/S"),
                Err(e) => e,
            };
            let _ = slint::invoke_from_event_loop(move || {
                SPEEDS.with(|s| s.borrow_mut().insert(url, text));
                if let Some(ui) = weak.upgrade() {
                    rebuild_rows(&ui);
                }
            });
        });
    });

    let weak = ui.as_weak();
    ui.on_toggle_fav(move |url| {
        let url = url.to_string();
        let on = FAVS.with(|f| {
            let mut f = f.borrow_mut();
            if !f.remove(&url) {
                f.insert(url.clone());
                true
            } else {
                false
            }
        });
        with_db(|d| d.set_favorite(&url, on));
        if let Some(ui) = weak.upgrade() {
            rebuild_rows(&ui);
        }
    });

    // paste-import
    let weak = ui.as_weak();
    ui.on_import_servers(move |text, tv| {
        let Some(ui) = weak.upgrade() else { return };
        let cat = if tv { Category::LiveTv } else { Category::Media };
        let rep = SERVERS.with(|s| parse_bulk(&text, cat, &s.borrow()));
        if !rep.added.is_empty() {
            with_db(|d| d.add_custom_servers(now_ts(), &rep.added));
            SERVERS.with(|s| s.borrow_mut().extend(rep.added.iter().cloned()));
        }
        ui.set_add_msg(format!("ADDED {}   DUPLICATE {}   INVALID {}", rep.added.len(), rep.duplicates, rep.invalid).into());
        if !rep.added.is_empty() {
            ui.set_add_text("".into());
            ui.set_adding(false);
        }
        rebuild_rows(&ui);
    });

    // purge offline: first tap arms, second tap removes
    let weak = ui.as_weak();
    ui.on_purge_offline(move || {
        let Some(ui) = weak.upgrade() else { return };
        let dead: Vec<String> = RESULTS.with(|r| r.borrow().iter().filter(|x| x.status == Status::Offline).map(|x| x.url.clone()).collect());
        if dead.is_empty() {
            ui.set_purge_label("0 OFFLINE".into());
            return;
        }
        if !PURGE_ARMED.with(|p| p.replace(true)) {
            ui.set_purge_label(format!("SURE? {}", dead.len()).into());
            return;
        }
        disarm_purge(&ui);
        with_db(|d| d.remove_servers(&dead));
        let set: HashSet<&String> = dead.iter().collect();
        SERVERS.with(|s| s.borrow_mut().retain(|x| !set.contains(&x.url)));
        FAVS.with(|f| f.borrow_mut().retain(|x| !set.contains(x)));
        let (total, left) = RESULTS.with(|r| {
            r.borrow_mut().retain(|x| !set.contains(&x.url));
            (SERVERS.with(|s| s.borrow().len()), r.borrow().clone())
        });
        apply_summary(&ui, &left, total);
        rebuild_rows(&ui);
    });
}

// ---------------------------------------------------------------- charts

/// SVG path (viewbox 1000x1000) for a line chart of `values`, scaled to their max.
pub fn chart_path(values: &[f64]) -> String {
    if values.is_empty() {
        return String::new();
    }
    let max = values.iter().cloned().fold(f64::MIN, f64::max).max(1.0);
    let n = values.len();
    let pt = |i: usize, v: f64| -> (f64, f64) {
        let x = if n == 1 { 500.0 } else { i as f64 * 1000.0 / (n - 1) as f64 };
        (x, 1000.0 - (v / max).clamp(0.0, 1.0) * 1000.0)
    };
    let mut out = String::new();
    for (i, v) in values.iter().enumerate() {
        let (x, y) = pt(i, *v);
        out += &format!("{} {:.0} {:.0} ", if i == 0 { "M" } else { "L" }, x, y);
    }
    if n == 1 {
        let (x, y) = pt(0, values[0]);
        out += &format!("L {:.0} {:.0}", x + 1.0, y);
    }
    out.trim_end().to_string()
}

// ---------------------------------------------------------------- home dashboard + tools

fn refresh_home(ui: &MainWindow, st: &mut HomeState) {
    if let Ok(txt) = std::fs::read_to_string("/proc/net/dev") {
        let (rx, tx) = netmeter::parse_proc_net_dev(&txt);
        let sp = st.meter.update(rx, tx, st.t0.elapsed().as_secs_f64());
        ui.set_live_down(netmeter::fmt_rate(sp.down).into());
        ui.set_live_up(netmeter::fmt_rate(sp.up).into());
    }
    if let Some(m) = sysinfo::memory() {
        ui.set_ram_pct(m.used_pct() as f32);
        ui.set_ram_text(format!("{} / {}", sysinfo::fmt_bytes(m.used_kb() * 1024), sysinfo::fmt_bytes(m.total_kb * 1024)).into());
    }
    let cur = sysinfo::cpu_times();
    let usage = sysinfo::cpu_usage(&st.cpu_prev, &cur);
    if let Some(u) = usage.first() {
        ui.set_cpu_pct(*u as f32);
        ui.set_cpu_text(format!("{:.0}%", u).into());
    }
    st.cpu_prev = cur;
    if let Some(d) = sysinfo::storage(DATA_PATH) {
        let used = d.total_bytes.saturating_sub(d.free_bytes);
        ui.set_disk_pct((used as f64 * 100.0 / d.total_bytes.max(1) as f64) as f32);
        ui.set_disk_text(format!("{} free", sysinfo::fmt_bytes(d.free_bytes)).into());
    }
    if let Some(b) = sysinfo::battery() {
        ui.set_batt_pct(b.level_pct as f32);
        ui.set_batt_text(format!("{}%{}", b.level_pct, if b.charging { " CHG" } else { "" }).into());
    }
    // heavier data only while the Tools page is open
    if ui.get_page() == 3 {
        let cores: Vec<CoreRow> = usage
            .iter()
            .skip(1)
            .take(8)
            .enumerate()
            .map(|(i, u)| CoreRow {
                label: format!("CPU{i}").into(),
                pct: *u as f32,
                text: match sysinfo::cpu_freq_mhz(i) {
                    Some(f) => format!("{u:.0}%  {f}MHZ"),
                    None => format!("{u:.0}%"),
                }
                .into(),
            })
            .collect();
        ui.set_cores(ModelRc::new(VecModel::from(cores)));
        let list: Vec<ProcRow> = procs::top(40).into_iter().map(|p| ProcRow { name: p.name.into(), mem: sysinfo::fmt_bytes(p.rss_kb * 1024).into() }).collect();
        ui.set_procs(ModelRc::new(VecModel::from(list)));
    }
}

/// One immediate refresh (also used by the screenshot tool).
pub fn refresh_now(ui: &MainWindow) {
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            refresh_home(ui, st);
        }
    });
}

fn start_timer(ui: &MainWindow) {
    let secs = ui.get_refresh_secs().clamp(1, 60) as u64;
    let weak = ui.as_weak();
    TIMER.with(|t| {
        t.start(slint::TimerMode::Repeated, Duration::from_secs(secs), move || {
            if let Some(ui) = weak.upgrade() {
                refresh_now(&ui);
            }
        })
    });
}

/// Refresh Home / Tools on a timer (interval from Settings).
pub fn bind_home(ui: &MainWindow) {
    STATE.with(|s| *s.borrow_mut() = Some(HomeState { meter: Meter::new(0.6), cpu_prev: sysinfo::cpu_times(), t0: std::time::Instant::now() }));
    refresh_now(ui);
    start_timer(ui);
}

/// CLEAN RAM: before/after reading + honest message.
pub fn bind_tools(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.on_clean_ram(move || {
        let Some(w) = weak.upgrade() else { return };
        w.set_clean_msg("CLEANING...".into());
        let weak = weak.clone();
        std::thread::spawn(move || {
            let avail = || sysinfo::memory().map_or(0, |m| m.available_kb);
            let before = avail();
            let res = platform::current().clean_ram();
            std::thread::sleep(Duration::from_millis(500));
            let after = avail();
            let msg = match res {
                Ok(n) => format!("{n} APPS STOPPED. FREED {}", sysinfo::fmt_bytes(after.saturating_sub(before) * 1024)),
                Err(e) => format!("NOT DONE: {e}"),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_clean_msg(msg.into());
                }
            });
        });
    });
}

// ---------------------------------------------------------------- language + settings + persistence

pub fn apply_lang(ui: &MainWindow, lang: Lang) {
    strings_gen::apply_strings(ui, lang);
    ui.global::<Theme>().set_mono(if lang == Lang::Bn { "Noto Sans Bengali" } else { "Courier Prime" }.into());
    ui.global::<Theme>().set_bn(lang == Lang::Bn);
    ui.set_lang(lang.code().into());
}

fn save_setting(k: &str, v: &str) {
    with_db(|d| d.set_setting(k, v));
}

/// Open the SQLite file, restore settings/servers/favourites/history, and persist future changes.
pub fn open_db(ui: &MainWindow, path: &str) {
    let db = match Db::open(path) {
        Ok(d) => d,
        Err(e) => {
            ui.set_about(format!("DATABASE ERROR: {e}").into());
            return;
        }
    };
    let dir = std::path::Path::new(path).parent().filter(|p| !p.as_os_str().is_empty()).map_or(".".to_string(), |p| p.to_string_lossy().to_string());
    OUT_DIR.with(|o| *o.borrow_mut() = dir);
    if let Ok(Some(v)) = db.setting("lite") {
        ui.global::<Theme>().set_lite(v == "1");
    }
    if let Ok(Some(v)) = db.setting("refresh") {
        ui.set_refresh_secs(v.parse().unwrap_or(1));
    }
    if let Ok(Some(v)) = db.setting("plan") {
        ui.set_plan_mbps(v.parse().unwrap_or(0));
    }
    if let Ok(Some(v)) = db.setting("lang") {
        apply_lang(ui, Lang::from_code(&v));
    }
    FAVS.with(|f| *f.borrow_mut() = db.favorites().unwrap_or_default().into_iter().collect());
    if let Ok(rows) = db.recent_speeds(30, None) {
        HIST.with(|h| *h.borrow_mut() = rows.iter().rev().filter_map(|r| r.down_mbps).collect());
    }
    ui.set_about(format!("NETBOOST {}\nHISTORY FILE: {path}\nRAM / CPU / NET METER, SPEED TEST,\nBDIX CHECKER, DIAGNOSTICS.\nNO ADS, NO TRACKING.", env!("CARGO_PKG_VERSION")).into());
    DB.with(|d| *d.borrow_mut() = Some(db));
    SERVERS.with(|s| *s.borrow_mut() = load_servers());
    rebuild_rows(ui);
    show_history(ui);
    refresh_history(ui);
    start_timer(ui);

    let weak = ui.as_weak();
    ui.on_settings_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        save_setting("lite", if ui.global::<Theme>().get_lite() { "1" } else { "0" });
        save_setting("refresh", &ui.get_refresh_secs().to_string());
        save_setting("plan", &ui.get_plan_mbps().to_string());
        let lang = Lang::from_code(&ui.get_lang());
        save_setting("lang", lang.code());
        apply_lang(&ui, lang);
        start_timer(&ui);
        refresh_history(&ui);
    });
}

fn save_speed_row(down: Option<f64>, up: Option<f64>, ping: Option<(f64, f64, f64)>) {
    with_db(|db| {
        let _ = db.add_speed(&SpeedRow {
            ts: now_ts(),
            mode: "normal".into(),
            network_type: None,
            isp: db.setting("isp").ok().flatten(),
            server: Some("speed.cloudflare.com".into()),
            ping_ms: ping.map(|p| p.0),
            jitter_ms: ping.map(|p| p.1),
            down_mbps: down,
            up_mbps: up,
            loss_pct: ping.map(|p| p.2),
        });
    });
}

fn save_scan(res: &[ProbeResult]) {
    with_db(|db| {
        let rows: Vec<_> = res.iter().map(|r| (r.url.clone(), r.status == Status::Online, r.tcp_ms, r.ttfb_ms, r.http_code)).collect();
        let _ = db.add_scans(now_ts(), &rows);
    });
}

// ---------------------------------------------------------------- speed test + history

pub fn show_history(ui: &MainWindow) {
    HIST.with(|h| {
        let h = h.borrow();
        ui.set_chart_path(chart_path(&h).into());
        ui.set_chart_note(if h.is_empty() { "NO HISTORY YET".into() } else { format!("LAST {} TESTS - BEST {:.1}", h.len(), h.iter().cloned().fold(0.0, f64::max)).into() });
    });
}

/// History list + insights text (summary, peak vs off-peak, best hour, plan delivered).
pub fn refresh_history(ui: &MainWindow) {
    let rows = with_db(|d| d.recent_speeds(200, None).unwrap_or_default());
    let Some(rows) = rows else {
        ui.set_insights("NO DATABASE".into());
        return;
    };
    let off = timeutil::local_offset(now_ts());
    let list: Vec<HistRow> = rows
        .iter()
        .take(60)
        .map(|r| HistRow {
            when: timeutil::fmt_ts(r.ts, off).into(),
            down: r.down_mbps.map_or("-".into(), |v| format!("{v:.1}")).into(),
            up: r.up_mbps.map_or("-".into(), |v| format!("{v:.1}")).into(),
            ping: r.ping_ms.map_or("-".into(), |v| format!("{v:.0}")).into(),
        })
        .collect();
    ui.set_hist_rows(ModelRc::new(VecModel::from(list)));
    ui.set_insights(insights_text(&rows, off, ui.get_plan_mbps()).into());
}

pub fn insights_text(rows: &[SpeedRow], offset: i64, plan: i32) -> String {
    let Some(s) = analytics::summarize(rows) else { return "NO TESTS YET".into() };
    let mut t = format!("TESTS {}  AVG {:.1}  BEST {:.1}  WORST {:.1}", s.count, s.avg_down, s.best_down, s.worst_down);
    let prof = analytics::hourly_profile(rows, offset);
    if let Some((pk, off)) = analytics::peak_vs_offpeak(&prof) {
        t += &format!("\nPEAK 18-23H {pk:.1}   OFF-PEAK 02-07H {off:.1}");
    }
    if let Some((h, v)) = analytics::best_hour(&prof) {
        t += &format!("\nBEST HOUR {h:02}:00 ({v:.1} MBPS)");
    }
    if let Some(p) = analytics::plan_percent(s.avg_down, plan as f64) {
        t += &format!("\nPLAN {plan} MBPS: {p:.0}% DELIVERED");
    }
    t
}

pub fn bind_speed(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.on_start_speed(move || {
        use netboost_core::speedtest::{self, SpeedConfig};
        let Some(w) = weak.upgrade() else { return };
        if w.get_speed_small() == "TESTING" {
            return;
        }
        w.set_speed_small("TESTING".into());
        w.set_speed_big("...".into());
        w.set_speed_progress(0.05);
        w.set_speed_alert("".into());
        let weak = weak.clone();
        std::thread::spawn(move || {
            let rt = runtime();
            let step = |f: f32, big: String| {
                let w = weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = w.upgrade() {
                        ui.set_speed_progress(f);
                        ui.set_speed_big(big.into());
                    }
                });
            };
            let cfg = SpeedConfig::default();
            let ping = rt.block_on(speedtest::tcp_ping("speed.cloudflare.com", 443, 10, Duration::from_secs(2)));
            let ping_s = ping.as_ref().map_or("FAIL".to_string(), |p| format!("{:.0} MS", p.avg_ms));
            let (jit, loss) = ping.as_ref().map_or(("-".into(), "-".into()), |p| (format!("{:.1} MS", p.jitter_ms), format!("{:.0}%", p.loss_pct)));
            step(0.25, "PING".into());
            let down = rt.block_on(speedtest::download("https://speed.cloudflare.com/__down?bytes=100000000", &cfg));
            step(0.65, "DOWN".into());
            let up = rt.block_on(speedtest::upload("https://speed.cloudflare.com/__up", &cfg));
            let fmt = |r: &Result<f64, String>| r.as_ref().map_or("FAIL".to_string(), |v| format!("{v:.1}"));
            let (d, u) = (fmt(&down), fmt(&up));
            let dv = down.as_ref().ok().copied();
            let uv = up.as_ref().ok().copied();
            let pg = ping.as_ref().map(|p| (p.avg_ms, p.jitter_ms, p.loss_pct));
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                ui.set_sp_ping(ping_s.into());
                ui.set_sp_jitter(jit.into());
                ui.set_sp_loss(loss.into());
                ui.set_sp_down(format!("{d} MBPS").into());
                ui.set_sp_up(format!("{u} MBPS").into());
                ui.set_speed_big(d.into());
                ui.set_speed_small("MBPS DOWN".into());
                ui.set_speed_progress(1.0);
                if let Some(v) = dv {
                    let prev = HIST.with(|h| h.borrow().clone());
                    if analytics::is_speed_drop(&prev, v, 0.5) {
                        ui.set_speed_alert("ALERT: SPEED FELL BELOW HALF OF USUAL".into());
                    }
                    HIST.with(|h| {
                        let mut h = h.borrow_mut();
                        h.push(v);
                        let n = h.len();
                        if n > 30 {
                            h.drain(0..n - 30);
                        }
                    });
                }
                save_speed_row(dv, uv, pg);
                show_history(&ui);
                refresh_history(&ui);
            });
        });
    });

    let weak = ui.as_weak();
    ui.on_export_csv(move || {
        let Some(ui) = weak.upgrade() else { return };
        let msg = match with_db(|d| d.speeds_between(0, i64::MAX)) {
            Some(Ok(rows)) if !rows.is_empty() => {
                let csv = export::speeds_to_csv(&rows, timeutil::local_offset(now_ts()));
                let path = OUT_DIR.with(|o| format!("{}/netboost_history.csv", o.borrow()));
                match std::fs::write(&path, csv) {
                    Ok(()) => format!("SAVED {} TESTS: {path}", rows.len()),
                    Err(e) => format!("CSV FAILED: {e}"),
                }
            }
            Some(_) => "NO TESTS TO EXPORT".into(),
            None => "NO DATABASE".into(),
        };
        ui.set_chart_note(msg.into());
    });

    let weak = ui.as_weak();
    ui.on_make_report(move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_chart_note(make_report_file(ui.get_plan_mbps()).into());
    });
}

/// Writes the ISP complaint PDF for the last 30 days and returns a status message.
fn make_report_file(plan: i32) -> String {
    if plan <= 0 {
        return "SET YOUR PLAN IN SETTINGS FIRST".into();
    }
    let now = now_ts();
    let from = now - 30 * 86_400;
    let Some((rows, isp)) = with_db(|d| (d.speeds_between(from, now).unwrap_or_default(), d.setting("isp").ok().flatten())) else {
        return "NO DATABASE".into();
    };
    let Some(summary) = analytics::summarize(&rows) else { return "NO TESTS IN THE LAST 30 DAYS".into() };
    let off = timeutil::local_offset(now);
    let data = report::ReportData {
        period: format!("{} to {}", timeutil::date_of(from, off), timeutil::date_of(now, off)),
        isp: isp.unwrap_or_else(|| "UNKNOWN (RUN MY IP IN DIAGNOSE)".into()),
        plan_mbps: plan as f64,
        peak_offpeak: analytics::peak_vs_offpeak(&analytics::hourly_profile(&rows, off)),
        samples: rows.iter().filter_map(|r| r.down_mbps.map(|d| (timeutil::fmt_ts(r.ts, off), d, r.up_mbps, r.ping_ms))).collect(),
        summary,
    };
    let path = OUT_DIR.with(|o| format!("{}/netboost_isp_report.pdf", o.borrow()));
    match std::fs::write(&path, report::isp_report_pdf(&data)) {
        Ok(()) => format!("REPORT SAVED: {path}"),
        Err(e) => format!("REPORT FAILED: {e}"),
    }
}

// ---------------------------------------------------------------- diagnostics

/// "host" or "host:port" (IPv6 literals are not parsed).
pub fn split_host_port(s: &str, default_port: u16) -> (String, u16) {
    match s.trim().rsplit_once(':') {
        Some((h, p)) if !h.contains(':') && p.parse::<u16>().is_ok() => (h.to_string(), p.parse().unwrap_or(default_port)),
        _ => (s.trim().to_string(), default_port),
    }
}

/// kind: 0 ping, 1 DNS compare, 2 my IP, 3 port. Returns (text, ISP name to remember).
pub async fn run_diag(kind: i32, host: &str) -> (String, Option<String>) {
    use diagnostics::*;
    match kind {
        0 => {
            let (h, p) = split_host_port(host, 443);
            match netboost_core::speedtest::tcp_ping(&h, p, 8, Duration::from_secs(2)).await {
                Some(s) => (format!("PING {h}:{p}\nMIN {:.0} / AVG {:.0} / MAX {:.0} MS\nJITTER {:.1} MS   LOSS {:.0}%", s.min_ms, s.avg_ms, s.max_ms, s.jitter_ms, s.loss_pct), None),
                None => (format!("PING {h}:{p}\nNO REPLY"), None),
            }
        }
        1 => {
            let domain = if host.contains('.') && host.parse::<std::net::IpAddr>().is_err() { host.trim() } else { "google.com" };
            let r = dns_compare(&public_dns_servers(), domain, 3, Duration::from_secs(2)).await;
            let mut t = format!("DNS SPEED FOR {domain}\n");
            for (i, x) in r.iter().enumerate() {
                t += &match x.avg_ms {
                    Some(ms) => format!("{}. {} ..... {ms:.0} MS\n", i + 1, x.name),
                    None => format!("{}. {} ..... NO ANSWER\n", i + 1, x.name),
                };
            }
            if let Some(best) = r.first().filter(|x| x.avg_ms.is_some()) {
                t += &format!("\nFASTEST: {}", best.name);
            }
            (t, None)
        }
        2 => match fetch_ip_info().await {
            Ok(i) => {
                let bd = detect_bd_isp(&i.isp);
                let t = format!("IP   {}\nISP  {}\nCITY {} {}\n{}", i.ip, i.isp, i.city, i.country, bd.map_or(String::new(), |n| format!("BD ISP: {n}")));
                (t, Some(bd.map_or(i.isp.clone(), str::to_string)))
            }
            Err(e) => (format!("IP INFO FAILED: {e}"), None),
        },
        _ => {
            let (h, p) = split_host_port(host, 443);
            match port_check(&h, p, Duration::from_secs(3)).await {
                (true, Some(ms)) => (format!("{h}:{p}\nOPEN  ({ms} MS)"), None),
                _ => (format!("{h}:{p}\nCLOSED OR UNREACHABLE"), None),
            }
        }
    }
}

pub fn bind_diag(ui: &MainWindow) {
    let weak = ui.as_weak();
    ui.on_run_diag(move |kind, host| {
        let Some(w) = weak.upgrade() else { return };
        if w.get_diag_busy() {
            return;
        }
        w.set_diag_busy(true);
        let (host, weak) = (host.to_string(), weak.clone());
        std::thread::spawn(move || {
            let (text, isp) = runtime().block_on(run_diag(kind, &host));
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(isp) = isp {
                    save_setting("isp", &isp);
                }
                if let Some(ui) = weak.upgrade() {
                    ui.set_diag_out(text.into());
                    ui.set_diag_busy(false);
                }
            });
        });
    });
}

/// Test hook: pretend a scan finished with these results.
#[doc(hidden)]
pub fn set_results_for_test(ui: &MainWindow, res: Vec<ProbeResult>) {
    let total = SERVERS.with(|s| s.borrow().len());
    apply_summary(ui, &res, total);
    RESULTS.with(|r| *r.borrow_mut() = res);
    rebuild_rows(ui);
}

/// Wire everything.
pub fn bind_all(ui: &MainWindow) {
    bind_bdix(ui);
    bind_home(ui);
    bind_speed(ui);
    bind_tools(ui);
    bind_diag(ui);
}

#[cfg(test)]
mod tests {
    use super::*;
    use netboost_core::bdix::Scope;

    fn srv(t: &str, u: &str, c: Category) -> Server {
        Server { title: t.into(), url: u.into(), cat: c }
    }
    fn res(t: &str, u: &str, c: Category, on: bool, ms: u32) -> ProbeResult {
        ProbeResult { title: t.into(), url: u.into(), cat: c, scope: Scope::Public, status: if on { Status::Online } else { Status::Offline }, tcp_ms: on.then_some(ms), ttfb_ms: None, http_code: None }
    }
    fn titles(r: &[Row]) -> Vec<String> {
        r.iter().map(|x| x.title.to_string()).collect()
    }

    #[test]
    fn chart_paths() {
        assert_eq!(chart_path(&[]), "");
        assert_eq!(chart_path(&[10.0, 20.0, 5.0]), "M 0 500 L 500 0 L 1000 750");
        assert!(chart_path(&[7.0]).starts_with("M 500 0"));
    }

    #[test]
    fn rows_filter_rank_fav_speed_and_unscanned() {
        let servers = vec![
            srv("A", "http://a", Category::Media),
            srv("B", "http://b", Category::LiveTv),
            srv("C", "http://c", Category::Media),
            srv("D", "http://d", Category::Media),
            srv("NEW", "http://new", Category::Media),
        ];
        let results = vec![
            res("B", "http://b", Category::LiveTv, true, 5),
            res("A", "http://a", Category::Media, true, 9),
            res("C", "http://c", Category::Media, false, 0),
            res("GONE", "http://gone", Category::Media, true, 1), // removed server: must not show
        ];
        let favs: HashSet<String> = ["http://c".to_string()].into();
        let speeds: HashMap<String, String> = [("http://a".to_string(), "12.5 MB/S".to_string())].into();
        let mk = |status, ty, q: &str| make_rows(&ListState { servers: &servers, results: &results, favs: &favs, speeds: &speeds, status, ty, query: q });

        let all = mk(0, 0, "");
        assert_eq!(titles(&all), vec!["B", "A", "C", "D", "NEW"]);
        assert_eq!((all[0].rank, all[1].rank, all[2].rank), (1, 2, 0)); // ranks only for online
        assert!(all[0].scanned && !all[3].scanned);
        assert!(all[2].fav && !all[0].fav);
        assert!(all[1].host.contains("12.5 MB/S"));
        assert_eq!(titles(&mk(1, 0, "")), vec!["B", "A"]);
        assert_eq!(titles(&mk(2, 0, "")), vec!["C"]);
        assert_eq!(titles(&mk(3, 0, "")), vec!["C"]);
        assert_eq!(titles(&mk(0, 2, "")), vec!["B"]);
        assert_eq!(titles(&mk(0, 0, "ne")), vec!["NEW"]);
        assert_eq!(titles(&mk(0, 0, "HTTP://B")), vec!["B"]); // url search, case-insensitive
    }

    #[test]
    fn unscanned_list_when_no_results() {
        let servers = vec![srv("A", "http://a", Category::Media)];
        let r = make_rows(&ListState { servers: &servers, results: &[], favs: &HashSet::new(), speeds: &HashMap::new(), status: 0, ty: 0, query: "" });
        assert_eq!(r.len(), 1);
        assert!(!r[0].scanned);
    }

    #[test]
    fn host_port_split() {
        assert_eq!(split_host_port("example.com", 443), ("example.com".into(), 443));
        assert_eq!(split_host_port(" 10.0.0.1:8080 ", 443), ("10.0.0.1".into(), 8080));
        assert_eq!(split_host_port("::1", 80), ("::1".into(), 80));
    }

    #[tokio::test]
    async fn diag_port_and_ping_against_local_listener() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let (open, _) = run_diag(3, &format!("127.0.0.1:{port}")).await;
        assert!(open.contains("OPEN"), "{open}");
        let (closed, _) = run_diag(3, "127.0.0.1:1").await;
        assert!(closed.contains("CLOSED"));
        let (ping, _) = run_diag(0, &format!("127.0.0.1:{port}")).await;
        assert!(ping.contains("LOSS 0%"), "{ping}");
    }

    #[test]
    fn insights_text_content() {
        let mk = |ts: i64, d: f64| SpeedRow { ts, mode: "normal".into(), network_type: None, isp: None, server: None, ping_ms: None, jitter_ms: None, down_mbps: Some(d), up_mbps: None, loss_pct: None };
        assert_eq!(insights_text(&[], 0, 20), "NO TESTS YET");
        let rows = [mk(12 * 3600, 8.0), mk(22 * 3600, 40.0)];
        let t = insights_text(&rows, 6 * 3600, 20);
        assert!(t.contains("TESTS 2") && t.contains("PEAK 18-23H 8.0") && t.contains("OFF-PEAK 02-07H 40.0"), "{t}");
        assert!(t.contains("PLAN 20 MBPS: 120% DELIVERED"), "{t}");
        assert!(!insights_text(&rows, 6 * 3600, 0).contains("PLAN"));
    }

    #[test]
    fn slint_strings_match_table() {
        // every table key is a Slint property (generated setters compile) and nothing extra is declared
        let src = include_str!("../ui/main.slint");
        let block = &src[src.find("export global Strings {").unwrap()..];
        let block = &block[..block.find("\n}\n").unwrap()];
        assert_eq!(block.matches("in property <string>").count(), netboost_core::i18n::TABLE.len());
        for (k, en, _) in netboost_core::i18n::TABLE {
            assert!(block.contains(&format!("{k}: \"{en}\";")), "Slint default for {k} differs from English table");
        }
    }
}

/// Android entry point (NativeActivity via android-activity). UNVERIFIED: written against the Slint docs,
/// never built for an Android target or run on a device in the authoring sandbox.
#[cfg(all(target_os = "android", feature = "android"))]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let data_dir = app.internal_data_path();
    // SAFETY: pointers come straight from android-activity and stay valid for the process lifetime.
    match unsafe { netboost_core::android::AndroidPlatform::new(app.vm_as_ptr().cast(), app.activity_as_ptr().cast()) } {
        Ok(p) => netboost_core::platform::set_current(Box::new(p)),
        Err(e) => eprintln!("netboost: platform init failed: {e}"),
    }
    slint::android::init(app).expect("slint android init");
    let ui = MainWindow::new().expect("window");
    bind_all(&ui);
    let db = data_dir.map(|d| d.join("netboost.db")).and_then(|p| p.to_str().map(String::from)).unwrap_or_else(|| "netboost.db".into());
    open_db(&ui, &db);
    ui.run().expect("run");
}
