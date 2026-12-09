# NetBoost

[![NetBoost builds](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml/badge.svg)](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml)
[![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange)](https://www.rust-lang.org/)
[![Android](https://img.shields.io/badge/Android-API%2026%2B-green)](https://developer.android.com/)
[![Slint](https://img.shields.io/badge/Slint-1.19.1-blue)](https://slint.dev/)
[![Platform](https://img.shields.io/badge/Platform-Android%20%7C%20Linux-lightgrey)]()

NetBoost is a Rust workspace for an Android network and device utility. It brings a live net meter, speed test, BDIX server checker, device tools and diagnostics into one app, with a Slint interface in the paper, ribbon and keycap colours of a white 1970s typewriter. Bangla and English are supported.

> **Status:** source v0.1.0. This source drop does not contain an APK. Build, tests, UI rendering and device behaviour are still unverified — see [STATUS.md](STATUS.md).

## Highlights

- **Live net meter** — device-wide RX/TX, today / 7-day / 30-day totals, daily limit warning, live notification.
- **Speed test** — Cloudflare download by default, custom endpoints, byte-confirmed upload, TCP median, jitter, loaded probe, history in SQLite with CSV/JSON export.
- **BDIX checker** — 414 bundled servers, concurrent HTTP/TLS scan, per-server sample, ranking, search/filter, favourites, custom servers, signed list updates.
- **Tools** — device readings, Wi-Fi scan, DNS timing, TCP checks, traceroute, per-app usage (Usage Access), app control, storage and folder picker.
- **Setup** — Lite mode, language, units, custom endpoints, ISP plan, signed BDIX feeds, scheduled tests, PDF export.
- **Desktop + Android** — same Rust core on Linux desktop and Android (API 26+, target API 36), with a small Java service wrapper for the Android foreground service.

## Project structure

```text
.
├── Cargo.toml                  # Rust workspace (core, app, cli)
├── crates/
│   ├── core/                   # meter, network, BDIX, DB, report, update
│   ├── app/                    # Slint UI, Android JNI + Java, Bangla translations
│   └── cli/                    # netboost-cli (list / sys / dns ...)
├── assets/
│   └── bdix_servers.json       # 414 bundled BDIX entries
├── fastlane/metadata/android/  # Play Store listing (en-US + bn-BD)
├── scripts/                    # desktop capture, Android check, measurement server
├── .github/workflows/build.yml
└── STATUS.md                   # implementation + verification status
```

## Build and run

Use Rust 1.95 or newer. Slint 1.19.1 is pinned.

```sh
cargo test --workspace --features netboost-app/desktop
cargo run -p netboost-app --features desktop
cargo run -p netboost-cli -- list
cargo run -p netboost-cli -- sys
cargo run -p netboost-cli -- dns example.com
```

Desktop live counters and some device fields use Linux procfs and sysfs. Other desktop platforms can run the network tests and BDIX screens and will show unavailable system measurements where applicable.

### Android debug APK

Use JDK 17 and the Android command-line tools. Configure `ANDROID_HOME` to your SDK directory and add its `platform-tools` to your PATH. This project targets Android 8.0 and later (API 26 minimum) with target API 36. The Android backend uses Skia, and the build uses NDK r30.

```sh
sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;30.0.16248370"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/30.0.16248370"
rustup target add aarch64-linux-android
cargo install --locked cargo-apk2 --version 1.5.0
cargo apk2 build --manifest-path crates/app/Cargo.toml --target aarch64-linux-android --lib
```

For a USB-connected phone with USB debugging enabled, use `cargo apk2 run` with the same flags to build, install and launch. Use `x86_64-linux-android` for a compatible emulator, or `armv7-linux-androideabi` for 32-bit ARM, after installing the corresponding Rust target. These ABI builds are configured in `.github/workflows/build.yml`. Confirm the selected emulator or phone with `adb devices` before deploying.

GitHub Actions builds the desktop app and debug APKs for `aarch64`, `armv7` and `x86_64` Android, and runs the x86_64 APK on emulators for API 26, 29, 31, 33, 34 and 36.

## How to use

- **Home** shows live device-wide RX/TX and the usage sampled while NetBoost was active. It shows totals for today, seven days and thirty days. The meter restarts its baseline after a pause or counter reset. The data limit is a daily on-screen warning.
- **Speed** tests a Cloudflare download endpoint by default. Setup accepts a custom HTTP(S) download endpoint and a byte-confirming upload endpoint. The upload endpoint must accept an octet-stream POST and return `{"bytes_received": 2000000}` after reading the full test body. Results include TCP median, adjacent-sample jitter, connection failures and a loaded TCP estimate when a probe completes during the transfer. TCP failures are not ICMP packet loss. Result history is stored in SQLite and can be exported as CSV and JSON in the app data directory.
- **BDIX** scans with concurrent HTTP/TLS requests. An HTTP response establishes reachability even if it is an error or redirect. Use BDIX on the intended ISP connection. Tap a server and **Sample** to measure a bounded download; servers serving only a short HTML page often need a direct file URL. The fastest sampled server that was reachable in the current scan is used for the international comparison. The checker also supports search, category and status filters, favorites, custom servers and Android media intents.
- **Tools** shows device readings, Wi-Fi scan results, DNS timing, TCP checks and system traceroute where supported. Enable Android Usage Access to see the last 24 hours or 7 days grouped by app UID and network type. For app control, enter package names separated by commas. Add packages to the protection list to skip them in the batch stop action. Android 14 and later use App Info for manual force stop. Storage can clear NetBoost's cache or browse files directly inside a folder you choose using the system picker. Shared files require individual confirmation before deletion.
- **Setup** includes Lite mode, language, units, custom endpoints, ISP plan, signed BDIX feeds, and PDF export. Enable the live notification while the app is open. Grant notifications if prompted, then tap the toggle again. Enable scheduled tests with the desired interval. Android runs them on an unmetered network and may defer them based on device conditions. They use the same endpoints and result history as manual tests. Desktop repeat tests require NetBoost to stay open.

### Android device checks

After installing the debug APK, run one manual test and confirm it appears in History. Enable notifications and check the live notification after going to the Home screen. Enable Usage Access and compare the 24-hour and 7-day displays. Browse a folder containing a disposable file to check both Cancel and Delete. Use an unmetered network for a scheduled test. With a USB-connected test device and the schedule enabled, you can request an immediate job run through the following command.

```sh
adb shell cmd jobscheduler run -f app.netboost.mobile 7402
```

Open NetBoost after the job runs and check History. Use your ISP connection for the BDIX comparison.

### Publishing a BDIX list update

Host a JSON envelope over HTTPS with `payload_hex` and `signature_hex`. Encode the UTF-8 server file bytes as hex and sign those exact bytes with a separate Ed25519 private key. The inner file uses `version: 1`, a positive numeric `revision` and the same `servers` schema as the bundled file. Configure the feed URL and the trusted 32-byte public key in hex in Setup. A successful update replaces the feed while keeping custom servers. A bad signature, invalid schema or network failure leaves the active list available. Lower or equal revisions signed by the same key are ignored.

## Privacy and content

The app performs network requests for user-selected tests, checks, signed list updates, DNS comparisons and diagnostics. It stores settings, counters and history locally. Cleartext HTTP servers can reveal request URLs and traffic to the network. The app does not host media. Server content belongs to its respective owners. Media playback is handed off to an installed Android player.

Bundled fonts are Liberation Mono and Noto Sans Bengali. Their notices are under `crates/app/ui/fonts`.

## Verification and roadmap

See [STATUS.md](STATUS.md) for the full implementation and verification status.

Still pending: APK generation, installation and device launch; cellular details; custom date ranges for per-app usage; automatic endpoint selection, parallel ramp-up testing and advanced history filters; bulk BDIX removal, favourite alerts and trend display; interactive app inventory and low-RAM alerts; extended hardware inventory, CPU utilisation, storage and sensors; recursive/automatic cleanup; public IP/ASN and cellular analysis; speed-drop alerts and peak-time analysis; import and sound/haptics; signed APK, GitHub release and F-Droid metadata.

## Connect with me

**Sakibur Rahman**

[![Portfolio](https://img.shields.io/badge/Portfolio-sakibur--rahman.base44.app-blue)](https://sakibur-rahman.base44.app)
[![GitHub](https://img.shields.io/badge/GitHub-sakiburrahman263967-black)](https://github.com/sakiburrahman263967)
[![Facebook](https://img.shields.io/badge/Facebook-sakibur.rahman.0007-1877F2)](https://www.facebook.com/sakibur.rahman.0007)
[![Instagram](https://img.shields.io/badge/Instagram-%40sakibur.rahman.0007-E4405F)](https://www.instagram.com/sakibur.rahman.0007)
