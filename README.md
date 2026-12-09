# NetBoost

[![NetBoost builds](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml/badge.svg)](https://github.com/sakiburrahman263967/NeetBoost/actions/workflows/build.yml)
[![Rust](https://img.shields.io/badge/Rust-1.95%2B-orange)](https://www.rust-lang.org/)
[![Android](https://img.shields.io/badge/Android-API%2026%2B-green)](https://developer.android.com/)
[![Slint](https://img.shields.io/badge/Slint-1.19.1-blue)](https://slint.dev/)

## About

**Sakibur Rahman**

![NetBoost animation](assets/netboost-banner.gif)

- **Speed test** — ping, jitter, download, upload, packet loss, loaded latency.
- **BDIX checker** — 414 bundled servers, scan, ranking, favourites, per-server speed.
- **Live meter** — real-time ↓/↑ speed, notification, daily / weekly / monthly usage.
- **Tools** — RAM, CPU, storage, battery, DNS, traceroute, Wi-Fi scan, IP info.
- **Cleaner** — RAM clean, app killer, junk clean, storage analyser.
- **Bangla + English** — typewriter-white theme, Slint UI, Rust core.

> Status: source v0.1.0. No APK in this drop yet. Build and device behaviour are still unverified — see [STATUS.md](STATUS.md).

## Build and run

Rust 1.95+, Slint 1.19.1 pinned.

```sh
cargo test --workspace --features netboost-app/desktop
cargo run -p netboost-app --features desktop
cargo run -p netboost-cli -- list
cargo run -p netboost-cli -- sys
cargo run -p netboost-cli -- dns example.com
```

Android (JDK 17, API 26+, target API 36, NDK r30):

```sh
sdkmanager "platform-tools" "platforms;android-36" "build-tools;36.0.0" "ndk;30.0.16248370"
export ANDROID_NDK_ROOT="$ANDROID_HOME/ndk/30.0.16248370"
rustup target add aarch64-linux-android
cargo install --locked cargo-apk2 --version 1.5.0
cargo apk2 build --manifest-path crates/app/Cargo.toml --target aarch64-linux-android --lib
```

GitHub Actions builds the desktop app and debug APKs for `aarch64`, `armv7` and `x86_64`, and runs the x86_64 APK on emulators for API 26, 29, 31, 33, 34 and 36.

## Screens

- **Home** — live traffic, RAM / CPU / storage / battery, quick keys.
- **Speed** — gauge, result history, chart, share card.
- **BDIX** — ledger scan, online / offline stamps, rank, sample, favourites.
- **Tools** — cleaner, app killer, CPU monitor, diagnostics.
- **Settings** — theme, language, units, endpoints, ISP plan, limits, export.

## Privacy

Settings, counters and history stay on the device. The app only makes network requests for tests, checks and signed list updates you ask for. It hosts no media.

## Roadmap

Pending: APK generation and device launch, signed APK, GitHub release, F-Droid metadata, cellular details, scheduled tests, ISP complaint report. Full list in [STATUS.md](STATUS.md).

## Connect with me

**Sakibur Rahman**

[![Portfolio](https://img.shields.io/badge/Portfolio-sakibur--rahman.base44.app-blue)](https://sakibur-rahman.base44.app)
[![GitHub](https://img.shields.io/badge/GitHub-sakiburrahman263967-black)](https://github.com/sakiburrahman263967)
[![Facebook](https://img.shields.io/badge/Facebook-sakibur.rahman.0007-1877F2)](https://www.facebook.com/sakibur.rahman.0007)
[![Instagram](https://img.shields.io/badge/Instagram-%40sakibur.rahman.0007-E4405F)](https://www.instagram.com/sakibur.rahman.0007)
