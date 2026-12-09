# NETBOOST — Full Build Prompt (A to Z)

Paste this whole file to the AI coding tool. Attach `bdix_servers.json` (and the source zip, if you have it).

---

## 0. Your role

You are a senior Rust + Android engineer. Continue building **NetBoost**, a Rust-only Android system-utility app (UI in Rust too), with a **1970s white typewriter** look. Work package by package (A to P below). After each package: build, run tests, and report what you verified and what you could not verify. **Never fake data or results** — if something cannot work on a platform, show an honest message in the UI.

## 1. Product

One app, four jobs:

1. **Internet speed meter + history**: live ↓/↑ speed (also in a notification), daily/weekly/monthly data usage, per-app usage.
2. **Speed test (Ookla-style) + BDIX**: ping, jitter, packet loss, download, upload, loaded latency; one tap compares **BDIX (local) vs International**.
3. **BDIX FTP/Media/Live-TV server checker**: scans a bundled list of 414 servers, shows online/offline, latency, ranking, real download speed per server.
4. **Phone tools**: RAM/CPU info and cleaner, app killer, storage/junk, battery, device info, network diagnostics.

Target users: Bangladesh (ISP names, BDIX, Bangla language), from very old to the newest Android phones.

## 2. Hard platform facts (design around them, tell the user honestly)

- **Android only** for tools. iOS cannot kill other apps or clean RAM; an iOS build, if ever done, gets only speed test, meter and BDIX checker.
- Android 8+ apps **cannot see other apps' processes/CPU**. `/proc/<pid>` of other apps is hidden; `/proc/net/dev` and `/proc/stat` are restricted from Android 10/8. Use platform APIs (TrafficStats, NetworkStatsManager, UsageStatsManager, ActivityManager, BatteryManager) through JNI, with `/proc` as a fallback on old devices.
- A normal app **cannot force-stop other apps**. `ActivityManager.killBackgroundProcesses` only stops cached background processes, which the system may restart. The "App Killer" must open the system **App info → Force stop** screen. The "RAM Cleaner" must show an honest before/after number (often small) and say so.
- Wi-Fi SSID and scan results need location permission. Per-app usage needs the Usage Access special permission.
- Google Play restricts "RAM booster/cleaner" apps. Release first as APK (GitHub/F-Droid), Play later.
- **Verify the minimum Android version Slint supports** before promising Android 5 (API 21). If Slint needs a higher minSdk, tell the user and offer the trade-off (higher minSdk, or a different UI toolkit such as egui/Dioxus).

## 3. Tech stack

| Area | Choice |
|---|---|
| UI | **Slint** (Rust). Android via the `android-activity` backend; desktop via `winit` for development |
| Async / net | `tokio`, `reqwest` (rustls, no OpenSSL), `hickory-resolver` for DNS |
| DB | `rusqlite` (bundled) with versioned migrations (`PRAGMA user_version`) |
| Android glue | `jni`, `ndk`, `android-activity`; build with `cargo-apk2` or `xbuild` (choose one, document it) |
| Serialization | `serde`, `serde_json` |
| Reports | a pure-Rust PDF crate (e.g. `printpdf`) |

## 4. Repository (already exists)

```
netboost/
  Cargo.toml                      workspace
  assets/bdix_servers.json        414 servers (see section 6)
  crates/core/                    platform-independent logic
    src/bdix.rs                   list parse, async TCP+HTTP probe, scope tag, scan(), sort
    src/speedtest.rs              tcp_ping stats, multi-stream download/upload
    src/netmeter.rs               /proc/net/dev parse, smoothed Meter, fmt_rate
    src/sysinfo.rs                memory, cpu times/usage/freq/temp, storage, battery
    src/procs.rs                  top processes by RSS from /proc
    src/db.rs                     SQLite: speed_tests, bdix_scans, data_usage, favorites, settings
    src/platform.rs               trait Platform { name, clean_ram } + Desktop stub
  crates/cli/                     `netboost bdix|speed|meter|sys`
  crates/app/                     Slint UI
    ui/main.slint                 Theme, KeyCap, Stamp, Leader, Dial, LedgerRow, Meter, PaperCard, 5 pages
    ui/fonts/                     Liberation Mono (placeholder font)
    src/lib.rs                    bindings: bind_all, open_db, refresh timer, scan, speed test, tools
    src/bin/shot.rs               headless PNG renderer for design review
    src/main.rs                   window entry (feature `desktop`)
```

