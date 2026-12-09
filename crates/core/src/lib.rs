//! NetBoost core: platform-independent logic.
pub mod bdix;
pub mod netmeter;
pub mod speedtest;
pub mod db;
pub mod sysinfo;
pub mod platform;
pub mod procs;
pub mod analytics;
pub mod export;
pub mod timeutil;
pub mod diagnostics;
pub mod report;
pub mod i18n;
#[cfg(feature = "android")]
pub mod android;
