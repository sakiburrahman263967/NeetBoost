use netboost_core::{
    db::{Db, SpeedRecord},
    meter::Meter,
    net::{self, Cancel, Category, Probe, Server, Speed},
    platform::Platform,
    report,
    update::{self, SignedList},
    Result,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::{runtime::Builder, sync::mpsc};

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub lite: bool,
    pub sound: bool,
    pub haptic: bool,
    pub low_ram: String,
    pub bangla: bool,
    pub mbps: bool,
    pub interval: i32,
    pub download: String,
    #[serde(skip)]
    pub cloud_token: String,
    pub upload: String,
    pub plan: String,
    pub isp: String,
    pub alert_percent: String,
    pub limit: String,
    pub list_url: String,
    pub list_key: String,
    pub meter_notification: bool,
    pub scheduled_test: bool,
    pub schedule_hours: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lite: false,
            sound: false,
            haptic: false,
            low_ram: String::new(),
            bangla: false,
            mbps: false,
            interval: 1,
            download: String::new(),
            cloud_token: String::new(),
            upload: String::new(),
            plan: String::new(),
            isp: String::new(),
            alert_percent: String::new(),
            limit: String::new(),
            list_url: String::new(),
            list_key: String::new(),
            meter_notification: false,
            scheduled_test: false,
            schedule_hours: 6,
        }
    }
}

#[derive(Clone)]
pub struct Row {
    pub title: String,
    pub url: String,
    pub detail: String,
    pub state: i32,
    pub star: bool,
    pub tv: bool,
}

#[derive(Default)]
pub struct View {
    pub rates: Option<(f64, f64)>,
    pub meter_note: String,
    pub usage: String,
    pub transport_usage: String,
    pub status: String,
    pub scan_label: String,
    pub progress: f32,
    pub busy: bool,
    pub normal: String,
    pub bdix: String,
    pub history: String,
    pub trend: Vec<f32>,
    pub tools: String,
    pub ram: Vec<f32>,
    pub ram_label: String,
    pub cpu: String,
    pub diagnostics: String,
    pub app_usage: String,
    pub recent: Option<Vec<String>>,
    pub rows: Vec<Row>,
    pub revision: u64,
    pub initial_settings: Option<Settings>,
    pub notification_state: Option<bool>,
}

pub enum Command {
    Scan,
    Cancel,
    Speed(bool),
    Add(String, bool),
    Favorite(String, bool),
    Sample(String),
    Play(String),
    Feedback(bool,bool),
    Tools,
    AppUsage(u32,String,String),
    TransportDays,
    UsageAccess,
    RecentApps,
    PublicNetwork,
    WifiScan,
    ClearCache,
    SharedStorage,
    MeterNotification(bool),
    Schedule(bool, String),
    AppInfo(String),
    CleanApp(String),
    ProtectApps(String, bool),
    Trace(String),
    Dns(String),
    Tcp(String),
    Save(Settings),
    History(u32,String,String,String),
    ServerHistory(String),
    Offline(bool),
    RestoreHidden,
    Document(String),
    Export,
    Report,
    UpdateList(String, String),
    ListUpdated(String, String, Result<(String, SignedList)>),
    Stop,
    Probe(Probe, usize, usize),
    ScanDone,
    ComparisonScanned(Vec<Probe>),
    SampleDone(String, Result<Speed>),
    SpeedDone(Vec<SpeedRecord>, bool),
    DiagnosticDone(String),
}

pub fn start(platform: Arc<dyn Platform>, path: PathBuf, active: Arc<AtomicBool>) -> (mpsc::UnboundedSender<Command>, Arc<Mutex<View>>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let view = Arc::new(Mutex::new(View::default()));
    let mut worker = Worker {
        view: Arc::clone(&view),
        sender: sender.clone(),
        platform,
        path,
        active,
        was_active: false,
        next_scheduled_test: None,
        platform_schedule: false,
        history_filter: (30,String::new(),String::new(),String::new()),
        hidden: HashSet::new(),
        db: None,
        settings: Settings::default(),
        servers: Vec::new(),
        feed_revision: 0,
        feed_key: String::new(),
        probes: HashMap::new(),
        speeds: HashMap::new(),
        favorites: HashSet::new(),
        cancel: None,
        meter: Meter::default(),
        cpu: Default::default(),
        last_tick: Instant::now(),
    };
    std::thread::spawn(move || {
        match Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Ok(runtime) => runtime.block_on(worker.run(receiver)),
            Err(error) => worker.status(format!("Could not start network worker: {error}")),
        }
    });
    (sender, view)
}

struct Worker {
    view: Arc<Mutex<View>>,
    sender: mpsc::UnboundedSender<Command>,
    platform: Arc<dyn Platform>,
    path: PathBuf,
    active: Arc<AtomicBool>,
    was_active: bool,
    next_scheduled_test: Option<Instant>,
    platform_schedule: bool,
    history_filter: (u32,String,String,String),
    hidden: HashSet<String>,
    db: Option<Db>,
    settings: Settings,
    servers: Vec<Server>,
    feed_revision: u64,
    feed_key: String,
    probes: HashMap<String, Probe>,
    speeds: HashMap<String, Speed>,
    favorites: HashSet<String>,
    cancel: Option<Cancel>,
    meter: Meter,
    cpu: netboost_core::platform::CpuMeter,
    last_tick: Instant,
}

