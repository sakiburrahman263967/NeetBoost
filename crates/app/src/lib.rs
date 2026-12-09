#[cfg(target_os = "android")]
mod android;
mod worker;

use netboost_core::{platform::{self, Platform}, Result};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::{atomic::AtomicBool, Arc}, time::Duration};
use worker::{Command, Row, Settings};

slint::include_modules!();

pub fn run_desktop() -> Result<()> {
    run(Arc::new(platform::Desktop), platform::default_data_dir()?, Arc::new(AtomicBool::new(true)))
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    let result = (|| -> Result<()> {
        let directory = app.internal_data_path().ok_or("Android app data directory unavailable")?;
        let platform = android::Android::new(&app)?;
        use slint::android::android_activity::{MainEvent, PollEvent};
        use std::sync::atomic::Ordering;

        let active = Arc::new(AtomicBool::new(false));
        let lifecycle = Arc::clone(&active);
        slint::android::init_with_event_listener(app, move |event| match event {
            PollEvent::Main(MainEvent::Resume { .. }) => lifecycle.store(true, Ordering::Relaxed),
            PollEvent::Main(MainEvent::Pause | MainEvent::Stop | MainEvent::Destroy) => {
                lifecycle.store(false, Ordering::Relaxed);
            }
            _ => {}
        })?;
        run(Arc::new(platform), directory, active)
    })();
    if let Err(error) = result {
        eprintln!("NetBoost: {error}");
    }
}

#[derive(Default)]
struct ListState {
    rows: Vec<Row>,
    revision: Option<u64>,
    query: String,
    filter: i32,
}

impl ListState {
    fn update_model(&self, ui: &MainWindow) {
        let rows: Vec<_> = self.rows.iter().filter(|row| {
            let scope_matches = match self.filter {
                1 => row.state == 1,
                2 => row.state == 2,
                3 => !row.tv,
                4 => row.tv,
                5 => row.star,
                _ => true,
            };
            scope_matches && (self.query.is_empty()
                || row.title.to_lowercase().contains(self.query.as_str())
                || row.url.to_lowercase().contains(self.query.as_str()))
        }).map(|row| ServerRow {
            title: row.title.as_str().into(),
            url: row.url.as_str().into(),
            note: row.detail.as_str().into(),
            state: row.state,
            favorite: row.star,
        }).collect();
        ui.set_servers(ModelRc::new(VecModel::from(rows)));
        self.select(ui, &ui.get_selected_url());
    }

    fn select(&self, ui: &MainWindow, url: &str) {
        if let Some(row) = self.rows.iter().find(|row| row.url == url) {
            ui.set_selected_url(row.url.as_str().into());
            ui.set_selected_name(format!("{} • {}", row.title, row.detail).into());
            ui.set_selected_favorite(row.star);
            ui.set_selected_tv(row.tv);
        } else {
            ui.set_selected_url("".into());
            ui.set_selected_name("".into());
            ui.set_selected_favorite(false);
            ui.set_selected_tv(false);
        }
    }
}

