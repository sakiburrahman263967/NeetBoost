<div align="center">

<img src="assets/netboost-banner.gif" alt="NetBoost animated banner" width="100%">

# NetBoost

**Speed test, BDIX checker, live meter and phone tools — one small Rust app.**
**স্পিড টেস্ট, BDIX চেকার, লাইভ মিটার ও ফোন টুলস — এক অ্যাপে, Bangla + English।**

[![NetBoost builds](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml/badge.svg)](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml)
[![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Android](https://img.shields.io/badge/Android-API%2026%2B-3DDC84?logo=android&logoColor=white)](https://developer.android.com/)
[![Slint](https://img.shields.io/badge/Slint-1.19.1-2379F4)](https://slint.dev/)
![Version](https://img.shields.io/badge/version-0.1.0-lightgrey)

[About](#about) · [Features](#features) · [Build and run](#build-and-run) · [Screens](#screens) · [Privacy](#privacy) · [Roadmap](#roadmap)

</div>

> **Status:** source v0.1.0 (rewritten). Desktop build and tests verified locally. Android build is still unverified — see [BUILD_ANDROID.md](BUILD_ANDROID.md).

## About

**Sakibur Rahman**

[![Portfolio](https://img.shields.io/badge/Portfolio-sakiburrahman--7.vercel.app-blue)](https://sakiburrahman-7.vercel.app/)
[![GitHub](https://img.shields.io/badge/GitHub-sakiburrahman263967-black?logo=github)](https://github.com/sakiburrahman263967)
[![Facebook](https://img.shields.io/badge/Facebook-sakibur.rahman.0007-1877F2?logo=facebook&logoColor=white)](https://www.facebook.com/sakibur.rahman.0007)
[![Instagram](https://img.shields.io/badge/Instagram-%40sakibur.rahman.0007-E4405F?logo=instagram&logoColor=white)](https://www.instagram.com/sakibur.rahman.0007)

## Features

| | |
| --- | --- |
| ⚡ **Speed test** | Ping, jitter, download, upload, packet loss, loaded latency |
| 🇧🇩 **BDIX checker** | 414 bundled servers, scan, ranking, favourites, per-server speed |
| 📈 **Live meter** | Real-time ↓/↑ speed, notification, daily / weekly / monthly usage |
| 🧰 **Tools** | RAM, CPU, storage, battery, DNS, traceroute, Wi-Fi scan, IP info |
| 🧹 **Cleaner** | RAM clean, app killer, junk clean, storage analyser |
| 🌐 **Bangla + English** | Typewriter-white theme, Slint UI, Rust core |

## Build and run

Rust 1.95+, Slint 1.19.1 pinned.

```sh
cargo test --workspace --features netboost-app/desktop
cargo run -p netboost-app --features desktop
cargo run -p netboost-cli -- bdix
cargo run -p netboost-cli -- speed
cargo run -p netboost-cli -- sys
cargo run -p netboost-cli -- meter 5
```

Headless UI screenshots (no display needed):

```sh
cargo run -p netboost-app --bin shot -- desktop-check/shot
```

**Android** (JDK 17, API 26+, target API 36, NDK r30):

```sh
sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;30.0.16248370"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/30.0.16248370"
rustup target add aarch64-linux-android
cargo install --locked cargo-apk2 --version 1.5.0
cargo apk2 build --manifest-path crates/app/Cargo.toml --target aarch64-linux-android --features android --lib
```

GitHub Actions builds the desktop app and debug APKs for `aarch64`, `armv7` and `x86_64`.

## Project layout

```text
crates/
  app/    Slint UI, android_main entry, headless shot tool, flow tests
  cli/    netboost-cli: bdix, speed, sys, meter
  core/   bdix, speedtest, netmeter, diagnostics, db, export, report
assets/   bundled BDIX server list, banner
fastlane/ F-Droid / store metadata (en-US, bn-BD)
BUILD_ANDROID.md  Android build notes (unverified)
```

## Screens

- **Home** — live traffic, RAM / CPU / storage / battery, quick keys.
- **Speed** — gauge, result history, chart, share card.
- **BDIX** — ledger scan, online / offline stamps, rank, sample, favourites.
- **Tools** — cleaner, app killer, CPU monitor, diagnostics.
- **Settings** — theme, language, units, endpoints, ISP plan, limits, export.
- **Diagnostics** — DNS speed compare, port check, IP / ISP info.

## Privacy

Settings, counters and history stay on the device. The app only makes network requests for tests, checks and signed list updates you ask for. It hosts no media.

## Roadmap

- [ ] First Android APK build and device launch
- [ ] Emulator checks (needs the real APK package / activity first)
- [ ] Signed APK and GitHub release
- [ ] F-Droid metadata
- [ ] Cellular details
- [ ] Scheduled tests
- [ ] ISP complaint report

Android build notes in [BUILD_ANDROID.md](BUILD_ANDROID.md).
