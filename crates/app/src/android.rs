use jni::{objects::{GlobalRef, JObject, JObjectArray, JString, JValue}, JNIEnv, JavaVM};
use netboost_core::{meter::Traffic, net, platform::{processor_details, system_readout, AppTraffic, Platform}, Result};
use slint::android::AndroidApp;

pub struct Android {
    vm: JavaVM,
    activity: GlobalRef,
}

impl Android {
    pub fn new(app: &AndroidApp) -> Result<Self> {
        // android-activity holds the VM and Activity for this callback. Take a JNI
        // global reference before passing the Activity to worker threads.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast())? };
        let activity = {
            let env = vm.attach_current_thread()?;
            let obj = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
            env.new_global_ref(&obj)?
        };
        Ok(Self { vm, activity })
    }

    fn with_env<T>(&self, action: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<T>) -> Result<T> {
        let mut env = self.vm.attach_current_thread()?;
        let result = env.with_local_frame(24, action);
        if env.exception_check()? {
            env.exception_clear()?;
            return Err("Android could not complete the action. Check app availability and permissions.".into());
        }
        Ok(result?)
    }

    fn launch(&self, action: &str, uri: &str, mime: Option<&str>) -> Result<()> {
        self.with_env(|env| {
            let action = JObject::from(env.new_string(action)?);
            let value = JObject::from(env.new_string(uri)?);
            let uri = env.call_static_method("android/net/Uri", "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;", &[JValue::Object(&value)])?.l()?;
            let intent = env.new_object("android/content/Intent",
                "(Ljava/lang/String;Landroid/net/Uri;)V",
                &[JValue::Object(&action), JValue::Object(&uri)])?;
            if let Some(mime) = mime {
                let mime = JObject::from(env.new_string(mime)?);
                env.call_method(&intent, "setDataAndType",
                    "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&uri), JValue::Object(&mime)])?;
            }
            env.call_method(self.activity.as_obj(), "startActivity", "(Landroid/content/Intent;)V",
                &[JValue::Object(&intent)])?;
            Ok(())
        })
    }


    fn network(&self) -> Result<String> {
        let types = self.with_env(|env| {
            let name = JObject::from(env.new_string("connectivity")?);
            let service = env.call_method(self.activity.as_obj(), "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
            let network = env.call_method(&service, "getActiveNetwork",
                "()Landroid/net/Network;", &[])?.l()?;
            if network.is_null() {
                return Ok(vec!["NO ACTIVE NETWORK"]);
            }
            let capabilities = env.call_method(&service, "getNetworkCapabilities",
                "(Landroid/net/Network;)Landroid/net/NetworkCapabilities;",
                &[JValue::Object(&network)])?.l()?;
            if capabilities.is_null() {
                return Ok(vec!["UNAVAILABLE"]);
            }
            let mut result = Vec::new();
            for (transport, name) in [(1, "WI-FI"), (0, "CELLULAR"), (3, "ETHERNET"), (4, "VPN")] {
                if env.call_method(&capabilities, "hasTransport", "(I)Z", &[JValue::Int(transport)])?.z()? {
                    result.push(name);
                }
            }
            if result.is_empty() {
                result.push("OTHER");
            }
            Ok(result)
        })?;
        Ok(types.join(" / "))
    }

    fn wifi_info(&self) -> Result<String> {
        self.with_env(|env| {
            let name = JObject::from(env.new_string("wifi")?);
            let manager = env.call_method(self.activity.as_obj(), "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
            if manager.is_null() {
                return Ok("WI-FI DETAILS UNAVAILABLE".to_owned());
            }
            let info = env.call_method(&manager, "getConnectionInfo",
                "()Landroid/net/wifi/WifiInfo;", &[])?.l()?;
            if info.is_null() {
                return Ok("WI-FI DETAILS UNAVAILABLE".to_owned());
            }
            let rssi = env.call_method(&info, "getRssi", "()I", &[])?.i()?;
            let ssid: JString = env.call_method(&info, "getSSID", "()Ljava/lang/String;", &[])?.l()?.into();
            let ssid: String = env.get_string(&ssid)?.into();
            let speed = env.call_method(&info, "getLinkSpeed", "()I", &[])?.i()?;
            if rssi <= -127 || speed <= 0 {
                return Ok("WI-FI DETAILS UNAVAILABLE".to_owned());
            }
            Ok(format!("WI-FI {ssid} • SIGNAL {rssi} DBM • LINK {speed} MBPS"))
        })
    }

    fn storage_details(&self) -> Result<String> {
        self.with_env(|env| {
            let files = env.call_method(self.activity.as_obj(), "getFilesDir", "()Ljava/io/File;", &[])?.l()?;
            let total = env.call_method(&files, "getTotalSpace", "()J", &[])?.j()?.max(0) as u64;
            let free = env.call_method(&files, "getFreeSpace", "()J", &[])?.j()?.max(0) as u64;
            Ok(format!("APP STORAGE  ..  {:.1} / {:.1} GB FREE / TOTAL",
                free as f64 / 1_000_000_000.0, total as f64 / 1_000_000_000.0))
        })
    }

    fn display_details(&self) -> Result<String> {
        self.with_env(|env| {
            let resources = env.call_method(self.activity.as_obj(), "getResources",
                "()Landroid/content/res/Resources;", &[])?.l()?;
            let metrics = env.call_method(&resources, "getDisplayMetrics",
                "()Landroid/util/DisplayMetrics;", &[])?.l()?;
            let width = env.get_field(&metrics, "widthPixels", "I")?.i()?;
            let height = env.get_field(&metrics, "heightPixels", "I")?.i()?;
            let density = env.get_field(&metrics, "densityDpi", "I")?.i()?;
            let window=env.call_method(self.activity.as_obj(),"getWindowManager","()Landroid/view/WindowManager;",&[])?.l()?;
            let display=env.call_method(&window,"getDefaultDisplay","()Landroid/view/Display;",&[])?.l()?;
            let hz=env.call_method(&display,"getRefreshRate","()F",&[])?.f()?;
            Ok(format!("DISPLAY  .....  {width} × {height} • {density} DPI • {hz:.1} Hz"))
        })
    }

    fn inventory(&self) -> Result<String> {
        self.with_env(|env| {
            let service=JObject::from(env.new_string("sensor")?);
            let manager=env.call_method(self.activity.as_obj(),"getSystemService","(Ljava/lang/String;)Ljava/lang/Object;",&[JValue::Object(&service)])?.l()?;
            let sensors=env.call_method(&manager,"getSensorList","(I)Ljava/util/List;",&[JValue::Int(-1)])?.l()?;
            let count=env.call_method(&sensors,"size","()I",&[])?.i()?;
            let mut names=Vec::new();
            for index in 0..count.min(128) {
                let name=env.with_local_frame(8, |env| -> jni::errors::Result<String> {
                    let item=env.call_method(&sensors,"get","(I)Ljava/lang/Object;",&[JValue::Int(index)])?.l()?;
                    let name=JString::from(env.call_method(item,"getName","()Ljava/lang/String;",&[])?.l()?);
                    let text:String=env.get_string(&name)?.into();
                    Ok(text)
                })?;
                names.push(name);
            }
            let field=if AndroidApp::sdk_version()>=31 {"SOC_MODEL"} else {"HARDWARE"};
            let chip=JString::from(env.get_static_field("android/os/Build",field,"Ljava/lang/String;")?.l()?);
            let chip:String=env.get_string(&chip)?.into();
            Ok(format!("HARDWARE · {chip}\nSENSORS ({count}) · {}",names.join(", ")))
        })
    }

    fn cellular(&self) -> Result<String> {
        self.with_env(|env| {
            let name=JObject::from(env.new_string("phone")?);
            let manager=env.call_method(self.activity.as_obj(),"getSystemService","(Ljava/lang/String;)Ljava/lang/Object;",&[JValue::Object(&name)])?.l()?;
            let operator=JString::from(env.call_method(&manager,"getNetworkOperatorName","()Ljava/lang/String;",&[])?.l()?);
            let operator:String=env.get_string(&operator)?.into();
            let signal=if AndroidApp::sdk_version()>=28 {
                let obj=env.call_method(&manager,"getSignalStrength","()Landroid/telephony/SignalStrength;",&[])?.l()?;
                if obj.is_null() {None} else {Some(env.call_method(obj,"getLevel","()I",&[])?.i()?)}
            } else {None};
            let generation=JString::from(env.call_method(self.activity.as_obj(),"radioGeneration","()Ljava/lang/String;",&[])?.l()?);
            let generation:String=env.get_string(&generation)?.into();
            Ok(format!("MOBILE · {} · {generation} · SIGNAL {}",if operator.is_empty(){"UNKNOWN"}else{&operator},
                signal.map(|n|format!("{n}/4")).unwrap_or_else(||"UNAVAILABLE".into())))
        })
    }

    fn battery(&self) -> Result<String> {
        let values = self.with_env(|env| {
            let action = JObject::from(env.new_string("android.intent.action.BATTERY_CHANGED")?);
            let filter = env.new_object("android/content/IntentFilter", "(Ljava/lang/String;)V",
                &[JValue::Object(&action)])?;
            let intent = env.call_method(self.activity.as_obj(), "registerReceiver",
                "(Landroid/content/BroadcastReceiver;Landroid/content/IntentFilter;)Landroid/content/Intent;",
                &[JValue::Object(&JObject::null()), JValue::Object(&filter)])?.l()?;
            if intent.is_null() {
                return Ok(None);
            }
            let mut extra = |key: &str| -> jni::errors::Result<i32> {
                let key = JObject::from(env.new_string(key)?);
                env.call_method(&intent, "getIntExtra", "(Ljava/lang/String;I)I",
                    &[JValue::Object(&key), JValue::Int(-1)])?.i()
            };
            Ok(Some((extra("level")?, extra("scale")?, extra("temperature")?, extra("status")?, extra("health")?)))
        })?;
        let Some((level, scale, temperature, status, health)) = values else {
            return Ok("UNAVAILABLE".into());
        };
        let charge = if level >= 0 && scale > 0 {
            format!("{:.0}%", (level as f64 / scale as f64) * 100.0)
        } else {
            "LEVEL UNAVAILABLE".into()
        };
        let temperature = if temperature != -1 {
            format!("{:.1} °C", temperature as f64 / 10.0)
        } else {
            "TEMPERATURE UNAVAILABLE".into()
        };
        let state = match status {
            2 => "CHARGING",
            3 => "DISCHARGING",
            4 => "NOT CHARGING",
            5 => "FULL",
            _ => "STATUS UNAVAILABLE",
        };
        let health=match health {2=>"GOOD",3=>"OVERHEATING",4=>"DEAD",5=>"OVER VOLTAGE",6=>"FAILURE",7=>"COLD",_=>"UNKNOWN"};
        Ok(format!("{charge} / {temperature} / {state} / HEALTH {health}"))
    }
}

impl Platform for Android {
    fn feedback(&self,sound:bool,haptic:bool) -> Result<()> {
        self.with_env(|env| {
            env.call_method(self.activity.as_obj(),"keyFeedback","(ZZ)V",&[JValue::Bool(sound as u8),JValue::Bool(haptic as u8)])?;
            Ok(())
        })
    }
    fn transport_days(&self) -> Result<Vec<(String,String,i64,i64)>> {
        let rows=self.with_env(|env| {
            let s=JString::from(env.call_method(self.activity.as_obj(),"dailyTraffic","()Ljava/lang/String;",&[])?.l()?);
            let text:String=env.get_string(&s)?.into();
            Ok(text)
        })?;
        Ok(serde_json::from_str(&rows)?)
    }
    fn recent_apps(&self) -> Result<Vec<String>> {
        self.with_env(|env| {
            let array=JObjectArray::from(env.call_method(self.activity.as_obj(),"recentPackages","()[Ljava/lang/String;",&[])?.l()?);
            let mut out=Vec::new();
            for index in 0..env.get_array_length(&array)? {
                let value=env.with_local_frame(4,|env| -> jni::errors::Result<String> {
                    let name=JString::from(env.get_object_array_element(&array,index)?);
                    let value=env.get_string(&name)?.into();
                    Ok(value)
                })?;
                out.push(value);
            }
            Ok(out)
        })
    }
    fn transport(&self) -> String { self.network().unwrap_or_default() }

    fn document_action(&self, action: &str, detail: &str) -> Result<bool> {
        self.with_env(|env| {
            let intent=env.new_object("android/content/Intent","()V",&[])?;
            let pkg=env.call_method(self.activity.as_obj(),"getPackageName","()Ljava/lang/String;",&[])?.l()?;
            let class=JObject::from(env.new_string("app.netboost.mobile.DocumentActivity")?);
            env.call_method(&intent,"setClassName","(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&pkg),JValue::Object(&class)])?;
            for (key,value) in [("action",action),("detail",detail)] {
                let k=JObject::from(env.new_string(key)?);
                let v=JObject::from(env.new_string(value)?);
                env.call_method(&intent,"putExtra","(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&k),JValue::Object(&v)])?;
            }
            env.call_method(self.activity.as_obj(),"startActivity","(Landroid/content/Intent;)V",&[JValue::Object(&intent)])?;
            Ok(true)
        })
    }
    fn traffic(&self) -> Result<Traffic> {
        let (rx, tx) = self.with_env(|env| {
            let rx = env.call_static_method("android/net/TrafficStats", "getTotalRxBytes", "()J", &[])?.j()?;
            let tx = env.call_static_method("android/net/TrafficStats", "getTotalTxBytes", "()J", &[])?.j()?;
            Ok((rx, tx))
        })?;
        if rx < 0 || tx < 0 {
            return Err("Device traffic counters unavailable".into());
        }
        Ok(Traffic { rx: rx as u64, tx: tx as u64 })
    }

    fn tools(&self) -> Result<String> {
        let model: String = self.with_env(|env| {
            let model = env.get_static_field("android/os/Build", "MODEL", "Ljava/lang/String;")?.l()?;
            let model = JString::from(model);
            let model = env.get_string(&model)?;
            Ok(model.into())
        }).unwrap_or_else(|_| "MODEL UNAVAILABLE".into());
        let battery = self.battery().unwrap_or_else(|_| "UNAVAILABLE".into());
        let network = self.network().unwrap_or_else(|_| "UNAVAILABLE".into());
        let wifi = self.wifi_info().unwrap_or_else(|_| "UNAVAILABLE".into());
        let storage = self.storage_details().unwrap_or_else(|_| "UNAVAILABLE".into());
        let display = self.display_details().unwrap_or_else(|_| "UNAVAILABLE".into());
        let sensors=self.inventory().unwrap_or_else(|_|"Sensors unavailable".into());
        let cellular=self.cellular().unwrap_or_else(|_|"Mobile details unavailable".into());
        Ok(format!("{model} / ANDROID API {}\n{}\n{}\nBATTERY  ....  {battery}\nNETWORK  ....  {network}\n{wifi}\n{cellular}\n{storage}\n{display}\n{sensors}",
            AndroidApp::sdk_version(), system_readout(), processor_details()))
    }

    fn open_app_info(&self, package: &str) -> Result<()> {
        let package = package.trim();
        if package.is_empty() || !package.contains('.') || package.len() > 255
            || !package.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_')
        {
            return Err("Enter an Android package name, such as com.example.app".into());
        }
        self.launch("android.settings.APPLICATION_DETAILS_SETTINGS", &format!("package:{package}"), None)
    }

    fn open_shared_storage(&self) -> Result<()> {
        self.with_env(|env| {
            let intent = env.new_object("android/content/Intent", "()V", &[])?;
            let package = env.call_method(self.activity.as_obj(), "getPackageName",
                "()Ljava/lang/String;", &[])?.l()?;
            let class = JObject::from(env.new_string("app.netboost.mobile.StorageActivity")?);
            env.call_method(&intent, "setClassName", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&package), JValue::Object(&class)])?;
            env.call_method(self.activity.as_obj(), "startActivity", "(Landroid/content/Intent;)V",
                &[JValue::Object(&intent)])?;
            Ok(())
        })
    }

    fn schedule_speed_test(&self, hours: Option<u32>) -> Result<bool> {
        let scheduled = self.with_env(|env| {
            const JOB_ID: i32 = 7402;
            let activity = self.activity.as_obj();
            let name = JObject::from(env.new_string("jobscheduler")?);
            let scheduler = env.call_method(activity, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&name)])?.l()?;
            let Some(hours) = hours else {
                env.call_method(&scheduler, "cancel", "(I)V", &[JValue::Int(JOB_ID)])?;
                return Ok(true);
            };
            let interval = i64::from(hours) * 3_600_000;
            let existing = env.call_method(&scheduler, "getPendingJob", "(I)Landroid/app/job/JobInfo;",
                &[JValue::Int(JOB_ID)])?.l()?;
            if !existing.is_null() && env.call_method(&existing, "getIntervalMillis", "()J", &[])?.j()? == interval {
                return Ok(true);
            }
            let package = env.call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
            let class = JObject::from(env.new_string("app.netboost.mobile.SpeedTestJob")?);
            let component = env.new_object("android/content/ComponentName", "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&package), JValue::Object(&class)])?;
            let builder = env.new_object("android/app/job/JobInfo$Builder", "(ILandroid/content/ComponentName;)V",
                &[JValue::Int(JOB_ID), JValue::Object(&component)])?;
            const BUILDER: &str = "Landroid/app/job/JobInfo$Builder;";
            env.call_method(&builder, "setPeriodic", format!("(J){BUILDER}"), &[JValue::Long(interval)])?;
            // Unmetered network prevents an unattended test from using a mobile data allowance.
            env.call_method(&builder, "setRequiredNetworkType", format!("(I){BUILDER}"), &[JValue::Int(2)])?;
            env.call_method(&builder, "setPersisted", format!("(Z){BUILDER}"), &[JValue::Bool(1)])?;
            let job = env.call_method(&builder, "build", "()Landroid/app/job/JobInfo;", &[])?.l()?;
            Ok(env.call_method(&scheduler, "schedule", "(Landroid/app/job/JobInfo;)I",
                &[JValue::Object(&job)])?.i()? == 1)
        })?;
        if !scheduled {
            return Err("Android did not accept the speed test schedule".into());
        }
        Ok(true)
    }

    fn set_meter_notification(&self, enabled: bool) -> Result<()> {
        let permission_requested = self.with_env(|env| {
            let package: JString = env.call_method(self.activity.as_obj(), "getPackageName",
                "()Ljava/lang/String;", &[])?.l()?.into();
            let package_name: String = env.get_string(&package)?.into();
            if enabled {
                if AndroidApp::sdk_version() >= 33 {
                    let permission = JObject::from(env.new_string("android.permission.POST_NOTIFICATIONS")?);
                    let granted = env.call_method(self.activity.as_obj(), "checkSelfPermission",
                        "(Ljava/lang/String;)I", &[JValue::Object(&permission)])?.i()? == 0;
                    if !granted {
                        let permissions = env.new_object_array(1, "java/lang/String;", JObject::null())?;
                        env.set_object_array_element(&permissions, 0, permission)?;
                        env.call_method(self.activity.as_obj(), "requestPermissions",
                            "([Ljava/lang/String;I)V",
                            &[JValue::Object(&permissions), JValue::Int(941)])?;
                        return Ok(true);
                    }
                }
                let intent = env.new_object("android/content/Intent", "()V", &[])?;
                let class = JObject::from(env.new_string("app.netboost.mobile.SpeedMeterService")?);
                let package = JObject::from(env.new_string(package_name)?);
                env.call_method(&intent, "setClassName",
                    "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&package), JValue::Object(&class)])?;
                env.call_method(self.activity.as_obj(), "startForegroundService",
                    "(Landroid/content/Intent;)Landroid/content/ComponentName;",
                    &[JValue::Object(&intent)])?;
            } else {
                let intent = env.new_object("android/content/Intent", "()V", &[])?;
                let class = JObject::from(env.new_string("app.netboost.mobile.SpeedMeterService")?);
                let package = JObject::from(env.new_string(package_name)?);
                env.call_method(&intent, "setClassName",
                    "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&package), JValue::Object(&class)])?;
                env.call_method(self.activity.as_obj(), "stopService",
                    "(Landroid/content/Intent;)Z", &[JValue::Object(&intent)])?;
            }
            Ok(false)
        })?;
        if permission_requested {
            return Err("Notification permission requested. Allow it, then tap the meter switch again.".into());
        }
        Ok(())
    }

    fn scan_wifi(&self) -> Result<String> {
        self.with_env(|env| {
            let location = JObject::from(env.new_string("android.permission.ACCESS_FINE_LOCATION")?);
            let granted = env.call_method(self.activity.as_obj(), "checkSelfPermission",
                "(Ljava/lang/String;)I", &[JValue::Object(&location)])?.i()? == 0;
            if !granted {
                let coarse = JObject::from(env.new_string("android.permission.ACCESS_COARSE_LOCATION")?);
                let permissions = env.new_object_array(2, "java/lang/String;", JObject::null())?;
                env.set_object_array_element(&permissions, 0, coarse)?;
                env.set_object_array_element(&permissions, 1, location)?;
                env.call_method(self.activity.as_obj(), "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &[JValue::Object(&permissions), JValue::Int(942)])?;
                return Ok("WI-FI PERMISSION REQUESTED • ALLOW IT, THEN SCAN AGAIN".to_owned());
            }

            let name = JObject::from(env.new_string("wifi")?);
            let manager = env.call_method(self.activity.as_obj(), "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
            if manager.is_null() { return Ok("WI-FI SCANNING UNAVAILABLE".to_owned()); }
            env.call_method(&manager, "startScan", "()Z", &[])?.z()?;
            let results = env.call_method(&manager, "getScanResults", "()Ljava/util/List;", &[])?.l()?;
            let count = env.call_method(&results, "size", "()I", &[])?.i()?.clamp(0, 200);
            let mut channels = std::collections::BTreeMap::<i32, usize>::new();
            let mut rows = Vec::new();
            for index in 0..count {
                let result = env.call_method(&results, "get", "(I)Ljava/lang/Object;",
                    &[JValue::Int(index)])?.l()?;
                let ssid = env.get_field(&result, "SSID", "Ljava/lang/String;")?.l()?;
                let ssid: String = if ssid.is_null() {
                    "(HIDDEN SSID)".into()
                } else {
                    let ssid: JString = ssid.into();
                    let text: String = env.get_string(&ssid)?.into();
                    text
                };
                let frequency = env.get_field(&result, "frequency", "I")?.i()?;
                let level = env.get_field(&result, "level", "I")?.i()?;
                let channel = if frequency == 2484 { 14 }
                    else if (2412..=2472).contains(&frequency) { (frequency - 2407) / 5 }
                    else if (5000..=5895).contains(&frequency) { (frequency - 5000) / 5 }
                    else if (5955..=7115).contains(&frequency) { (frequency - 5950) / 5 }
                    else { 0 };
                if channel > 0 { *channels.entry(channel).or_insert(0) += 1; }
                rows.push((level, format!("{ssid} • CH {channel} • {level} DBM")));
            }
            rows.sort_by(|a, b| b.0.cmp(&a.0));
            let mut output = vec![format!("{} WI-FI NETWORKS • SCAN RESULTS MAY BE CACHED", count)];
            output.extend(rows.into_iter().take(20).map(|(_, row)| row));
            if !channels.is_empty() {
                let congestion = channels.into_iter().map(|(channel, count)| format!("{channel}:{count}"))
                    .collect::<Vec<_>>().join(" • ");
                output.push(format!("CHANNEL COUNTS  {congestion}"));
            }
            Ok(output.join("\n"))
        })
    }

    fn clear_app_cache(&self) -> Result<String> {
        self.with_env(|env| {
            let cache = env.call_method(self.activity.as_obj(), "getCacheDir",
                "()Ljava/io/File;", &[])?.l()?;
            let files = env.call_method(&cache, "listFiles", "()[Ljava/io/File;", &[])?.l()?;
            if files.is_null() {
                return Ok("APP CACHE IS EMPTY".to_owned());
            }
            let files: JObjectArray = files.into();
            let length = env.get_array_length(&files)?;
            let mut removed = 0_u64;
            let mut failed = 0_u32;
            for index in 0..length {
                let file = env.get_object_array_element(&files, index)?;
                if env.call_method(&file, "isFile", "()Z", &[])?.z()? {
                    let size = env.call_method(&file, "length", "()J", &[])?.j()?.max(0) as u64;
                    if env.call_method(&file, "delete", "()Z", &[])?.z()? {
                        removed = removed.saturating_add(size);
                    } else {
                        failed += 1;
                    }
                }
            }
            Ok(format!("APP CACHE FILES CLEARED • {:.1} MB • FAILED {failed}",
                removed as f64 / 1_000_000.0))
        })
    }

    fn open_usage_access(&self) -> Result<()> {
        self.with_env(|env| {
            let action=JObject::from(env.new_string("android.settings.USAGE_ACCESS_SETTINGS")?);
            let intent=env.new_object("android/content/Intent","(Ljava/lang/String;)V",&[JValue::Object(&action)])?;
            env.call_method(self.activity.as_obj(),"startActivity","(Landroid/content/Intent;)V",&[JValue::Object(&intent)])?;
            Ok(())
        })
    }

    fn app_traffic(&self, start:i64, end:i64) -> Result<Vec<AppTraffic>> {
        self.with_env(|env| {
            let name = JObject::from(env.new_string("netstats")?);
            let manager = env.call_method(self.activity.as_obj(), "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&name)])?.l()?;
            let package_manager = env.call_method(self.activity.as_obj(), "getPackageManager",
                "()Landroid/content/pm/PackageManager;", &[])?.l()?;
            let wifi = usage_by_uid(env, &manager, 1, start, end)?;
            // Android 10 introduced the documented all-subscriber mobile query.
            let mobile = if AndroidApp::sdk_version() >= 29 {
                Some(usage_by_uid(env, &manager, 0, start, end)?)
            } else {
                None
            };
            let mut uids: std::collections::BTreeSet<_> = wifi.keys().copied().collect();
            if let Some(mobile) = &mobile { uids.extend(mobile.keys().copied()); }
            let mut apps = uids.into_iter().map(|uid| AppTraffic {
                uid,
                packages: Vec::new(),
                wifi: wifi.get(&uid).copied().unwrap_or_default(),
                mobile: mobile.as_ref().map(|totals| totals.get(&uid).copied().unwrap_or_default()),
            }).collect::<Vec<_>>();
            apps.sort_by_cached_key(|app| {
                let mobile = app.mobile.unwrap_or_default();
                std::cmp::Reverse(app.wifi.rx.saturating_add(app.wifi.tx)
                    .saturating_add(mobile.rx).saturating_add(mobile.tx))
            });
            apps.truncate(30);
            for app in &mut apps {
                app.packages = env.with_local_frame(16, |env| -> jni::errors::Result<Vec<String>> {
                    let names = env.call_method(&package_manager, "getPackagesForUid",
                        "(I)[Ljava/lang/String;", &[JValue::Int(app.uid)])?.l()?;
                    if names.is_null() { return Ok(Vec::new()); }
                    let names = JObjectArray::from(names);
                    let mut packages = Vec::new();
                    for index in 0..env.get_array_length(&names)?.min(10) {
                        let name = JString::from(env.get_object_array_element(&names, index)?);
                        packages.push(env.get_string(&name)?.into());
                    }
                    Ok(packages)
                })?;
            }
            Ok(apps)
        })
    }

    fn clean_background_app(&self, package: &str) -> Result<String> {
        let package = package.trim();
        if package.is_empty() || !package.contains('.') || package.len() > 255
            || !package.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'_')
        {
            return Err("Enter an Android package name, such as com.example.app".into());
        }
        if AndroidApp::sdk_version() >= 34 {
            return Err("Use Open App Info and Force stop. Android 14 and later restrict this action to the calling app.".into());
        }
        self.with_env(|env| {
            let service_name = JObject::from(env.new_string("activity")?);
            let manager = env.call_method(self.activity.as_obj(), "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;", &[JValue::Object(&service_name)])?.l()?;
            let before = available_memory(env, &manager)?;
            let package_name = JObject::from(env.new_string(package)?);
            env.call_method(&manager, "killBackgroundProcesses",
                "(Ljava/lang/String;)V", &[JValue::Object(&package_name)])?;
            let after = available_memory(env, &manager)?;
            Ok(format!("AVAILABLE RAM BEFORE {before} MB • AFTER {after} MB • CHANGE {:+} MB\nANDROID MAY RESTART CACHED APPS",
                after as i64 - before as i64))
        })
    }

    fn open_player(&self, url: &str) -> Result<()> {
        let url = net::endpoint(url)?;
        self.launch("android.intent.action.VIEW", url.as_str(), Some("video/*"))
    }
}

fn usage_by_uid(
    env: &mut JNIEnv<'_>, manager: &JObject<'_>, network_type: i32,
    start: i64, end: i64,
) -> jni::errors::Result<std::collections::HashMap<i32, Traffic>> {
    let stats = env.call_method(manager, "querySummary", "(ILjava/lang/String;JJ)Landroid/app/usage/NetworkStats;",
        &[JValue::Int(network_type), JValue::Object(&JObject::null()), JValue::Long(start), JValue::Long(end)])?.l()?;
    if stats.is_null() { return Err(jni::errors::Error::NullPtr("network statistics")); }
    let result = (|| {
        let bucket = env.new_object("android/app/usage/NetworkStats$Bucket", "()V", &[])?;
        let mut totals = std::collections::HashMap::<i32, Traffic>::new();
        while env.call_method(&stats, "getNextBucket", "(Landroid/app/usage/NetworkStats$Bucket;)Z",
            &[JValue::Object(&bucket)])?.z()?
        {
            let uid = env.call_method(&bucket, "getUid", "()I", &[])?.i()?;
            if uid < 0 { continue; }
            let rx = env.call_method(&bucket, "getRxBytes", "()J", &[])?.j()?.max(0) as u64;
            let tx = env.call_method(&bucket, "getTxBytes", "()J", &[])?.j()?.max(0) as u64;
            let total = totals.entry(uid).or_default();
            total.rx = total.rx.saturating_add(rx);
            total.tx = total.tx.saturating_add(tx);
        }
        Ok(totals)
    })();
    if env.exception_check()? {
        env.exception_clear()?;
    }
    let closed = env.call_method(&stats, "close", "()V", &[]);
    result.and_then(|totals| closed.map(|_| totals))
}

fn available_memory(env: &mut JNIEnv<'_>, manager: &JObject<'_>) -> jni::errors::Result<u64> {
    let info = env.new_object("android/app/ActivityManager$MemoryInfo", "()V", &[])?;
    env.call_method(manager, "getMemoryInfo", "(Landroid/app/ActivityManager$MemoryInfo;)V",
        &[JValue::Object(&info)])?;
    let bytes = env.get_field(&info, "availMem", "J")?.j()?;
    Ok((bytes.max(0) as u64) / 1_000_000)
}

#[no_mangle]
pub extern "system" fn Java_app_netboost_mobile_SpeedTestJob_runTest(
    mut env: JNIEnv<'_>,
    _: jni::objects::JClass<'_>,
    directory: JString<'_>,
    cancelled: JObject<'_>,
    transport: JString<'_>,
) -> jni::sys::jint {
    let result = (|| -> Result<i32> {
        let network: String = env.get_string(&transport)?.into();
        let directory: String = env.get_string(&directory)?.into();
        let path = std::path::Path::new(&directory).join("netboost.sqlite3");
        let mut db = netboost_core::db::Db::open(&path)?;
        let Some(stored) = db.get("settings")? else { return Ok(0) };
        let settings: crate::worker::Settings = serde_json::from_str(&stored)?;
        if !settings.scheduled_test { return Ok(0) }

        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let client = net::client()?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let record = runtime.block_on(async {
            let wait_for_stop = async {
                loop {
                    if env.call_method(&cancelled, "get", "()Z", &[])
                        .and_then(|value| value.z()).unwrap_or(true)
                    {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            };
            tokio::select! {
                biased;
                _ = wait_for_stop => None,
                record = crate::worker::measure_normal(&client, &settings, &stop) => Some(record),
            }
        });
        if let Some(mut record) = record {
            record.transport=network;
            let cancellation = env.call_method(&cancelled, "get", "()Z", &[])?.z()?;
            let saved = db.get("settings")?.unwrap_or_default();
            if !cancellation && serde_json::from_str::<crate::worker::Settings>(&saved)?.scheduled_test {
                let alert=record.note.contains("Speed drop:");
                db.record_tests(&[record])?;
                return Ok(i32::from(alert));
            }
        }
        Ok(0)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result.unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_app_netboost_mobile_DocumentActivity_mergeHistory(
    mut env: JNIEnv<'_>, _: jni::objects::JClass<'_>,
    directory: JString<'_>, bytes: jni::objects::JByteArray<'_>,
) -> jni::sys::jint {
    let result=(|| -> Result<usize> {
        let directory:String=env.get_string(&directory)?.into();
        let mut db=netboost_core::db::Db::open(&std::path::Path::new(&directory).join("netboost.sqlite3"))?;
        db.import_history(&env.convert_byte_array(bytes)?)
    })();
    result.map(|n|n as i32).unwrap_or(-1)
}
