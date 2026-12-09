//! SQLite history: speed tests, BDIX scans, data usage. Versioned migrations.

use rusqlite::{params, Connection, Result};

const MIGRATIONS: &[&str] = &[
    "CREATE TABLE speed_tests(
        id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, network_type TEXT, isp TEXT,
        server TEXT, mode TEXT NOT NULL, ping_ms REAL, jitter_ms REAL,
        down_mbps REAL, up_mbps REAL, loss_pct REAL);
     CREATE INDEX idx_speed_ts ON speed_tests(ts);
     CREATE TABLE bdix_scans(
        id INTEGER PRIMARY KEY, ts INTEGER NOT NULL, url TEXT NOT NULL,
        online INTEGER NOT NULL, tcp_ms INTEGER, ttfb_ms INTEGER, http_code INTEGER);
     CREATE INDEX idx_scan_url ON bdix_scans(url, ts);
     CREATE TABLE data_usage(
        date TEXT NOT NULL, network_type TEXT NOT NULL, rx_bytes INTEGER NOT NULL, tx_bytes INTEGER NOT NULL,
        PRIMARY KEY(date, network_type));
     CREATE TABLE favorites(url TEXT PRIMARY KEY);
     CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);",
    // v2: user-added servers, hidden bundled servers, app whitelist, per-app usage
    "CREATE TABLE custom_servers(url TEXT PRIMARY KEY, title TEXT NOT NULL, cat TEXT NOT NULL, added_ts INTEGER NOT NULL);
     CREATE TABLE hidden_servers(url TEXT PRIMARY KEY);
     CREATE TABLE whitelist(package TEXT PRIMARY KEY);
     CREATE TABLE app_usage(
        date TEXT NOT NULL, package TEXT NOT NULL, network_type TEXT NOT NULL, rx_bytes INTEGER NOT NULL, tx_bytes INTEGER NOT NULL,
        PRIMARY KEY(date, package, network_type));",
];

