# Building NetBoost for Android

**Status: UNVERIFIED.** The Android layer (`crates/core/src/android.rs`, `android_main` in `crates/app/src/lib.rs`)
compiles its JNI part on the host (`cargo check -p netboost-core --features android`) but was never built for an
Android target or run on a phone/emulator. Expect to fix small things on first run.

## Requirements
- Slint's Android backend needs **Android 8.0 (API 26) or newer**. Older phones (Android 5-7) cannot run a Slint app.
- Android SDK + NDK, Rust targets: `rustup target add aarch64-linux-android armv7-linux-androideabi`
- A packaging tool, e.g. `cargo install cargo-apk2` (or cargo-ndk + Gradle, see Slint's Android docs).

## Build
```
cargo apk2 build -p netboost-app --lib --features android --release --target aarch64-linux-android
```
(Exact flags depend on the tool; the library is `crate-type = cdylib` and exports `android_main`.)

## Manifest (minSdk 26)
```xml
<uses-sdk android:minSdkVersion="26" android:targetSdkVersion="34"/>
<uses-permission android:name="android.permission.INTERNET"/>
<uses-permission android:name="android.permission.ACCESS_NETWORK_STATE"/>
<uses-permission android:name="android.permission.KILL_BACKGROUND_PROCESSES"/>
<uses-permission android:name="android.permission.POST_NOTIFICATIONS"/>
```

## Known Android limits
- RAM clean = `killBackgroundProcesses` on cached background apps only; the system may restart them.
- No app can force-stop others; the app opens the system "App info" page instead.
- Always-on notification/foreground service needs a Java/Kotlin `Service`; not possible from pure Rust.
- Newer Android hides most of `/proc`; CPU/RAM details may be partial.
