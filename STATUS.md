# NetBoost 0.1.0 verification

| Request | Source status |
| --- | --- |
| A. Existing app verification | This is a new workspace. The original source was unavailable. Static package checks and the supplied server data were verified. |
| B. Android build pipeline | NativeActivity entry, API 26 minimum, APK2 metadata and CI workflows included. APK generation, installation and device launch are unverified. The foreground notification service uses a small Java Android service wrapper around the Rust app, as Android requires a Service subclass. |
| C. Android platform | JNI supplies device traffic, battery, network transport, Wi-Fi readings and media/settings intents. Android jobs, the meter service and folder picker use Java components declared in the manifest. Cellular details are pending. |
| D. Net meter | Live meter, notification, smoothing, counter-reset handling, device-wide totals observed in the app and a daily warning. The live meter does not split traffic by transport. |
| E. Per-app usage | Usage Access enables Android NetworkStats reads for the last 24 hours and 7 days. The screen shows Wi-Fi and, on API 29+, mobile totals per UID with available package names. Custom date ranges are implemented (unverified on device). |
| F. Speed | Default and custom download, optional byte-confirmed upload, TCP measurements, basic loaded probe, normal/BDIX comparison, history list and download chart, averages, CSV and JSON export. Parallel multi-stream download/upload and lowest-latency endpoint selection are implemented (unverified on device). Receipt sharing and advanced history filters are pending. |
| G. BDIX | HTTP/TLS scan with retry, private-address labels, progress/cancel, virtualized ListView, per-server samples, ranking, custom and bulk-import entries, favorites, media intents and signed updates. Bulk removal, favorite alerts, stale-server suggestions and trend display are pending. |
| H. RAM and apps | App Info opens the system force-stop screen. Up to 20 package names can be supplied for cached-app requests, with a persistent protection list. Android 14 and later require the system settings flow. Interactive app inventory and low-RAM alerts are pending. |
| I. Device info | RAM, host CPU/ABI, readable CPU frequency/thermal zones, Android model/API, battery and current transport. Extended hardware inventory, CPU utilization, storage and sensors are pending. |
| J. Storage/junk | Storage capacity, private cache cleanup and an Android folder picker for viewing file sizes and deleting individually confirmed files. The picker shows files directly inside the selected folder. Recursive and automatic cleanup are pending. |
| K. Diagnostics | Cloudflare and Google DNS-over-HTTPS timings, TCP checks, bounded system traceroute and Wi-Fi RSSI, channel counts and link speed. Route tracing depends on the device having a compatible command. Public IP/ASN and cellular analysis are pending. |
| L. Smart features | ISP package percentage, daily limit, 30-day ISP PDF and Android JobScheduler tests on unmetered connections. Desktop repeats while the app is running. Peak-time analysis is implemented (unverified on device). A speed drop is only noted on the record so far — no alert notification fires yet. |
| M. Settings | Lite mode, interval, units, language, limits, ISP plan, endpoints, Android meter notification, scheduling and JSON export. History import and sound/haptics are implemented (unverified on device). |
| N. Language/fonts | Bengali translation catalog for screen controls, with Noto Sans Bengali. Dynamic readings/errors retain English. Bengali shaping is unverified on Android. Liberation Mono substitutes for the requested Latin fonts. |
| O. Quality | Rust unit tests and local HTTP fixtures are included. Build, tests, UI rendering, benchmark budgets and device matrix are unverified. |
| P. Release | Privacy/content notes and font notices included. Signed APK, GitHub release and F-Droid metadata are pending. |

The source archive includes the Cargo workspace, Android manifest and CI workflow. Cargo, rustc and the Android toolchain were unavailable here. Compilation, APK installation, emulator and device behavior, and live BDIX measurements remain unverified. The bundled list has 414 entries. Two are aliases that differ only by an explicit default HTTP port.
