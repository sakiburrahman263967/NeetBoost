//! Android implementation of `Platform` over JNI.
//!
//! STATUS: compiles on the host (`cargo check --features android`) but has NOT been run on a device or
//! emulator. Every call returns a readable `Err` instead of panicking when something is missing.
//!
//! Needs these manifest permissions: INTERNET, ACCESS_NETWORK_STATE, KILL_BACKGROUND_PROCESSES,
//! POST_NOTIFICATIONS (Android 13+). Android limits (documented, not bugs):
//! - `killBackgroundProcesses` only stops *cached background* processes; the system may restart them.
//! - A normal app cannot force-stop other apps: `open_force_stop` opens the system page for the user.
//! - A notification posted from the activity is not a foreground service, so it does not survive the app
//!   being killed. A real always-on meter needs a small Java/Kotlin `Service` class, which a pure-Rust
//!   NativeActivity app cannot declare by itself.

use crate::platform::Platform;
use jni::objects::{GlobalRef, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct AndroidPlatform {
    vm: JavaVM,
    activity: GlobalRef,
    whitelist: Mutex<HashSet<String>>,
}

impl AndroidPlatform {
    /// # Safety
    /// `vm` must be the process `JavaVM*` and `activity` the live Activity `jobject`, exactly as given by
    /// `android_activity::AndroidApp::{vm_as_ptr, activity_as_ptr}`.
    pub unsafe fn new(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) -> Result<Self, String> {
        let vm = JavaVM::from_raw(vm.cast()).map_err(|e| e.to_string())?;
        let global = {
            let env = vm.attach_current_thread().map_err(|e| e.to_string())?;
            let act = JObject::from_raw(activity.cast());
            env.new_global_ref(&act).map_err(|e| e.to_string())?
        };
        Ok(Self { vm, activity: global, whitelist: Mutex::new(HashSet::new()) })
    }

    /// Attach the calling thread, run `f`, and turn a pending Java exception into an `Err`.
    fn with_env<T>(&self, f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Result<T, String> {
        let mut env = self.vm.attach_current_thread().map_err(|e| e.to_string())?;
        let r = f(&mut env, self.activity.as_obj());
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
            return Err("JAVA EXCEPTION".into());
        }
        r.map_err(|e| e.to_string())
    }
}

fn service<'a>(env: &mut JNIEnv<'a>, ctx: &JObject, name: &str) -> jni::errors::Result<JObject<'a>> {
    let n = env.new_string(name)?;
    env.call_method(ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::from(&n)])?.l()
}

fn start_intent(env: &mut JNIEnv, act: &JObject, intent: &JObject) -> jni::errors::Result<()> {
    env.call_method(act, "startActivity", "(Landroid/content/Intent;)V", &[JValue::from(intent)])?;
    Ok(())
}

fn parse_uri<'a>(env: &mut JNIEnv<'a>, s: &str) -> jni::errors::Result<JObject<'a>> {
    let j = env.new_string(s)?;
    env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::from(&j)])?.l()
}