Commands: `cargo test` (all), `cargo run -p netboost-cli -- bdix --online-only`, `cargo run -p netboost-app --bin shot -- out.png` (headless screenshots), `cargo run -p netboost-app --features desktop --bin netboost-app` (real window, needs system GUI libs).

## 5. Current status — be precise

**Done and covered by unit tests (25 tests, all passing):** BDIX list parsing and probe (TCP connect, HTTP status, TTFB, private-IP tag, concurrency limit), ping/jitter/loss math, download against a local server, net-meter parsing/smoothing/reset handling, meminfo (incl. old kernels without `MemAvailable`), CPU usage math, process list parsing, SQLite history/summary/dead-server detection/usage accumulation/favorites/settings/migrations, chart path generation.

**Written and rendered in headless screenshots, but NOT run as a live window:** all 5 pages (Home, Speed, BDIX, Tools, Settings), bottom-key navigation, filter keys, Lite mode toggle, refresh-interval keys.

**Written but never executed end-to-end (verify these first):**
- Dial tap → live BDIX scan → progress/rows update (`bind`), including thread/event-loop handoff.
- Speed test button (`bind_speed`) against the real internet.
- `open_db`: restoring settings/history and saving results to SQLite from the UI.
- CLEAN RAM button (desktop stub returns "ANDROID ONLY").

**Known weaknesses to fix:**
- HTTPS BDIX servers are only TCP-checked; no TLS/status probe.
- Upload bytes are counted when handed to the socket, which overstates speed slightly.
- Whole 414-row list is built at once; needs virtualization for low-end phones.
- Placeholder font; the planned typewriter fonts are not bundled yet.
- `probe_sample()` in `bdix.rs` is fake data used **only** for screenshots. Never ship it into a user-visible path.
- A scan run from a sandbox/proxy can show false "online" results; BDIX results are only meaningful from a real ISP connection.

## 6. BDIX data file (attached: `bdix_servers.json`)

```json
{ "version": 1, "servers": [ { "title": "…", "url": "http://…", "cat": "M" } ] }
```
- `cat`: `"M"` = Media/FTP (340 entries), `"T"` = Live TV (74 entries). 414 total, taken from the user's original `index.html` BDIX checker.
- Many URLs use private IPs (`10.x`, `172.16–31.x`, `192.168.x`); these only work inside one ISP's network. Tag them "works on one ISP only" in the UI (already modeled as `Scope::PrivateIp`).
- The app only checks **reachability and speed**; it does not host or index content. Keep the list **remotely updatable** (package I) so a bad or copyright-problematic entry can be removed without an app update.

## 7. Design system: 70s typewriter, white keyboard

Colors: casing `#E9E5D8`, casing-shade `#D6D1C0`, keycap `#F8F6EE`, keycap-edge `#CFCABA`, chrome `#B9BDC2`, ink `#1E1E1E`, ink-soft `#5B574C`, ribbon-red `#B3362C`, ribbon-blue `#2F5D8A`, paper `#FBF8EC`, paper-line `#E1DBC4`.

Rules: all labels UPPERCASE with letter-spacing, monospace numerals; round keycap buttons with chrome ring that sink 3 px when pressed; paper cards with ruled lines; online/offline as rubber stamps (`ONLINE` blue, `OFFLINE` red); top-3 as `1ST 2ND 3RD`; dotted-leader stat lines (`PING ........ 18 MS`); platen-knob dial for progress; graph-paper charts. **Lite mode** (Settings) removes the 3D key edge and all animation for weak phones.