impl Worker {
    fn update(&self, change: impl FnOnce(&mut View)) {
        if let Ok(mut view) = self.view.lock() {
            change(&mut view);
        }
    }

    fn status(&self, text: impl Into<String>) {
        self.update(|view| view.status = text.into());
    }

    fn db(&self) -> Result<&Db> {
        self.db.as_ref().ok_or_else(|| "Local database unavailable".into())
    }

    async fn run(&mut self, mut receiver: mpsc::UnboundedReceiver<Command>) {
        self.initialize();
        let mut clock = tokio::time::interval(Duration::from_millis(250));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = clock.tick() => self.tick(),
                command = receiver.recv() => {
                    match command {
                        None | Some(Command::Stop) => break,
                        Some(command) => {
                            if let Err(error) = self.dispatch(command) {
                                self.status(error.to_string());
                            }
                        }
                    }
                }
            }
        }
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn initialize(&mut self) {
        self.status("READY");
        match net::bundled() {
            Ok(servers) => self.servers = servers,
            Err(error) => self.status(format!("Bundled server list: {error}")),
        }
        match Db::open(&self.path.join("netboost.sqlite3")) {
            Ok(db) => self.db = Some(db),
            Err(error) => self.status(format!("Database: {error}")),
        }
        if let Err(error) = self.restore() {
            self.status(format!("Local storage: {error}"));
        }
        if self.settings.scheduled_test {
            let delay = self.settings.schedule_hours.clamp(1, 168) * 3600;
            match self.platform.schedule_speed_test(Some(self.settings.schedule_hours.clamp(1, 168))) {
                Ok(true) => self.platform_schedule = true,
                Ok(false) => self.next_scheduled_test = Some(Instant::now() + Duration::from_secs(u64::from(delay))),
                Err(error) => self.status(format!("Scheduled test: {error}")),
            }
        }
        self.update(|view| view.initial_settings = Some(self.settings.clone()));
        self.publish_rows();
        self.refresh_tools();
    }

    fn restore(&mut self) -> Result<()> {
        if let Some(saved) = self.db()?.get("settings")? {
            self.settings = serde_json::from_str(&saved)?;
        }
        self.hidden = self.db()?.get("hidden-servers")?.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default();
        self.favorites = self.db()?.favorites()?.into_iter().collect();
        if let Some(feed) = self.db()?.get("signed-list")? {
            let cached = (|| -> Result<_> {
                let (url, key, body): (String, String, String) = serde_json::from_str(&feed)?;
                Ok((update::verify(body.as_bytes(), &key)?, url, key))
            })();
            match cached {
                Ok((list, url, key)) => {
                    self.servers = list.servers;
                    self.feed_revision = list.revision;
                    self.feed_key = key.clone();
                    self.settings.list_key = key;
                    self.settings.list_url = url;
                }
                Err(error) => self.status(format!("Using bundled list: {error}")),
            }
        }
        for custom in self.db()?.custom_servers()? {
            self.merge(custom);
        }
        self.publish_history()
    }

    fn merge(&mut self, server: Server) {
        let endpoint = net::endpoint(&server.url).ok();
        match self.servers.iter_mut().find(|row| net::endpoint(&row.url).ok() == endpoint) {
            Some(old) => {
                let url = old.url.clone();
                *old = Server { url, ..server };
            }
            None => self.servers.push(server),
        }
    }

    fn tick(&mut self) {
        let active = self.active.load(Ordering::Relaxed);
        if self.was_active && !active {
            self.meter = Meter::default();
            self.cpu=Default::default();
            self.update(|view| {
                view.rates = None;
                view.meter_note = "METER PAUSED IN BACKGROUND".into();
            });
        }
        if active && !self.was_active {
            if self.settings.meter_notification {
                if let Err(error) = self.platform.set_meter_notification(true) {
                    self.status(format!("Live notification: {error}"));
                    self.update(|view| view.notification_state = Some(false));
                }
            }
            let _ = self.publish_history();
        }
        self.was_active = active;
        if !active {
            return;
        }
        let now = Instant::now();
        if self.settings.scheduled_test && !self.platform_schedule {
            let due = self.next_scheduled_test.is_some_and(|deadline| now >= deadline);
            if due && self.cancel.is_none() {
                self.next_scheduled_test = Some(now + Duration::from_secs(u64::from(self.settings.schedule_hours.clamp(1, 168)) * 3600));
                if let Err(error) = self.speed_test(false) {
                    self.status(format!("Scheduled test: {error}"));
                } else {
                    self.status("SCHEDULED TEST STARTED");
                }
            }
        } else {
            self.next_scheduled_test = None;
        }
        if now.duration_since(self.last_tick) < Duration::from_secs(self.settings.interval.clamp(1, 5) as u64) {
            return;
        }
        self.last_tick = now;
        let core_usage=match std::fs::read_to_string("/proc/stat") {
            Ok(stat) => {
                let cores=self.cpu.update(&stat);
                if cores.is_empty() {"CPU · waiting for a second reading".into()} else {
                    cores.iter().take(64).map(|(core,pct)|format!("CPU {core} {pct:.0}%")).collect::<Vec<_>>().join(" · ")
                }
            }
            Err(_) => "Per-core usage unavailable on this device".into(),
        };
        self.update(|v|v.cpu=core_usage);
        if let Some((total,available))=std::fs::read_to_string("/proc/meminfo").ok()
            .and_then(|text|netboost_core::platform::memory_kib(&text)).filter(|(t,_)|*t>0) {
            let mib=available as f64 / 1024.;
            let low=positive_number(&self.settings.low_ram).is_some_and(|threshold|mib<threshold);
            self.update(|v| {
                if v.ram.len()>=30 {v.ram.remove(0);}
                v.ram.push((total.saturating_sub(available) as f32 / total as f32).clamp(0.,1.));
                v.ram_label=format!("{} · {mib:.0} MiB available",if low {"LOW RAM"}else{"RAM"});
            });
        }
        match self.platform.traffic() {
            Ok(traffic) => {
                let Some((delta, rx, tx)) = self.meter.sample(now, traffic) else {
                    self.update(|view| {
                        view.rates = None;
                        view.meter_note = "ESTABLISHING COUNTER BASELINE".into();
                    });
                    return;
                };
                let usage = (|| -> Result<String> {
                    let db = self.db()?;
                    db.add_usage(delta)?;
                    let today = db.usage(1)?;
                    let week = db.usage(7)?;
                    let month = db.usage(30)?;
                    let total_mb = (today.rx as f64 + today.tx as f64) / 1_000_000.0;
                    let cap = positive_number(&self.settings.limit);
                    let limit = if cap.is_some_and(|cap| total_mb >= cap) { "\nDAILY DATA LIMIT REACHED" } else { "" };
                    Ok(format!(
                        "TODAY  ....  ↓ {:.1} / ↑ {:.1} MB\n7 DAYS  ...  ↓ {:.1} / ↑ {:.1} MB\n30 DAYS  ..  ↓ {:.1} / ↑ {:.1} MB{limit}",
                        today.rx as f64 / 1_000_000.0, today.tx as f64 / 1_000_000.0,
                        week.rx as f64 / 1_000_000.0, week.tx as f64 / 1_000_000.0,
                        month.rx as f64 / 1_000_000.0, month.tx as f64 / 1_000_000.0,
                    ))
                })();
                self.update(|view| {
                    view.rates = Some((rx, tx));
                    view.meter_note = "DEVICE-WIDE TRAFFIC".into();
                    view.usage = usage.unwrap_or_else(|error| format!("USAGE UNAVAILABLE • {error}"));
                });
            }
            Err(error) => {
                self.meter = Meter::default();
                self.update(|view| {
                    view.rates = None;
                    view.meter_note = error.to_string();
                });
            }
        }
    }

    fn publish_rows(&self) {
        let mut servers: Vec<_> = self.servers.iter().filter(|s| !self.hidden.contains(&s.url)).collect();
        servers.sort_by(|left, right| {
            let rank = |url: &str| {
                let speed = self.speeds.get(url).map(|s| s.mbps).unwrap_or(-1.0);
                let latency = self.probes.get(url).and_then(|p| p.response_ms).unwrap_or(f64::INFINITY);
                (speed, latency)
            };
            let (a, a_latency) = rank(&left.url);
            let (b, b_latency) = rank(&right.url);
            b.total_cmp(&a).then(a_latency.total_cmp(&b_latency))
        });
        let mut speed_rank = 0;
        let rows = servers.into_iter().map(|server| {
            let mut detail = Vec::new();
            if let Some(speed) = self.speeds.get(&server.url) {
                speed_rank += 1;
                let rank = match speed_rank { 1 => "1ST · ", 2 => "2ND · ", 3 => "3RD · ", _ => "" };
                detail.push(format!("{rank}{:.2} MB/s • {:.1} MB",
                    speed.mbps / 8.0, speed.bytes as f64 / 1_000_000.0));
            }
            if let Some(probe) = self.probes.get(&server.url) {
                detail.push(match probe.response_ms {
                    Some(ms) => format!("HTTP {} / {ms:.0} MS", probe.status.unwrap_or_default()),
                    None => probe.detail.clone(),
                });
            }
            if net::private_ipv4(&server.url) {
                detail.push("ISP-ONLY PRIVATE IP".into());
            }
            detail.push(server.url.clone());
            Row {
                title: server.title.clone(),
                url: server.url.clone(),
                detail: detail.join(" • "),
                state: match self.probes.get(&server.url) {
                    Some(probe) if probe.reachable => 1,
                    Some(_) => 2,
                    None => 0,
                },
                star: self.favorites.contains(&server.url),
                tv: server.cat == Category::Tv,
            }
        }).collect();
        self.update(|view| {
            view.rows = rows;
            view.revision = view.revision.wrapping_add(1);
        });
    }

    fn begin(&mut self) -> Result<Cancel> {
        if self.cancel.is_some() {
            return Err("A test or scan is already running".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        self.update(|view| view.busy = true);
        Ok(cancel)
    }

    fn finish(&mut self) -> bool {
        let cancelled = self.cancel.take().is_some_and(|cancel| cancel.load(Ordering::Relaxed));
        self.update(|view| view.busy = false);
        cancelled
    }

    fn refresh_tools(&self) {
        let text = self.platform.tools().unwrap_or_else(|error| error.to_string());
        self.update(|view| view.tools = text);
    }

    fn speed_test(&mut self, compare: bool) -> Result<()> {
        let settings = self.settings.clone();
        let transport = self.platform.transport();
        let bdix = compare.then(|| self.speeds.iter()
            .filter(|(url, _)| self.probes.get(*url).is_some_and(|probe| probe.reachable))
            .max_by(|left, right| left.1.mbps.total_cmp(&right.1.mbps))
            .map(|(url, _)| url.clone())).flatten();
        let mut candidates: Vec<_> = self.probes.values().filter(|p| p.reachable && !self.hidden.contains(&p.url)).collect();
        candidates.sort_by(|a,b| a.response_ms.unwrap_or(f64::INFINITY).total_cmp(&b.response_ms.unwrap_or(f64::INFINITY)));
        let mut candidates: Vec<_>=candidates.into_iter().take(3).map(|p|p.url.clone()).collect();
        let scan_list=if compare && self.probes.is_empty() {
            self.servers.iter().filter(|s|!self.hidden.contains(&s.url)).cloned().collect()
        } else { Vec::new() };
        let client = net::client()?;
        let cancel = self.begin()?;
        self.status("RUNNING SPEED TEST");
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let normal = measure_normal(&client, &settings, &cancel).await;
            let mut records = vec![normal];
            if !scan_list.is_empty() && !cancel.load(Ordering::Relaxed) {
                let mut checked=Vec::new();
                net::scan(&client,&scan_list,&cancel,32,|p| {
                    checked.push(p.clone());
                    let _=sender.send(Command::Probe(p,checked.len(),scan_list.len()));
                }).await;
                checked.sort_by(|a,b|a.response_ms.unwrap_or(f64::INFINITY).total_cmp(&b.response_ms.unwrap_or(f64::INFINITY)));
                candidates=checked.iter().filter(|p|p.reachable).take(3).map(|p|p.url.clone()).collect();
                let _=sender.send(Command::ComparisonScanned(checked));
            }
            let mut bdix=bdix;
            if compare && bdix.is_none() {
                let mut best=0.0;
                for url in candidates {
                    if cancel.load(Ordering::Relaxed) { break; }
                    if let Ok(sample)=net::download(&client,&url,512_000,&cancel).await {
                        if sample.bytes>=128*1024 && sample.mbps>best { best=sample.mbps; bdix=Some(url); }
                    }
                }
            }
            if let Some(url) = bdix.filter(|_| !cancel.load(Ordering::Relaxed)) {
                records.push(net::measure(&client, "bdix", &url, None, &cancel).await);
            }
            for r in &mut records { r.transport=transport.clone(); r.isp=settings.isp.clone(); }
            let _ = sender.send(Command::SpeedDone(records, compare));
        });
        Ok(())
    }

    fn scan(&mut self) -> Result<()> {
        let client = net::client()?;
        let cancel = self.begin()?;
        self.probes.clear();
        self.speeds.clear();
        self.publish_rows();
        self.update(|view| {
            view.progress = 0.0;
            view.scan_label = format!("0 / {}", self.servers.len());
        });
        self.status("SCANNING FROM THIS CONNECTION");
        let sender = self.sender.clone();
        let servers: Vec<_> = self.servers.iter().filter(|s| !self.hidden.contains(&s.url)).cloned().collect();
        tokio::spawn(async move {
            let mut done = 0;
            let total = servers.len();
            net::scan(&client, &servers, &cancel, 32, |probe| {
                done += 1;
                let _ = sender.send(Command::Probe(probe, done, total));
            }).await;
            let _ = sender.send(Command::ScanDone);
        });
        Ok(())
    }

    fn publish_history(&self) -> Result<()> {
        let (days, mode, network, isp) = &self.history_filter;
        let records = self.db()?.filtered_history(*days, mode, network, isp)?;
        let times = self.db()?.time_analysis()?;
        let history = if records.is_empty() {
            "NO TESTS MATCH THESE FILTERS.".into()
        } else {
            records.iter().map(|(date, record)| {
                format!("{date} UTC · {} · {} {}\nDOWN {} · UP {}{}", record.mode.to_uppercase(), record.transport, record.isp,
                    metric(record.down, "MBPS"), metric(record.up, "MBPS"), if record.note.contains("Speed drop:") { " · SPEED DROP" } else { "" })
            }).collect::<Vec<_>>().join("\n\n")
        };
        let downloads: Vec<_> = records.iter().rev().filter_map(|(_, result)| result.down).collect();
        let max = downloads.iter().copied().fold(0.0_f64, f64::max);
        let trend = if max > 0.0 {
            downloads.iter().map(|speed| (speed / max) as f32).collect()
        } else {
            Vec::new()
        };
        let summary = if downloads.is_empty() {
            String::new()
        } else {
            let min = downloads.iter().copied().fold(f64::INFINITY, f64::min);
            format!("AVG {:.1} · BEST {:.1} · LOW {:.1} MBPS\n\n",
                downloads.iter().sum::<f64>() / downloads.len() as f64, max, min)
        };
        self.update(|view| {
            view.history = format!("{times}\n\n{summary}{history}");
            view.trend = trend;
        });
        Ok(())
    }

    fn dispatch(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Scan => self.scan()?,
            Command::Speed(compare) => self.speed_test(compare)?,
            Command::Cancel => {
                if let Some(cancel) = &self.cancel {
                    cancel.store(true, Ordering::Relaxed);
                    self.status("STOP REQUESTED");
                }
            }
            Command::Probe(probe, done, total) => {
                self.probes.insert(probe.url.clone(), probe);
                self.update(|view| {
                    view.progress = done as f32 / total.max(1) as f32;
                    view.scan_label = format!("{done} / {total}");
                });
                if done % 12 == 0 {
                    self.publish_rows();
                }
            }
            Command::ComparisonScanned(results) => {
                if let Some(db)=self.db.as_mut() {db.record_scans(&results)?;}
                self.publish_rows();
                self.update(|v|v.scan_label=format!("{} online / {} checked",results.iter().filter(|p|p.reachable).count(),results.len()));
            }
            Command::ScanDone => {
                let cancelled = self.finish();
                self.publish_rows();
                let reachable = self.probes.values().filter(|p| p.reachable).count();
                let summary = format!("{reachable} ONLINE / {} CHECKED", self.probes.len());
                self.update(|view| view.scan_label = summary);
                self.status(if cancelled { "SCAN STOPPED" } else { "SCAN COMPLETE" });
                if let Some(db) = self.db.as_mut() {
                    let results: Vec<_> = self.probes.values().cloned().collect();
                    let mut changes=Vec::new();
                    for p in results.iter().filter(|p| self.favorites.contains(&p.url)) {
                        if db.server_history(&p.url)?.first().is_some_and(|(_,up)| *up!=p.reachable) {
                            changes.push(format!("{} {}",p.url,if p.reachable {"online"} else {"offline"}));
                        }
                    }
                    db.record_scans(&results)?;
                    let stale=db.stale_servers()?.len();
                    if !changes.is_empty() || stale>0 {
                        let message=format!("{} · {} repeatedly offline for 7 days",changes.join(", "),stale);
                        self.update(|v| v.scan_label=format!("{} · {message}",v.scan_label));
                    }
                }
            }
            Command::Sample(url) => {
                let client = net::client()?;
                let cancel = self.begin()?;
                let sender = self.sender.clone();
                self.status("DOWNLOADING UP TO APPROXIMATELY 2 MB");
                tokio::spawn(async move {
                    let result = net::download(&client, &url, 2_000_000, &cancel).await;
                    let _ = sender.send(Command::SampleDone(url, result));
                });
            }
            Command::SampleDone(url, result) => {
                if self.finish() {
                    self.status("SAMPLE STOPPED");
                } else {
                    
                    let speed = result?;
                    if speed.bytes < 128 * 1024 {
                        return Err(format!("Only {} bytes received. Use a direct download URL for a speed sample.", speed.bytes).into());
                    }
                    self.status(format!("BDIX SAMPLE • {:.2} MB/S", speed.mbps / 8.0));
                    self.speeds.insert(url, speed);
                    self.publish_rows();
                }
            }
            Command::SpeedDone(results, compare) => {
                if self.finish() {
                    self.status("TEST STOPPED");
                } else if let Some(first) = results.first() {
                    let plan = positive_number(&self.settings.plan);
                    self.update(|view| {
                        view.normal = describe(first, plan);
                        if compare {
                            view.bdix = results.get(1).map(|record| describe(record, None))
                                .unwrap_or_else(|| "No measured BDIX file was available. Sample a reachable direct file and compare again.".into());
                        }
                    });
                    self.status("SPEED TEST FINISHED");
                    let db = self.db.as_mut().ok_or("Results could not be saved: storage unavailable")?;
                    db.record_tests(&results)?;
                    self.publish_history()?;
                }
            }
            Command::Add(input, tv) => {
                let category = if tv { Category::Tv } else { Category::Media };
                let servers = net::parse_import(&input, category)?;
                let count = servers.len();
                let db = self.db.as_mut().ok_or("Database unavailable")?;
                db.add_servers(&servers)?;
                for server in servers {
                    self.merge(server);
                }
                self.publish_rows();
                self.status(format!("{count} SERVER ENTRIES SAVED"));
            }
            Command::Favorite(url, enabled) => {
                self.db()?.favorite(&url, enabled)?;
                if enabled {
                    self.favorites.insert(url);
                } else {
                    self.favorites.remove(&url);
                }
                self.publish_rows();
            }
            Command::Play(url) => self.platform.open_player(&url)?,
            Command::Feedback(sound,haptic) => self.platform.feedback(sound,haptic)?,
            Command::Tools => self.refresh_tools(),
            Command::TransportDays => {
                let rows=self.platform.transport_days()?;
                if rows.is_empty() {return Err("No device totals available. Check Usage Access.".into());}
                let summary=self.db.as_mut().ok_or("Storage unavailable")?.transport_days(&rows)?;
                self.update(|v|v.transport_usage=summary);
            }
            Command::AppUsage(days,from,until) => {
                let (start,end)=self.db()?.usage_window(days,from.trim(),until.trim())?;
                let apps=self.platform.app_traffic(start,end)?;
                self.db.as_mut().ok_or("Storage unavailable")?.cache_app_usage(start,end,&apps)?;
                let period=if days==0 {format!("{from} – {until}")} else {format!("LAST {days} DAY(S)")};
                let count = |traffic: netboost_core::meter::Traffic| {
                    format!("↓ {:.1} MB / ↑ {:.1} MB", traffic.rx as f64 / 1e6, traffic.tx as f64 / 1e6)
                };
                let usage = apps.into_iter()
                    .map(|app| {
                        let name = if app.packages.is_empty() { format!("UID {}", app.uid) }
                            else { app.packages.join(", ") };
                        let mobile = app.mobile.map(count).unwrap_or_else(|| "UNAVAILABLE".into());
                        format!("{name}\nWI-FI {} • MOBILE {mobile}", count(app.wifi))
                    }).collect::<Vec<_>>().join("\n\n");
                self.update(|view| view.app_usage = if usage.is_empty() {
                    "NO TRAFFIC REPORTED FOR THIS PERIOD • CHECK USAGE ACCESS".into()
                } else { format!("{period} · TOP UIDS\n\n{usage}") });
            }
            Command::UsageAccess => self.platform.open_usage_access()?,
            Command::RecentApps => {
                let recent=self.platform.recent_apps()?;
                self.status(format!("{} packages with recent foreground activity",recent.len()));
                self.update(|v|v.recent=Some(recent));
            }
            Command::PublicNetwork => {
                let sender=self.sender.clone();
                self.update(|v|v.diagnostics="Contacting IPinfo…".into());
                tokio::spawn(async move {
                    let text=net::public_network().await.unwrap_or_else(|e|e.to_string());
                    let _=sender.send(Command::DiagnosticDone(text));
                });
            }
            Command::WifiScan => {
                self.update(|view| view.diagnostics = "SCANNING WI-FI…".into());
                let result = self.platform.scan_wifi()?;
                self.update(|view| view.diagnostics = result);
            }
            Command::SharedStorage => self.platform.open_shared_storage()?,
            Command::ClearCache => {
                self.status(self.platform.clear_app_cache()?);
                self.refresh_tools();
            }
            Command::MeterNotification(enabled) => {
                if let Err(error) = self.platform.set_meter_notification(enabled) {
                    self.update(|view| view.notification_state = Some(false));
                    return Err(error);
                }
                self.settings.meter_notification = enabled;
                self.update(|view| view.notification_state = Some(enabled));
                self.db()?.set("settings", &serde_json::to_string(&self.settings)?)?;
                self.status(if enabled { "LIVE METER NOTIFICATION ON" } else { "LIVE METER NOTIFICATION OFF" });
            }
            Command::Schedule(enabled, hours) => {
                let hours = if !enabled { Some(self.settings.schedule_hours) } else { hours.trim().parse::<u32>()
                    .ok().filter(|hours| (1..=168).contains(hours)) }
                    .ok_or("Choose a scheduled-test interval from 1 to 168 hours")?;
                let previous = self.settings.clone();
                let mut settings = previous.clone();
                settings.scheduled_test = enabled;
                settings.schedule_hours = hours;
                self.db()?.set("settings", &serde_json::to_string(&settings)?)?;
                match self.platform.schedule_speed_test(enabled.then_some(hours)) {
                    Ok(background) => {
                        self.platform_schedule = background;
                        self.next_scheduled_test = (enabled && !background)
                            .then(|| Instant::now() + Duration::from_secs(u64::from(hours) * 3600));
                        self.settings = settings;
                        self.update(|v| v.initial_settings=Some(self.settings.clone()));
                        self.status(match (enabled, background) {
                            (true, true) => format!("BACKGROUND TEST APPROXIMATELY EVERY {hours} H"),
                            (true, false) => format!("AUTO TEST EVERY {hours} H WHILE NETBOOST IS OPEN"),
                            _ => "SCHEDULED TESTS OFF".into(),
                        });
                    }
                    Err(error) => {
                        self.db()?.set("settings", &serde_json::to_string(&previous)?)?;
                        self.update(|view| view.initial_settings = Some(previous));
                        return Err(error);
                    }
                }
            }
            Command::AppInfo(package) => self.platform.open_app_info(&package)?,
            Command::ProtectApps(input, protect) => {
                let packages = parse_packages(&input)?;
                let mut whitelist = self.whitelist()?;
                for package in packages {
                    if protect { whitelist.insert(package.to_owned()); }
                    else { whitelist.remove(package); }
                }
                self.db()?.set("protected-apps", &serde_json::to_string(&whitelist)?)?;
                self.status(format!("{} APP PACKAGES PROTECTED", whitelist.len()));
            }
            Command::CleanApp(input) => {
                let whitelist = self.whitelist()?;
                let packages = parse_packages(&input)?;
                let mut results = Vec::new();
                for package in packages {
                    let result = if whitelist.contains(package) {
                        "Protected".into()
                    } else {
                        self.platform.clean_background_app(package).unwrap_or_else(|error| error.to_string())
                    };
                    results.push(format!("{package} • {result}"));
                }
                self.update(|view| view.diagnostics = results.join("\n"));
                self.refresh_tools();
            }
            Command::Trace(host) => {
                let sender = self.sender.clone();
                self.update(|view| view.diagnostics = "TRACING ROUTE…".into());
                tokio::spawn(async move {
                    let result = net::traceroute(&host).await.unwrap_or_else(|error| error.to_string());
                    let _ = sender.send(Command::DiagnosticDone(result));
                });
            }
            Command::Dns(host) => self.diagnose(host, false),
            Command::Tcp(host) => self.diagnose(host, true),
            Command::DiagnosticDone(text) => self.update(|view| view.diagnostics = text),
            Command::Save(mut settings) => {
                settings.scheduled_test = self.settings.scheduled_test;
                settings.schedule_hours = self.settings.schedule_hours;
                settings.meter_notification = self.settings.meter_notification;
                if !settings.alert_percent.trim().is_empty() && !positive_number(&settings.alert_percent).is_some_and(|n|n<=100.) {
                    return Err("Speed alert threshold must be greater than 0 and at most 100 percent".into());
                }
                settings.isp=settings.isp.trim().chars().take(128).collect();
                let endpoints=settings.download.split_whitespace().map(net::endpoint).collect::<Result<Vec<_>>>()?;
                if endpoints.len()>5 {return Err("Enter up to five download URLs".into());}
                settings.download=endpoints.iter().map(|u|u.as_str()).collect::<Vec<_>>().join(" ");
                settings.upload = optional_url(&settings.upload)?;
                for value in [&settings.plan, &settings.limit, &settings.low_ram] {
                    if !value.trim().is_empty() && positive_number(value).is_none() {
                        return Err("ISP speed and data limit must be positive numbers".into());
                    }
                }
                self.db()?.set("settings", &serde_json::to_string(&settings)?)?;
                self.settings = settings;
                self.status("SETTINGS SAVED");
            }
            Command::History(days,mode,network,isp) => {
                self.history_filter=(days,mode,network,isp.trim().to_owned());
                self.publish_history()?;
            }
            Command::Document(kind) => {
                let mut detail=String::new();
                match kind.as_str() {
                    "receipt" => {
                        let (date,r)=self.db()?.history(1)?.into_iter().next().ok_or("Run a speed test first")?;
                        detail=format!("{} UTC\n{}\nDOWN {}\nUP {}\nTCP {}\nJITTER {}",
                            date,r.mode.to_uppercase(),metric(r.down,"Mbps"),metric(r.up,"Mbps"),
                            metric(r.ping,"ms"),metric(r.jitter,"ms"));
                    }
                    "csv"|"json" => self.db()?.export_history(&self.path)?,
                    "import" => {}
                    _ => return Err("Unknown document type".into()),
                }
                if !self.platform.document_action(&kind,&detail)? {
                    if kind=="import" {
                        let path=self.path.join("speed-history.json");
                        if std::fs::metadata(&path)?.len()>8*1024*1024 { return Err("Backup exceeds 8 MiB".into()); }
                        let n=self.db.as_mut().ok_or("Database unavailable")?.import_history(&std::fs::read(path)?)?;
                        self.publish_history()?;
                        self.status(format!("{n} NEW TESTS IMPORTED"));
                    } else if kind=="receipt" {
                        self.status("Receipt image sharing is available on Android");
                    } else { self.status(format!("History saved in {}",self.path.display())); }
                }
            }
            Command::ServerHistory(url) => {
                let rows=self.db()?.server_history(&url)?;
                let history=rows.iter().rev().map(|(_,up)| if *up { "●" } else { "○" }).collect::<String>();
                self.status(if rows.is_empty() {"No scans recorded".into()} else {format!("{history} · oldest to newest · ● online · ○ offline")});
            }
            Command::Offline(confirm) => {
                if self.cancel.is_some() { return Err("Wait for the current scan to finish".into()); }
                let urls:Vec<_>=self.probes.values().filter(|p|!p.reachable && !self.hidden.contains(&p.url) && !self.favorites.contains(&p.url)).map(|p|p.url.clone()).collect();
                if confirm {
                    let mut hidden=self.hidden.clone();
                    hidden.extend(urls.iter().cloned());
                    self.db()?.set("hidden-servers",&serde_json::to_string(&hidden)?)?;
                    self.hidden=hidden;
                    self.publish_rows();
                    self.status(format!("{} offline entries hidden. Restore them in Setup.",urls.len()));
                } else {
                    self.status(format!("{} offline entries can be hidden. Favorites are kept.",urls.len()));
                }
            }
            Command::RestoreHidden => {
                self.db()?.set("hidden-servers","[]")?;
                self.hidden.clear();
                self.publish_rows();
                self.status("Hidden entries restored");
            }
            Command::Export => {
                self.db()?.export_history(&self.path)?;
                self.status(format!("JSON AND CSV EXPORTED TO {}", self.path.display()));
            }
            Command::Report => {
                let plan = positive_number(&self.settings.plan).ok_or("Set your ISP plan in Mbps before creating a report")?;
                let data = self.db()?.monthly_downloads()?;
                report::save_isp_report(&self.path, &data, plan)?;
                self.platform.document_action("pdf","")?;
                self.status(format!("REPORT SAVED TO {}", self.path.join("isp-report.pdf").display()));
            }
            Command::UpdateList(url, key) => {
                let url = optional_url(&url)?;
                let key = key.trim().to_lowercase();
                update::validate_key(&key)?;
                let client = net::client()?;
                let _ = self.begin()?;
                self.status("CHECKING SIGNED UPDATE");
                let sender = self.sender.clone();
                tokio::spawn(async move {
                    let result = update::fetch(&client, &url, &key).await;
                    let _ = sender.send(Command::ListUpdated(url, key, result));
                });
            }
            Command::ListUpdated(url, key, result) => {
                if self.finish() {
                    self.status("UPDATE STOPPED");
                    return Ok(());
                }
                let (body, list) = result?;
                if key == self.feed_key && list.revision <= self.feed_revision {
                    self.status("SIGNED LIST IS CURRENT");
                    return Ok(());
                }
                let custom = self.db()?.custom_servers()?;
                self.db()?.set("signed-list", &serde_json::to_string(&(&url, &key, &body))?)?;
                self.settings.list_url = url.clone();
                self.settings.list_key = key.clone();
                self.servers = list.servers;
                self.feed_revision = list.revision;
                self.feed_key = key;
                self.probes.clear();
                self.speeds.clear();
                for server in custom {
                    self.merge(server);
                }
                self.update(|view| {
                    view.progress = 0.0;
                    view.scan_label = "READY".into();
                });
                self.publish_rows();
                self.status(format!("VERIFIED LIST REVISION {} FROM {}", self.feed_revision, url));
            }
            Command::Stop => {}
        }
        Ok(())
    }

    fn whitelist(&self) -> Result<HashSet<String>> {
        let saved = self.db()?.get("protected-apps")?;
        Ok(saved.as_deref().map(serde_json::from_str).transpose()?.unwrap_or_default())
    }

    fn diagnose(&self, input: String, tcp: bool) {
        let sender = self.sender.clone();
        self.update(|view| view.diagnostics = "CHECKING…".into());
        tokio::spawn(async move {
            let output = if tcp {
                let input = if input.contains("://") { input } else { format!("https://{}", input.trim()) };
                let cancel = AtomicBool::new(false);
                net::tcp_latency(&input, 3, &cancel).await.map(|latency| {
                    format!("TCP MEDIAN {} • FAILED {}/{}", metric(latency.median, "MS"), latency.failed, latency.attempts)
                })
            } else {
                net::compare_dns(&input).await
            };
            let _ = sender.send(Command::DiagnosticDone(output.unwrap_or_else(|error| error.to_string())));
        });
    }
}

