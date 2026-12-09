//! English / Bangla string table. Keys match the `Strings` global in the Slint UI.
//! Bangla text should be reviewed by a native speaker before release.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Bn,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self { Lang::En => "en", Lang::Bn => "bn" }
    }
    pub fn from_code(c: &str) -> Lang {
        if c == "bn" { Lang::Bn } else { Lang::En }
    }
}

/// (key, English, Bangla)
pub const TABLE: &[(&str, &str, &str)] = &[
    ("nav-home", "HOME", "হোম"),
    ("nav-speed", "SPEED", "স্পিড"),
    ("nav-bdix", "BDIX", "বিডিআইএক্স"),
    ("nav-tools", "TOOLS", "টুলস"),
    ("nav-set", "SET", "সেটিং"),
    ("sub-home", "DASHBOARD", "ড্যাশবোর্ড"),
    ("sub-speed", "SPEED REPORT", "স্পিড রিপোর্ট"),
    ("sub-bdix", "BDIX LEDGER", "বিডিআইএক্স তালিকা"),
    ("sub-tools", "WORKSHOP", "টুলস"),
    ("sub-set", "SETTINGS", "সেটিংস"),
    ("sub-diag", "DIAGNOSTICS", "ডায়াগনস্টিক"),
    ("live-traffic", "LIVE TRAFFIC", "লাইভ ট্রাফিক"),
    ("down", "DOWN", "ডাউনলোড"),
    ("up", "UP", "আপলোড"),
    ("device-status", "DEVICE STATUS", "ডিভাইসের অবস্থা"),
    ("ram", "RAM", "র‍্যাম"),
    ("cpu", "CPU", "সিপিইউ"),
    ("storage", "STORAGE", "স্টোরেজ"),
    ("battery", "BATTERY", "ব্যাটারি"),
    ("quick-keys", "QUICK KEYS", "দ্রুত কী"),
    ("speed-test", "SPEED TEST", "স্পিড টেস্ট"),
    ("bdix-scan", "BDIX SCAN", "বিডিআইএক্স স্ক্যান"),
    ("ping", "PING", "পিং"),
    ("jitter", "JITTER", "জিটার"),
    ("loss", "LOSS", "লস"),
    ("go", "GO", "শুরু"),
    ("tap-test", "TAP TO TEST", "টেস্ট করুন"),
    ("tap-scan", "TAP TO SCAN", "স্ক্যান করুন"),
    ("online", "ONLINE", "অনলাইন"),
    ("offline", "OFFLINE", "অফলাইন"),
    ("all", "ALL", "সব"),
    ("media", "MEDIA", "মিডিয়া"),
    ("tv", "TV", "টিভি"),
    ("fav", "FAV", "প্রিয়"),
    ("avg-ms", "AVG MS", "গড় এমএস"),
    ("fastest", "FASTEST", "দ্রুততম"),
    ("search", "SEARCH", "খুঁজুন"),
    ("add", "ADD", "যোগ"),
    ("purge", "PURGE", "মুছুন"),
    ("save", "SAVE", "সংরক্ষণ"),
    ("cancel", "CANCEL", "বাতিল"),
    ("import-hint", "ONE PER LINE:  TITLE | URL", "প্রতি লাইনে একটি:  নাম | লিংক"),
    ("cpu-cores", "CPU CORES", "সিপিইউ কোর"),
    ("top-mem", "TOP MEMORY USERS", "বেশি মেমরি ব্যবহারকারী"),
    ("clean-ram", "CLEAN RAM", "র‍্যাম পরিষ্কার"),
    ("diag", "DIAGNOSE", "ডায়াগনস্টিক"),
    ("lite-mode", "LITE MODE  (LOW-END PHONES)", "লাইট মোড  (কম শক্তির ফোন)"),
    ("refresh-every", "REFRESH EVERY", "রিফ্রেশ সময়"),
    ("language", "LANGUAGE", "ভাষা"),
    ("about", "ABOUT", "পরিচিতি"),
    ("history-title", "DOWNLOAD HISTORY (MBPS)", "ডাউনলোড ইতিহাস (এমবিপিএস)"),
    ("chart", "CHART", "চার্ট"),
    ("list", "LIST", "তালিকা"),
    ("csv", "CSV", "সিএসভি"),
    ("report", "ISP REPORT", "আইএসপি রিপোর্ট"),
    ("plan", "ISP PLAN (MBPS)", "আইএসপি প্যাকেজ (এমবিপিএস)"),
    ("none", "NONE", "নেই"),
    ("dns-compare", "DNS", "ডিএনএস"),
    ("ip-info", "MY IP", "আমার আইপি"),
    ("port-check", "PORT", "পোর্ট"),
    ("host", "HOST", "হোস্ট"),
];

/// Look up a string; an unknown key returns the key itself so a typo is visible, not blank.
pub fn tr<'a>(lang: Lang, key: &'a str) -> &'a str {
    TABLE.iter().find(|r| r.0 == key).map_or(key, |r| if lang == Lang::Bn { r.2 } else { r.1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_complete_and_unique() {
        let mut keys: Vec<&str> = TABLE.iter().map(|r| r.0).collect();
        keys.sort();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "duplicate key");
        for (k, en, bn) in TABLE {
            assert!(!en.is_empty() && !bn.is_empty(), "{k} empty");
            assert!(bn.chars().any(|c| ('\u{0980}'..='\u{09FF}').contains(&c)), "{k}: Bangla text has no Bengali letters");
            assert!(en.is_ascii(), "{k}: English must be ASCII");
        }
    }

    #[test]
    fn lookup_and_fallback() {
        assert_eq!(tr(Lang::En, "nav-home"), "HOME");
        assert_eq!(tr(Lang::Bn, "nav-home"), "হোম");
        assert_eq!(tr(Lang::Bn, "no-such-key"), "no-such-key");
        assert_eq!(Lang::from_code("bn"), Lang::Bn);
        assert_eq!(Lang::from_code("zz"), Lang::En);
    }
}
