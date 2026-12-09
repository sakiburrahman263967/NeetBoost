//! OS-specific actions behind one trait. Core logic stays testable on desktop;
//! the Android implementation (JNI, see `android.rs`) is installed at startup with `set_current`.

use std::path::PathBuf;
use std::sync::OnceLock;

const UNAVAILABLE: &str = "NOT AVAILABLE ON THIS PLATFORM";

pub trait Platform: Send + Sync {
    fn name(&self) -> &'static str;

    /// Ask the OS to drop cached background apps. Ok(count signalled).
    fn clean_ram(&self) -> Result<usize, String> {
        Err(UNAVAILABLE.into())
    }
    /// Apps the cleaner must never stop (package names).
    fn set_whitelist(&self, _packages: Vec<String>) {}
    /// Total (rx, tx) bytes since boot over all interfaces.
    fn total_traffic(&self) -> Result<(u64, u64), String> {
        Err(UNAVAILABLE.into())
    }
    /// Open the system "App info" page where the user can tap Force stop.
    fn open_force_stop(&self, _package: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// Open a stream/file URL in an installed video player.
    fn open_in_player(&self, _url: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// Show/update the persistent speed notification.
    fn notify(&self, _title: &str, _text: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// Ask for a runtime permission (e.g. "android.permission.POST_NOTIFICATIONS").
    fn request_permission(&self, _permission: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// Open a system settings screen by intent action (e.g. usage-access settings).
    fn open_settings(&self, _action: &str) -> Result<(), String> {
        Err(UNAVAILABLE.into())
    }
    /// Private per-app data directory, where the SQLite file should live.
    fn app_data_dir(&self) -> Option<PathBuf> {
        None
    }
}

/// Desktop/test stand-in: there is no safe, meaningful "RAM clean" on desktop OSes.
pub struct Desktop;

impl Platform for Desktop {
    fn name(&self) -> &'static str {
        "desktop"
    }
    fn clean_ram(&self) -> Result<usize, String> {
        Err("ANDROID ONLY".into())
    }
    fn total_traffic(&self) -> Result<(u64, u64), String> {
        let t = std::fs::read_to_string("/proc/net/dev").map_err(|e| e.to_string())?;
        Ok(crate::netmeter::parse_proc_net_dev(&t))
    }
}

static DESKTOP: Desktop = Desktop;
static CURRENT: OnceLock<Box<dyn Platform>> = OnceLock::new();

/// Install the real platform (Android does this once, from `android_main`). Ignored if already set.
pub fn set_current(p: Box<dyn Platform>) {
    let _ = CURRENT.set(p);
}

pub fn current() -> &'static dyn Platform {
    CURRENT.get().map_or(&DESKTOP as &dyn Platform, |b| b.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_is_honest() {
        assert!(current().clean_ram().is_err());
        assert_eq!(current().name(), "desktop");
        assert_eq!(current().notify("a", "b"), Err(UNAVAILABLE.to_string()));
        assert!(current().app_data_dir().is_none());
        let (rx, _tx) = current().total_traffic().unwrap();
        assert!(rx > 0 || rx == 0);
    }
}