pub struct Db {
    conn: Connection,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeedRow {
    pub ts: i64,
    pub mode: String, // "normal" | "bdix"
    pub network_type: Option<String>,
    pub isp: Option<String>,
    pub server: Option<String>,
    pub ping_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub down_mbps: Option<f64>,
    pub up_mbps: Option<f64>,
    pub loss_pct: Option<f64>,
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }
    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        let v: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(v) {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Self { conn })
    }

    pub fn add_speed(&self, r: &SpeedRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO speed_tests(ts,network_type,isp,server,mode,ping_ms,jitter_ms,down_mbps,up_mbps,loss_pct)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![r.ts, r.network_type, r.isp, r.server, r.mode, r.ping_ms, r.jitter_ms, r.down_mbps, r.up_mbps, r.loss_pct],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn recent_speeds(&self, limit: u32, mode: Option<&str>) -> Result<Vec<SpeedRow>> {
        let mut st = self.conn.prepare(
            "SELECT ts,mode,network_type,isp,server,ping_ms,jitter_ms,down_mbps,up_mbps,loss_pct
             FROM speed_tests WHERE (?1 IS NULL OR mode = ?1) ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![mode, limit], |r| {
            Ok(SpeedRow {
                ts: r.get(0)?, mode: r.get(1)?, network_type: r.get(2)?, isp: r.get(3)?, server: r.get(4)?,
                ping_ms: r.get(5)?, jitter_ms: r.get(6)?, down_mbps: r.get(7)?, up_mbps: r.get(8)?, loss_pct: r.get(9)?,
            })
        })?;
        rows.collect()
    }

    /// (average, best, worst) download Mbps since `since_ts`.
    pub fn down_summary(&self, since_ts: i64) -> Result<Option<(f64, f64, f64)>> {
        self.conn.query_row(
            "SELECT AVG(down_mbps),MAX(down_mbps),MIN(down_mbps) FROM speed_tests WHERE ts>=?1 AND down_mbps IS NOT NULL",
            [since_ts],
            |r| Ok(r.get::<_, Option<f64>>(0)?.zip(r.get::<_, Option<f64>>(1)?).zip(r.get::<_, Option<f64>>(2)?).map(|((a, b), c)| (a, b, c))),
        )
    }

    pub fn add_scan(&self, ts: i64, url: &str, online: bool, tcp: Option<u32>, ttfb: Option<u32>, code: Option<u16>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO bdix_scans(ts,url,online,tcp_ms,ttfb_ms,http_code) VALUES (?1,?2,?3,?4,?5,?6)",
            params![ts, url, online, tcp, ttfb, code],
        )?;
        Ok(())
    }

    /// Save a whole scan in one transaction (fast even on slow flash storage).
    pub fn add_scans(&self, ts: i64, rows: &[(String, bool, Option<u32>, Option<u32>, Option<u16>)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare("INSERT INTO bdix_scans(ts,url,online,tcp_ms,ttfb_ms,http_code) VALUES (?1,?2,?3,?4,?5,?6)")?;
            for (url, on, tcp, ttfb, code) in rows {
                st.execute(params![ts, url, on, tcp, ttfb, code])?;
            }
        }
        tx.commit()
    }

    /// Servers that never came online since `since_ts` and were checked at least `min_checks` times
    /// (candidates for "remove dead link").
    pub fn dead_servers(&self, since_ts: i64, min_checks: u32) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT url FROM bdix_scans WHERE ts>=?1 GROUP BY url HAVING COUNT(*)>=?2 AND SUM(online)=0",
        )?;
        let rows = st.query_map(params![since_ts, min_checks], |r| r.get(0))?;
        rows.collect()
    }

    /// Add to a day's usage (accumulates).
    pub fn add_usage(&self, date: &str, network: &str, rx: u64, tx: u64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO data_usage(date,network_type,rx_bytes,tx_bytes) VALUES (?1,?2,?3,?4)
             ON CONFLICT(date,network_type) DO UPDATE SET rx_bytes=rx_bytes+?3, tx_bytes=tx_bytes+?4",
            params![date, network, rx as i64, tx as i64],
        )?;
        Ok(())
    }

    pub fn usage_between(&self, from: &str, to: &str) -> Result<Vec<(String, String, u64, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT date,network_type,rx_bytes,tx_bytes FROM data_usage WHERE date BETWEEN ?1 AND ?2 ORDER BY date",
        )?;
        let rows = st.query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64, r.get::<_, i64>(3)? as u64)))?;
        rows.collect()
    }

    pub fn set_favorite(&self, url: &str, on: bool) -> Result<()> {
        if on {
            self.conn.execute("INSERT OR IGNORE INTO favorites(url) VALUES (?1)", [url])?;
        } else {
            self.conn.execute("DELETE FROM favorites WHERE url=?1", [url])?;
        }
        Ok(())
    }

    pub fn favorites(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT url FROM favorites ORDER BY url")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    }


    // ---- server list management

    pub fn add_custom_servers(&self, ts: i64, servers: &[crate::bdix::Server]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut st = tx.prepare("INSERT OR REPLACE INTO custom_servers(url,title,cat,added_ts) VALUES (?1,?2,?3,?4)")?;
            for s in servers {
                let cat = if s.cat == crate::bdix::Category::LiveTv { "T" } else { "M" };
                st.execute(params![s.url, s.title, cat, ts])?;
            }
        }
        tx.commit()
    }

    pub fn custom_servers(&self) -> Result<Vec<crate::bdix::Server>> {
        let mut st = self.conn.prepare("SELECT title,url,cat FROM custom_servers ORDER BY added_ts, url")?;
        let rows = st.query_map([], |r| {
            let cat: String = r.get(2)?;
            Ok(crate::bdix::Server {
                title: r.get(0)?,
                url: r.get(1)?,
                cat: if cat == "T" { crate::bdix::Category::LiveTv } else { crate::bdix::Category::Media },
            })
        })?;
        rows.collect()
    }

    /// Remove servers from the visible list: custom ones are deleted, bundled/remote ones are hidden.
    pub fn remove_servers(&self, urls: &[String]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for u in urls {
            tx.execute("DELETE FROM custom_servers WHERE url=?1", [u])?;
            tx.execute("INSERT OR IGNORE INTO hidden_servers(url) VALUES (?1)", [u])?;
            tx.execute("DELETE FROM favorites WHERE url=?1", [u])?;
        }
        tx.commit()
    }

    pub fn hidden_servers(&self) -> Result<std::collections::HashSet<String>> {
        let mut st = self.conn.prepare("SELECT url FROM hidden_servers")?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.collect()
    }

    // ---- whitelist (apps the cleaner must never stop)

    pub fn set_whitelist(&self, package: &str, on: bool) -> Result<()> {
        if on {
            self.conn.execute("INSERT OR IGNORE INTO whitelist(package) VALUES (?1)", [package])?;
        } else {
            self.conn.execute("DELETE FROM whitelist WHERE package=?1", [package])?;
        }
        Ok(())
    }

    pub fn whitelist(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("SELECT package FROM whitelist ORDER BY package")?;
        let rows = st.query_map([], |r| r.get(0))?;
        rows.collect()
    }

    // ---- per-app data usage

    pub fn add_app_usage(&self, date: &str, package: &str, network: &str, rx: u64, tx: u64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_usage(date,package,network_type,rx_bytes,tx_bytes) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(date,package,network_type) DO UPDATE SET rx_bytes=rx_bytes+?4, tx_bytes=tx_bytes+?5",
            params![date, package, network, rx as i64, tx as i64],
        )?;
        Ok(())
    }

    /// Biggest data users in a date range: (package, rx+tx bytes), descending.
    pub fn top_apps(&self, from: &str, to: &str, limit: u32) -> Result<Vec<(String, u64)>> {
        let mut st = self.conn.prepare(
            "SELECT package, SUM(rx_bytes+tx_bytes) AS t FROM app_usage WHERE date BETWEEN ?1 AND ?2 GROUP BY package ORDER BY t DESC LIMIT ?3",
        )?;
        let rows = st.query_map(params![from, to, limit], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?;
        rows.collect()
    }

    /// Speed rows between two timestamps (oldest first) for analytics/reports.
    pub fn speeds_between(&self, from_ts: i64, to_ts: i64) -> Result<Vec<SpeedRow>> {
        let mut v = self.recent_speeds_range(from_ts, to_ts)?;
        v.reverse();
        Ok(v)
    }

    fn recent_speeds_range(&self, from_ts: i64, to_ts: i64) -> Result<Vec<SpeedRow>> {
        let mut st = self.conn.prepare(
            "SELECT ts,mode,network_type,isp,server,ping_ms,jitter_ms,down_mbps,up_mbps,loss_pct
             FROM speed_tests WHERE ts BETWEEN ?1 AND ?2 ORDER BY ts DESC",
        )?;
        let rows = st.query_map(params![from_ts, to_ts], |r| {
            Ok(SpeedRow {
                ts: r.get(0)?, mode: r.get(1)?, network_type: r.get(2)?, isp: r.get(3)?, server: r.get(4)?,
                ping_ms: r.get(5)?, jitter_ms: r.get(6)?, down_mbps: r.get(7)?, up_mbps: r.get(8)?, loss_pct: r.get(9)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_setting(&self, k: &str, v: &str) -> Result<()> {
        self.conn.execute("INSERT INTO settings(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2", [k, v])?;
        Ok(())
    }

    pub fn setting(&self, k: &str) -> Result<Option<String>> {
        match self.conn.query_row("SELECT value FROM settings WHERE key=?1", [k], |r| r.get(0)) {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ts: i64, mode: &str, down: f64) -> SpeedRow {
        SpeedRow { ts, mode: mode.into(), network_type: Some("wifi".into()), isp: None, server: None,
            ping_ms: Some(20.0), jitter_ms: Some(2.0), down_mbps: Some(down), up_mbps: Some(5.0), loss_pct: Some(0.0) }
    }

    #[test]
    fn speed_history_and_summary() {
        let db = Db::memory().unwrap();
        db.add_speed(&row(100, "normal", 20.0)).unwrap();
        db.add_speed(&row(200, "bdix", 80.0)).unwrap();
        db.add_speed(&row(300, "normal", 10.0)).unwrap();
        let all = db.recent_speeds(10, None).unwrap();
        assert_eq!(all.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![300, 200, 100]);
        assert_eq!(db.recent_speeds(10, Some("bdix")).unwrap().len(), 1);
        let (avg, best, worst) = db.down_summary(0).unwrap().unwrap();
        assert_eq!((best, worst), (80.0, 10.0));
        assert!((avg - 36.666).abs() < 0.01);
        assert!(db.down_summary(1000).unwrap().is_none());
    }

    #[test]
    fn dead_server_detection() {
        let db = Db::memory().unwrap();
        for t in 0..3 {
            db.add_scan(t, "http://dead", false, None, None, None).unwrap();
            db.add_scan(t, "http://flaky", t == 1, Some(9), None, None).unwrap();
        }
        db.add_scan(0, "http://new", false, None, None, None).unwrap();
        assert_eq!(db.dead_servers(0, 3).unwrap(), vec!["http://dead".to_string()]);
    }

    #[test]
    fn batch_scan_insert() {
        let db = Db::memory().unwrap();
        let rows: Vec<_> = (0..500).map(|i| (format!("http://s{i}"), i % 2 == 0, Some(5u32), None, Some(200u16))).collect();
        db.add_scans(10, &rows).unwrap();
        db.add_scans(20, &rows).unwrap();
        assert_eq!(db.dead_servers(0, 2).unwrap().len(), 250);
    }

    #[test]
    fn usage_accumulates_and_favorites_settings() {
        let db = Db::memory().unwrap();
        db.add_usage("2026-12-08", "wifi", 100, 10).unwrap();
        db.add_usage("2026-12-08", "wifi", 50, 5).unwrap();
        assert_eq!(db.usage_between("2026-12-01", "2026-12-31").unwrap(), vec![("2026-12-08".into(), "wifi".into(), 150, 15)]);
        db.set_favorite("http://a", true).unwrap();
        db.set_favorite("http://a", true).unwrap();
        assert_eq!(db.favorites().unwrap().len(), 1);
        db.set_favorite("http://a", false).unwrap();
        assert!(db.favorites().unwrap().is_empty());
        assert_eq!(db.setting("lang").unwrap(), None);
        db.set_setting("lang", "bn").unwrap();
        db.set_setting("lang", "en").unwrap();
        assert_eq!(db.setting("lang").unwrap().as_deref(), Some("en"));
    }

    #[test]
    fn migrations_are_idempotent_on_file() {
        let p = std::env::temp_dir().join(format!("nb_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        Db::open(p.to_str().unwrap()).unwrap().set_setting("a", "1").unwrap();
        let db = Db::open(p.to_str().unwrap()).unwrap(); // reopen: no re-migration error, data kept
        assert_eq!(db.setting("a").unwrap().as_deref(), Some("1"));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn server_management_whitelist_app_usage() {
        use crate::bdix::{Category, Server};
        let db = Db::memory().unwrap();
        let a = Server { title: "mine".into(), url: "http://10.9.9.9".into(), cat: Category::LiveTv };
        db.add_custom_servers(5, &[a.clone()]).unwrap();
        assert_eq!(db.custom_servers().unwrap(), vec![a]);
        db.set_favorite("http://10.9.9.9", true).unwrap();
        db.remove_servers(&["http://10.9.9.9".into(), "http://bundled".into()]).unwrap();
        assert!(db.custom_servers().unwrap().is_empty());
        assert!(db.favorites().unwrap().is_empty());
        assert_eq!(db.hidden_servers().unwrap().len(), 2);

        db.set_whitelist("com.bank", true).unwrap();
        db.set_whitelist("com.chat", true).unwrap();
        db.set_whitelist("com.bank", false).unwrap();
        assert_eq!(db.whitelist().unwrap(), vec!["com.chat".to_string()]);

        db.add_app_usage("2026-12-01", "com.a", "wifi", 100, 50).unwrap();
        db.add_app_usage("2026-12-01", "com.a", "wifi", 10, 5).unwrap();
        db.add_app_usage("2026-12-02", "com.b", "mobile", 500, 0).unwrap();
        assert_eq!(db.top_apps("2026-12-01", "2026-12-31", 5).unwrap(), vec![("com.b".into(), 500), ("com.a".into(), 165)]);
    }

    #[test]
    fn upgrade_from_v1_keeps_data() {
        // a v1 database (only the first migration applied) must upgrade in place without losing rows
        let p = std::env::temp_dir().join(format!("nb_v1_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(&format!("BEGIN; {} PRAGMA user_version = 1; COMMIT;", MIGRATIONS[0])).unwrap();
            c.execute("INSERT INTO settings(key,value) VALUES ('lang','bn')", []).unwrap();
            c.execute("INSERT INTO favorites(url) VALUES ('http://x')", []).unwrap();
        }
        let db = Db::open(p.to_str().unwrap()).unwrap();
        assert_eq!(db.setting("lang").unwrap().as_deref(), Some("bn"));
        assert_eq!(db.favorites().unwrap(), vec!["http://x".to_string()]);
        db.set_whitelist("p", true).unwrap(); // v2 tables exist now
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn speeds_between_oldest_first() {
        let db = Db::memory().unwrap();
        for t in [10, 20, 30, 40] {
            db.add_speed(&row(t, "normal", t as f64)).unwrap();
        }
        let v = db.speeds_between(15, 35).unwrap();
        assert_eq!(v.iter().map(|r| r.ts).collect::<Vec<_>>(), vec![20, 30]);
    }

}