fn run(platform: Arc<dyn Platform>, path: PathBuf, active: Arc<AtomicBool>) -> Result<()> {
    let ui = MainWindow::new()?;
    let (sender, state) = worker::start(platform, path, active);
    let list = Rc::new(RefCell::new(ListState::default()));

    macro_rules! forward {
        ($callback:ident, |$($field:ident),*| $command:expr) => {{
            let sender = sender.clone();
            ui.$callback(move |$($field),*| { let _ = sender.send($command); });
        }};
    }
    forward!(on_history_filter, |days, mode, network, isp| Command::History(days as u32,mode.to_string(),network.to_string(),isp.to_string()));
    forward!(on_document, |kind| Command::Document(kind.to_string()));
    forward!(on_server_history, |url| Command::ServerHistory(url.to_string()));
    forward!(on_offline, |confirm| Command::Offline(confirm));
    let effects=sender.clone();
    let weak=ui.as_weak();
    ui.global::<KeyEffects>().on_activated(move || {
        if let Some(window)=weak.upgrade() {let _=effects.send(Command::Feedback(window.get_sound(),window.get_haptic()));}
    });
    forward!(on_speed, |compare| Command::Speed(compare));
    forward!(on_add_server, |input, tv| Command::Add(input.to_string(), tv));
    forward!(on_dns, |host| Command::Dns(host.to_string()));
    forward!(on_tcp, |host| Command::Tcp(host.to_string()));
    forward!(on_app_info, |package| Command::AppInfo(package.to_string()));
    forward!(on_trace, |host| Command::Trace(host.to_string()));
    forward!(on_protect_apps, |packages, enabled| Command::ProtectApps(packages.to_string(), enabled));
    forward!(on_clean_app, |package| Command::CleanApp(package.to_string()));
    forward!(on_update_list, |url, key| Command::UpdateList(url.to_string(), key.to_string()));

    macro_rules! key {
        ($callback:ident, $command:expr) => {{
            let sender = sender.clone();
            ui.$callback(move || { let _ = sender.send($command); });
        }};
    }
    key!(on_restore_hidden,Command::RestoreHidden);
    key!(on_scan, Command::Scan);
    key!(on_cancel, Command::Cancel);
    key!(on_refresh_tools, Command::Tools);
    forward!(on_refresh_app_usage, |days| Command::AppUsage(days as u32,String::new(),String::new()));
    forward!(on_date_usage, |start,end| Command::AppUsage(0,start.to_string(),end.to_string()));
    key!(on_transport_days,Command::TransportDays);
    key!(on_usage_access, Command::UsageAccess);
    key!(on_clear_cache, Command::ClearCache);
    key!(on_shared_storage, Command::SharedStorage);
    key!(on_recent_apps,Command::RecentApps);
    key!(on_public_network,Command::PublicNetwork);
    let pick=ui.as_weak();
    ui.on_pick_app(move |package| {
        if let Some(ui)=pick.upgrade() {
            let input=ui.get_packages();
            let mut names:Vec<_>=input.split(|c:char|c==',' || c.is_whitespace()).filter(|s|!s.is_empty()).collect();
            if names.contains(&package.as_str()) {names.retain(|n| *n!=package.as_str());}
            else if names.len()<20 {names.push(package.as_str());}
            ui.set_packages(names.join(", ").into());
        }
    });
    key!(on_wifi_scan, Command::WifiScan);
    let notification_sender = sender.clone();
    ui.on_meter_notification_changed(move |enabled| {
        let _ = notification_sender.send(Command::MeterNotification(enabled));
    });
    let schedule_sender = sender.clone();
    let ui_weak = ui.as_weak();
    ui.on_schedule_changed(move |enabled| {
        if let Some(ui) = ui_weak.upgrade() {
            let _ = schedule_sender.send(Command::Schedule(enabled, ui.get_schedule_hours().to_string()));
        }
    });
    key!(on_export_history, Command::Export);
    key!(on_export_report, Command::Report);

    let ui_weak = ui.as_weak();
    let handle = Rc::clone(&list);
    ui.on_filter(move |query, filter| {
        if let Some(ui) = ui_weak.upgrade() {
            let mut state = handle.borrow_mut();
            state.query = query.trim().to_lowercase();
            state.filter = filter;
            state.update_model(&ui);
        }
    });

    let ui_weak = ui.as_weak();
    let handle = Rc::clone(&list);
    ui.on_select_server(move |url| {
        if let Some(ui) = ui_weak.upgrade() {
            handle.borrow().select(&ui, url.as_str());
        }
    });

    let ui_weak = ui.as_weak();
    let actions = sender.clone();
    ui.on_favorite_server(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let url = ui.get_selected_url().to_string();
            let _ = actions.send(Command::Favorite(url, !ui.get_selected_favorite()));
        }
    });

    let ui_weak = ui.as_weak();
    let actions = sender.clone();
    ui.on_sample_server(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let _ = actions.send(Command::Sample(ui.get_selected_url().to_string()));
        }
    });

    let ui_weak = ui.as_weak();
    let actions = sender.clone();
    ui.on_play_server(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let _ = actions.send(Command::Play(ui.get_selected_url().to_string()));
        }
    });

    let ui_weak = ui.as_weak();
    let actions = sender.clone();
    ui.on_save(move || {
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<KeyEffects>().set_sound(ui.get_sound());
            ui.global::<KeyEffects>().set_haptic(ui.get_haptic());
            select_language(ui.get_bangla());
            let settings = Settings {
                lite: ui.get_lite(),
                sound: ui.get_sound(),
                haptic: ui.get_haptic(),
                low_ram: ui.get_low_ram().to_string(),
                bangla: ui.get_bangla(),
                mbps: ui.get_mbps(),
                interval: ui.get_interval(),
                download: ui.get_custom_download().to_string(),
                cloud_token: ui.get_cloud_token().to_string(),
                upload: ui.get_custom_upload().to_string(),
                plan: ui.get_isp_plan().to_string(),
                isp: ui.get_isp_name().to_string(),
                alert_percent: ui.get_alert_percent().to_string(),
                limit: ui.get_data_limit().to_string(),
                list_url: ui.get_list_url().to_string(),
                list_key: ui.get_list_key().to_string(),
                meter_notification: ui.get_meter_notification(),
                scheduled_test: ui.get_scheduled_test(),
                schedule_hours: ui.get_schedule_hours().parse().unwrap_or(6),
            };
            let _ = actions.send(Command::Save(settings));
        }
    });

    let ui_weak = ui.as_weak();
    let timer = Timer::default();
    let displayed_ram=RefCell::new(Vec::new());
    let displayed_trend = RefCell::new(Vec::new());
    timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
        let Some(ui) = ui_weak.upgrade() else { return };
        let mut list = list.borrow_mut();
        let refresh = {
            let Ok(mut view) = state.try_lock() else { return };
            if let Some(settings) = view.initial_settings.take() {
                ui.set_lite(settings.lite);
                ui.global::<KeyEffects>().set_sound(settings.sound);
                ui.global::<KeyEffects>().set_haptic(settings.haptic);
                ui.set_sound(settings.sound);
                ui.set_haptic(settings.haptic);
                ui.set_low_ram(settings.low_ram.into());
                ui.set_bangla(settings.bangla);
                select_language(settings.bangla);
                ui.set_mbps(settings.mbps);
                ui.set_interval(settings.interval);
                ui.set_custom_download(settings.download.into());
                ui.set_custom_upload(settings.upload.into());
                ui.set_isp_plan(settings.plan.into());
                ui.set_isp_name(settings.isp.into());
                ui.set_alert_percent(settings.alert_percent.into());
                ui.set_data_limit(settings.limit.into());
                ui.set_list_url(settings.list_url.into());
                ui.set_list_key(settings.list_key.into());
                ui.set_meter_notification(settings.meter_notification);
                ui.set_scheduled_test(settings.scheduled_test);
                ui.set_schedule_hours(settings.schedule_hours.to_string().into());
            }
            if let Some((rx, tx)) = view.rates {
                let (factor, unit) = if ui.get_mbps() { (8.0 / 1_000_000.0, "Mbps") } else { (1.0 / 1000.0, "KB/s") };
                ui.set_meter_down(format!("↓ {:.1} {unit}", rx * factor).into());
                ui.set_meter_up(format!("↑ {:.1} {unit}", tx * factor).into());
            } else {
                ui.set_meter_down("↓ —".into());
                ui.set_meter_up("↑ —".into());
            }
            macro_rules! present {
                ($method:ident, $field:ident) => {
                    if !view.$field.is_empty() {
                        ui.$method(view.$field.as_str().into());
                    }
                };
            }
            present!(set_status, status);
            present!(set_scan_label, scan_label);
            present!(set_meter_note, meter_note);
            present!(set_usage, usage);
            present!(set_transport_usage, transport_usage);
            present!(set_normal, normal);
            present!(set_bdix, bdix);
            present!(set_history, history);
            if *displayed_trend.borrow() != view.trend {
                displayed_trend.replace(view.trend.clone());
                ui.set_trend(ModelRc::new(VecModel::from(view.trend.clone())));
            }
            present!(set_tools, tools);
            present!(set_ram_label, ram_label);
            present!(set_cpu, cpu);
            if *displayed_ram.borrow()!=view.ram {
                displayed_ram.replace(view.ram.clone());
                ui.set_ram(ModelRc::new(VecModel::from(view.ram.clone())));
            }
            present!(set_diagnosis, diagnostics);
            present!(set_app_usage, app_usage);
            if let Some(names)=view.recent.take() {
                ui.set_recent(ModelRc::new(VecModel::from(names.into_iter().map(slint::SharedString::from).collect::<Vec<_>>())));
            }
            if let Some(enabled) = view.notification_state.take() {
                ui.set_meter_notification(enabled);
            }
            ui.set_progress(view.progress);
            ui.set_busy(view.busy);
            if list.revision != Some(view.revision) {
                list.revision = Some(view.revision);
                list.rows = view.rows.clone();
                true
            } else {
                false
            }
        };
        if refresh {
            list.update_model(&ui);
        }
    });

    let result = ui.run();
    let _ = sender.send(Command::Stop);
    result?;
    Ok(())
}

fn select_language(bangla: bool) {
    let language = if bangla { "bn" } else { "en" };
    if let Err(error) = slint::select_bundled_translation(language) {
        eprintln!("NetBoost translations: {error}");
    }
}
