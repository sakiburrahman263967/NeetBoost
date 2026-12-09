<div align="center">

<img src="assets/netboost-banner.gif" alt="NetBoost animated banner" width="100%">

# NetBoost

**Speed test, BDIX checker, live meter and phone tools — one small Rust app.**
**স্পিড টেস্ট, BDIX চেকার, লাইভ মিটার ও ফোন টুলস — এক অ্যাপে, Bangla + English।**

[![NetBoost builds](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml/badge.svg)](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml)
[![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange?logo=rust)](https://www.rust-lang.org/)
[![Android](https://img.shields.io/badge/Android-API%2026%2B-3DDC84?logo=android&logoColor=white)](https://developer.android.com/)
[![Slint](https://img.shields.io/badge/Slint-1.19.1-2379F4)](https://slint.dev/)
[![Version](https://img.shields.io/badge/version-0.1.0-lightgrey)](STATUS.md)

[About](#about) · [Features](#features) · [Build and run](#build-and-run) · [Screens](#screens) · [Privacy](#privacy) · [Roadmap](#roadmap)

</div>

> **Status:** source v0.1.0. No APK in this drop yet. Build and device behaviour are still unverified — see [STATUS.md](STATUS.md).

## About

**Sakibur Rahman**

[![Portfolio](https://img.shields.io/badge/Portfolio-sakibur--rahman.base44.app-blue)](https://sakibur-rahman.base44.app)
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
cargo run -p netboost-cli -- list
cargo run -p netboost-cli -- sys
cargo run -p netboost-cli -- dns example.com
```

**Android** (JDK 17, API 26+, target API 36, NDK r30):

```sh
sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;30.0.16248370"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/30.0.16248370"
rustup target add aarch64-linux-android
cargo install --locked cargo-apk2 --version 1.5.0
cargo apk2 build --manifest-path crates/app/Cargo.toml --target aarch64-linux-android --lib
```

GitHub Actions builds the desktop app and debug APKs for `aarch64`, `armv7` and `x86_64`, and runs the x86_64 APK on emulators for API 26, 29, 31, 33, 34 and 36.

## Project layout

```text
crates/
  app/    Slint UI, Android entry, Java service wrappers, Bangla translations
  cli/    netboost-cli: list, sys, dns
  core/   speed, BDIX, diagnostics and system logic
assets/   bundled BDIX server list, banner
fastlane/ F-Droid / store metadata (en-US, bn-BD)
scripts/  helper scripts
```

## Screens

- **Home** — live traffic, RAM / CPU / storage / battery, quick keys.
- **Speed** — gauge, result history, chart, share card.
- **BDIX** — ledger scan, online / offline stamps, rank, sample, favourites.
- **Tools** — cleaner, app killer, CPU monitor, diagnostics.
- **Settings** — theme, language, units, endpoints, ISP plan, limits, export.

## Privacy

Settings, counters and history stay on the device. The app only makes network requests for tests, checks and signed list updates you ask for. It hosts no media.

## Roadmap

- [ ] APK generation and device launch
- [ ] Signed APK and GitHub release
- [ ] F-Droid metadata
- [ ] Cellular details
- [ ] Scheduled tests
- [ ] ISP complaint report

Full list and per-area verification in [STATUS.md](STATUS.md).