impl Platform for AndroidPlatform {
    fn name(&self) -> &'static str {
        "android"
    }

    fn set_whitelist(&self, packages: Vec<String>) {
        if let Ok(mut w) = self.whitelist.lock() {
            *w = packages.into_iter().collect();
        }
    }

    fn clean_ram(&self) -> Result<usize, String> {
        let keep = self.whitelist.lock().map_err(|_| "LOCK")?.clone();
        self.with_env(|env, act| {
            let am = service(env, act, "activity")?;
            let pm = env.call_method(act, "getPackageManager", "()Landroid/content/pm/PackageManager;", &[])?.l()?;
            let own = {
                let o = env.call_method(act, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
                let s: String = env.get_string(&JString::from(o))?.into();
                s
            };
            let list = env.call_method(&pm, "getInstalledApplications", "(I)Ljava/util/List;", &[JValue::Int(0)])?.l()?;
            let n = env.call_method(&list, "size", "()I", &[])?.i()?;
            let mut stopped = 0usize;
            for i in 0..n {
                // one local-reference frame per app, so hundreds of apps cannot overflow the table
                let done: bool = env.with_local_frame(16, |env| -> jni::errors::Result<bool> {
                    let info = env.call_method(&list, "get", "(I)Ljava/lang/Object;", &[JValue::Int(i)])?.l()?;
                    let flags = env.get_field(&info, "flags", "I")?.i()?;
                    let pkg_obj = env.get_field(&info, "packageName", "Ljava/lang/String;")?.l()?;
                    let pkg: String = env.get_string(&JString::from(pkg_obj))?.into();
                    const FLAG_SYSTEM: i32 = 1;
                    if flags & FLAG_SYSTEM != 0 || pkg == own || keep.contains(&pkg) {
                        return Ok(false);
                    }
                    let jp = env.new_string(&pkg)?;
                    env.call_method(&am, "killBackgroundProcesses", "(Ljava/lang/String;)V", &[JValue::from(&jp)])?;
                    Ok(true)
                })?;
                if done {
                    stopped += 1;
                }
            }
            Ok(stopped)
        })
    }

    fn total_traffic(&self) -> Result<(u64, u64), String> {
        let (rx, tx) = self.with_env(|env, _| {
            let rx = env.call_static_method("android/net/TrafficStats", "getTotalRxBytes", "()J", &[])?.j()?;
            let tx = env.call_static_method("android/net/TrafficStats", "getTotalTxBytes", "()J", &[])?.j()?;
            Ok((rx, tx))
        })?;
        if rx < 0 || tx < 0 {
            return Err("TRAFFICSTATS UNSUPPORTED".into()); // TrafficStats.UNSUPPORTED == -1
        }
        Ok((rx as u64, tx as u64))
    }

    fn open_force_stop(&self, package: &str) -> Result<(), String> {
        self.with_env(|env, act| {
            let action = env.new_string("android.settings.APPLICATION_DETAILS_SETTINGS")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::from(&action)])?;
            let uri = parse_uri(env, &format!("package:{package}"))?;
            env.call_method(&intent, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[JValue::from(&uri)])?;
            start_intent(env, act, &intent)
        })
    }

    fn open_in_player(&self, url: &str) -> Result<(), String> {
        self.with_env(|env, act| {
            let action = env.new_string("android.intent.action.VIEW")?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::from(&action)])?;
            let uri = parse_uri(env, url)?;
            let mime = env.new_string("video/*")?;
            env.call_method(&intent, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[JValue::from(&uri), JValue::from(&mime)])?;
            start_intent(env, act, &intent)
        })
    }

    fn open_settings(&self, action: &str) -> Result<(), String> {
        self.with_env(|env, act| {
            let a = env.new_string(action)?;
            let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[JValue::from(&a)])?;
            start_intent(env, act, &intent)
        })
    }

    fn request_permission(&self, permission: &str) -> Result<(), String> {
        self.with_env(|env, act| {
            let p = env.new_string(permission)?;
            let arr = env.new_object_array(1, "java/lang/String", &p)?;
            env.call_method(act, "requestPermissions", "([Ljava/lang/String;I)V", &[JValue::from(&arr), JValue::Int(1)])?;
            Ok(())
        })
    }

    fn notify(&self, title: &str, text: &str) -> Result<(), String> {
        self.with_env(|env, act| {
            let sdk = env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()?;
            let nm = service(env, act, "notification")?;
            let chan_id = env.new_string("netboost_meter")?;
            let builder = if sdk >= 26 {
                let name = env.new_string("NetBoost")?;
                const IMPORTANCE_LOW: i32 = 2;
                let chan = env.new_object(
                    "android/app/NotificationChannel",
                    "(Ljava/lang/String;Ljava/lang/CharSequence;I)V",
                    &[JValue::from(&chan_id), JValue::from(&name), JValue::Int(IMPORTANCE_LOW)],
                )?;
                env.call_method(&nm, "createNotificationChannel", "(Landroid/app/NotificationChannel;)V", &[JValue::from(&chan)])?;
                env.new_object("android/app/Notification$Builder", "(Landroid/content/Context;Ljava/lang/String;)V", &[JValue::from(act), JValue::from(&chan_id)])?
            } else {
                env.new_object("android/app/Notification$Builder", "(Landroid/content/Context;)V", &[JValue::from(act)])?
            };
            let (t, x) = (env.new_string(title)?, env.new_string(text)?);
            const B: &str = "Landroid/app/Notification$Builder;";
            env.call_method(&builder, "setContentTitle", &format!("(Ljava/lang/CharSequence;){B}"), &[JValue::from(&t)])?;
            env.call_method(&builder, "setContentText", &format!("(Ljava/lang/CharSequence;){B}"), &[JValue::from(&x)])?;
            let icon = env.get_static_field("android/R$drawable", "stat_sys_download", "I")?.i()?;
            env.call_method(&builder, "setSmallIcon", &format!("(I){B}"), &[JValue::Int(icon)])?;
            env.call_method(&builder, "setOnlyAlertOnce", &format!("(Z){B}"), &[JValue::Bool(1)])?;
            env.call_method(&builder, "setOngoing", &format!("(Z){B}"), &[JValue::Bool(1)])?;
            let n = env.call_method(&builder, "build", "()Landroid/app/Notification;", &[])?.l()?;
            env.call_method(&nm, "notify", "(ILandroid/app/Notification;)V", &[JValue::Int(1), JValue::from(&n)])?;
            Ok(())
        })
    }

    fn app_data_dir(&self) -> Option<PathBuf> {
        self.with_env(|env, act| {
            let f = env.call_method(act, "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
            let p = env.call_method(&f, "getAbsolutePath", "()Ljava/lang/String;", &[])?.l()?;
            let s: String = env.get_string(&JString::from(p))?.into();
            Ok(PathBuf::from(s))
        })
        .ok()
    }
}