Replace Liberation Mono with **Courier Prime** (numbers) and **Special Elite** (titles), both SIL OFL, bundled offline; **Noto Sans Bengali** for Bangla.

## 8. Work packages (do in this order)

### A. Verify what exists (first, before new features)
Run `cargo test`; run the desktop window; tap each key; run a real BDIX scan and a real speed test on a real connection; fix whatever breaks. Report each item as verified / failed / fixed.

### B. Android build pipeline
Get the existing UI running on a real Android device and an emulator (minSdk per section 2). Manifest: `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `usesCleartextTraffic="true"` (BDIX servers are plain HTTP). Pass the app-data directory to `open_db`. Add CI that produces a debug APK. Document the exact commands.

### C. Android platform layer (JNI) behind `trait Platform`
Extend the trait (keep Desktop stub for tests): `total_traffic()` (TrafficStats), `network_type()` (Wi-Fi/mobile, operator), `wifi_info()`, `battery()`, `kill_background()`, `open_force_stop(package)`, `running_apps()` (UsageStats, with permission), `request_permission(kind)`, `notify(...)`, `open_in_player(url)` (VLC/MX Player intent), `app_data_dir()`. Every function returns `Result` with a human-readable error; the UI shows that error instead of pretending.

### D. Net meter service + notification
Foreground service with a persistent notification `↓ 1.2 MB/s  ↑ 200 KB/s` (Android 13+: ask `POST_NOTIFICATIONS`). Use `Meter` smoothing. Source: TrafficStats on Android 10+, `/proc/net/dev` fallback on old devices. Survive screen-off; a setting turns it off. Write daily totals to `data_usage` split Wi-Fi vs mobile; day/week/month views; data-limit warning.

### E. Per-app data usage
`NetworkStatsManager` (Usage Access permission, with a guided permission screen). New table `app_usage(date, package, network_type, rx, tx)` via a new migration. Ranked list with app labels.

### F. Speed test, full
- Server choice: auto-pick lowest latency from a list; allow custom server; keep Cloudflare as default.
- Download/upload with ramp-up discarded; fix upload accounting (count acknowledged bytes or use a server that reports received size).
- **Loaded latency (bufferbloat)**: ping while download/upload runs.
- **Mode "Normal" vs "BDIX"**: one tap runs both and shows the two results side by side; saves two rows (`mode` normal/bdix). BDIX mode uses the fastest online BDIX server from the last scan.
- Result card: typed "telegram/receipt" style image (`STOP. DOWN 42 MBPS. STOP.`) to share.
- History page: list + chart + filters (Wi-Fi/mobile, mode, ISP) + averages/best/worst (use `down_summary`) + CSV export.

### G. BDIX checker, full (port of the user's original web checker)
- Load the bundled list; **remote update** from a JSON URL (version field, signature/size sanity checks, fall back to bundled on failure).
- Probe upgrade: HTTPS servers via `rustls` (TLS handshake + status), keep TCP+HTTP for plain servers; retry once; 64 parallel, 3 s timeout (configurable).
- **Real speed per server**: download the first 2–5 MB, show MB/s; rank by speed, not only ping.
- Filters: all/online/offline, Media/Live TV, search box, "this ISP only" tag for private IPs.
- **Add one server, bulk import (paste text), remove offline**; persist custom servers in the DB (new `bdix_servers` table with `is_custom`, `added_ts`).
- **Favorites** (table exists) with a star key and a Favorites filter; alert when a favorite goes down/up.
- Auto-suggest removing servers dead for 7 days (`dead_servers`).
- Live TV entries: "PLAY" opens VLC/MX Player via intent.
- **Virtualize the list** so 414+ rows scroll smoothly on a 1 GB phone.
- Scan history per server with a small trend graph.

### H. RAM cleaner and app killer
- Live RAM graph; Clean key calls `killBackgroundProcesses` for non-whitelisted cached apps, then shows **real before/after available RAM** and the count stopped. If the gain is ~0, say so.
- App Killer: list of running/recent apps with RAM and battery impact where the OS allows, multi-select, "FORCE STOP" opens each app's system settings page; whitelist table (`whitelist(package)`); heavy-app highlight; auto-start detection where possible. Clear on-screen notes about Android limits.
- Low-RAM alert with a threshold setting.

### I. CPU, battery, device info
Per-core usage + frequency + temperature (thermal zones) with graceful "not available" on devices that block it; battery level/temperature/health/charging via BatteryManager; device info page (model, Android/API level, ABI, SoC, RAM, storage, screen size/density/refresh rate, sensors list).

### J. Storage and junk cleaner
Storage analyzer (largest files/folders in allowed scopes), app cache sizes, APK leftovers, empty folders, temp files. Use scoped storage correctly; request `MANAGE_EXTERNAL_STORAGE` only if the user opts in, and explain why. Always show what will be deleted and ask first.

### K. Diagnostics
Ping (TCP-connect fallback when ICMP is not allowed), traceroute (TTL probes, with a clear note when blocked), DNS lookup and **DNS speed compare** (Google 8.8.8.8, Cloudflare 1.1.1.1, ISP DNS) with a recommendation, port checker, public IP/ISP/ASN info (detect common BD ISPs), Wi-Fi analyzer (signal dBm, channel congestion, link speed), mobile network info (2G/3G/4G/5G, signal, operator: GP, Robi, Banglalink, Teletalk).

### L. Smart features
Scheduled auto speed tests (WorkManager equivalent via JNI or own service, battery-friendly), speed-drop alert, peak vs off-peak analysis, best-time-to-download from history, **ISP plan checker** (user sets package, e.g. 20 Mbps; app shows % delivered), **ISP complaint PDF report** (monthly average vs promised, with a chart).

### M. Settings
Theme/Lite mode (exists), refresh interval (exists), units (KB/s ↔ Mbps), data limit, ISP package, notification on/off, sound/haptic "clack" on/off, language, backup/export (CSV/JSON of history) and import, About/licenses.

### N. Language and fonts
Bangla + English for **every** string (a single string table; no hard-coded labels in `.slint`). Bundle Noto Sans Bengali and verify conjunct shaping renders correctly in Slint on Android. Typewriter feel stays for Latin text; Bangla uses the Bengali font.

### O. Quality, performance, compatibility
- Unit tests for every new pure function; integration tests for DB migrations (upgrade from each older version keeps data).
- Test matrix: Android 5/6, 8, 10, 12, 13+, 14, 16 (emulators plus at least one real low-end phone, 1–2 GB RAM). Record cold-start time, idle RAM, battery drain of the meter service; set budgets (APK under ~15 MB, idle under ~80 MB, no jank when scrolling 414 rows).
- Never block the UI thread; all network/disk work off-thread with cancellation.
- Permissions requested only when a feature is first used, with a plain explanation first.

### P. Release and legal
Release APK signed, with a changelog and a GitHub release; F-Droid metadata; later a Play Store build that removes or reshapes anything the Play policy rejects (RAM booster claims). Privacy policy (no tracking, data stays on device). BDIX list disclaimer: the app only tests reachability, content belongs to server owners, remote list lets entries be removed quickly. Fonts and crates: include license notices.

## 9. Definition of done (per package)

1. Builds for desktop and Android.
2. New logic has unit tests; `cargo test` is green.
3. Screens checked in headless screenshots and on a device.
4. A short report: **verified / not verified / known limits**. Anything not verified on a real device must be labeled as such.
5. No fake numbers in any user-visible path.

## 10. First message back to the user

Before writing code, reply with: (1) what Slint's real minimum Android version is and what that means for "old phones", (2) the build tool you chose (`cargo-apk2` or `xbuild`) and why, (3) any package above you think should be reordered or dropped, and why.