fn optional_url(text: &str) -> Result<String> {
    if text.trim().is_empty() { Ok(String::new()) } else { Ok(net::endpoint(text)?.to_string()) }
}

fn positive_number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|value| value.is_finite() && *value > 0.0)
}

fn metric(value: Option<f64>, unit: &str) -> String {
    value.map(|value| format!("{value:.1} {unit}")).unwrap_or_else(|| "UNAVAILABLE".into())
}

fn describe(result: &SpeedRecord, plan: Option<f64>) -> String {
    let mut lines = vec![
        format!("DOWNLOAD  ...  {}", metric(result.down, "MBPS")),
        format!("UPLOAD  .....  {}", metric(result.up, "MBPS")),
        format!("TCP PING  ...  {}", metric(result.ping, "MS")),
        format!("TCP JITTER  .  {}", metric(result.jitter, "MS")),
        format!("LOADED TCP  .  {}", metric(result.loaded_ping, "MS")),
        if result.attempts > 0 { format!("TCP FAILURES   {}/{}", result.failed, result.attempts) }
        else { "TCP FAILURES   UNAVAILABLE".into() },
    ];
    if let Some(ratio) = plan.zip(result.down).map(|(plan, down)| down / plan * 100.0) {
        lines.push(format!("ISP PLAN  ...  {ratio:.0}% OF SET SPEED"));
    }
    if !result.note.is_empty() {
        lines.push(result.note.clone());
    }
    lines.join("\n")
}


pub(crate) async fn measure_normal(client: &net::HttpClient, settings: &Settings, cancel: &AtomicBool) -> SpeedRecord {
    let default_url=format!("{}__down?bytes=2100000",net::CLOUD);
    let candidates: Vec<_>=settings.download.split_whitespace().take(5).collect();
    let mut download=candidates.first().copied().unwrap_or(default_url.as_str());
    if candidates.len()>1 {
        let mut lowest=f64::INFINITY;
        for candidate in candidates {
            if cancel.load(Ordering::Relaxed) {break;}
            if let Ok(latency)=net::tcp_latency(candidate,2,cancel).await {
                if let Some(ms)=latency.median.filter(|ms|*ms<lowest) { lowest=ms; download=candidate; }
            }
        }
    }
    let upload = if !settings.upload.is_empty() { Some(settings.upload.as_str()) }
        else if settings.download.trim().is_empty() {Some("https://speed.cloudflare.com/__up")} else {None};
    let mut r=net::measure_with_token(client, "normal", download, upload, cancel,Some(settings.cloud_token.trim())).await;
    r.isp=settings.isp.clone();
    if let (Some(down),Some(plan),Some(pct))=(r.down,positive_number(&settings.plan),positive_number(&settings.alert_percent)) {
        if down < plan*pct/100. {
            if !r.note.is_empty() { r.note.push_str(" | "); }
            r.note.push_str(&format!("Speed drop: {down:.1} Mbps is below {pct:.0}% of your {plan:.1} Mbps plan"));
        }
    }
    r
}


fn parse_packages(input: &str) -> Result<std::collections::BTreeSet<&str>> {
    let packages: std::collections::BTreeSet<_> = input
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|package| !package.is_empty())
        .collect();
    if packages.is_empty() || packages.len() > 20 || packages.iter().any(|package| {
        package.len() > 255 || !package.contains('.') || package.split('.').any(|segment| {
            segment.is_empty() || !segment.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
        })
    }) {
        return Err("Enter up to 20 Android package names, separated by spaces or commas".into());
    }
    Ok(packages)
}
