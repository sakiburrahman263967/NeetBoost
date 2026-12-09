use crate::{meter::Traffic, net::{Probe, Server}, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{fs, io::{BufWriter, Write}, path::Path, time::Duration};

#[derive(Debug, Deserialize, Serialize)]
pub struct SpeedRecord {
    pub mode: String,
    pub server: String,
    #[serde(default)]
    pub transport: String,
    #[serde(default)]
    pub isp: String,
    pub down: Option<f64>,
    pub up: Option<f64>,
    pub ping: Option<f64>,
    pub jitter: Option<f64>,
    pub loaded_ping: Option<f64>,
    pub failed: usize,
    pub attempts: usize,
    pub note: String,
}

pub struct Db(Connection);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        Self::from_connection(Connection::open(path)?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self> {
        conn.busy_timeout(Duration::from_secs(2))?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => tx.execute_batch(
                "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE tests (id INTEGER PRIMARY KEY, ts TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, result TEXT NOT NULL);
                 CREATE TABLE scans (id INTEGER PRIMARY KEY, ts TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, url TEXT NOT NULL, result TEXT NOT NULL);
                 CREATE INDEX scans_by_url ON scans(url, id);
                 CREATE TABLE daily (day TEXT PRIMARY KEY, rx INTEGER NOT NULL, tx INTEGER NOT NULL);
                 CREATE TABLE favorites (url TEXT PRIMARY KEY);
                 CREATE TABLE custom_servers (url TEXT PRIMARY KEY, info TEXT NOT NULL);
                 PRAGMA user_version = 1;",
            )?,
            1 | 2 => {},
            _ => return Err("This database was created by a newer NetBoost version".into()),
        }
        if version<2 {
            tx.execute_batch("CREATE TABLE app_usage(start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL,
                uid INTEGER NOT NULL, packages TEXT NOT NULL, network TEXT NOT NULL, rx INTEGER NOT NULL, tx INTEGER NOT NULL,
                PRIMARY KEY(start_ms,end_ms,uid,network));
                CREATE TABLE transport_usage(day TEXT NOT NULL,network TEXT NOT NULL,rx INTEGER NOT NULL,tx INTEGER NOT NULL,
                PRIMARY KEY(day,network));
                PRAGMA user_version=2;")?;
        }
        tx.execute_batch("CREATE INDEX IF NOT EXISTS tests_by_ts ON tests(ts)")?;
        tx.commit()?;
        Ok(Self(conn))
    }

    pub fn set(&self, key: &str, value: &str) -> Result<()> {
        self.0.execute("INSERT INTO settings VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        Ok(())
    }

    pub fn get(&self, key: &str) -> Result<Option<String>> {
        let mut statement = self.0.prepare("SELECT value FROM settings WHERE key=?1")?;
        let mut rows = statement.query([key])?;
        Ok(rows.next()?.map(|row| row.get(0)).transpose()?)
    }

    pub fn record_tests(&mut self, records: &[SpeedRecord]) -> Result<()> {
        let tx = self.0.transaction()?;
        for result in records {
            tx.execute("INSERT INTO tests(result) VALUES (?1)", [serde_json::to_string(result)?])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn history(&self, limit: i64) -> Result<Vec<(String, SpeedRecord)>> {
        let mut statement = self.0.prepare("SELECT ts, result FROM tests ORDER BY ts DESC, id DESC LIMIT ?1")?;
        let mut rows = statement.query([limit])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let raw: String = row.get(1)?;
            result.push((row.get(0)?, serde_json::from_str(&raw)?));
        }
        Ok(result)
    }

    pub fn filtered_history(&self, days: u32, mode: &str, network: &str, isp: &str) -> Result<Vec<(String, SpeedRecord)>> {
        let mut query = self.0.prepare(
            "SELECT ts, result FROM tests WHERE (?1=0 OR ts>=datetime('now', '-'||?1||' days'))
             AND (?2='' OR json_extract(result,'$.mode')=?2)
             AND (?3='' OR instr(lower(coalesce(json_extract(result,'$.transport'),'')),lower(?3))>0)
             AND (?4='' OR instr(lower(coalesce(json_extract(result,'$.isp'),'')),lower(?4))>0)
             ORDER BY ts DESC, id DESC LIMIT 200")?;
        let mut rows = query.query(params![days, mode, network, isp])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push((row.get(0)?, serde_json::from_str(&row.get::<_,String>(1)?)?));
        }
        Ok(out)
    }

    pub fn time_analysis(&self) -> Result<String> {
        let mut query = self.0.prepare(
            "SELECT CAST(strftime('%H', ts, 'localtime') AS INTEGER) / 3 AS slot,
                    avg(json_extract(result,'$.down')), count(*)
             FROM tests WHERE ts>=datetime('now','-30 days') AND json_extract(result,'$.mode')='normal'
             AND json_extract(result,'$.down') IS NOT NULL GROUP BY slot HAVING count(*)>=2
             ORDER BY avg(json_extract(result,'$.down')) DESC, slot")?;
        let rows = query.query_map([], |r| Ok((r.get::<_,u32>(0)?*3,r.get::<_,f64>(1)?,r.get::<_,u32>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.len()<2 { return Ok("Time comparison needs two measured downloads in each of two different 3-hour windows.".into()); }
        let window = |(h,mbps,n): &(u32,f64,u32)| format!("{h:02}:00–{:02}:59 · {mbps:.1} Mbps ({n} tests)",h+2);
        Ok(format!("30 DAYS · LOCAL TIME\nFastest measured window: {}\nSlowest measured window: {}",
            window(&rows[0]), window(&rows[rows.len()-1])))
    }

    pub fn import_history(&mut self, bytes: &[u8]) -> Result<usize> {
        if bytes.len()>8*1024*1024 { return Err("Backup exceeds 8 MiB".into()); }
        let records: Vec<(String,SpeedRecord)> = serde_json::from_slice(bytes)?;
        if records.len()>50_000 { return Err("Backup contains too many rows".into()); }
        let tx = self.0.transaction()?;
        let mut inserted = 0;
        for (date,r) in records.into_iter().rev() {
            let valid_date: bool = tx.query_row("SELECT coalesce(strftime('%Y-%m-%d %H:%M:%S',?1,'+0 seconds')=?1,0)",[&date],|row| row.get(0))?;
            if !valid_date || !matches!(r.mode.as_str(),"normal"|"bdix") || crate::net::endpoint(&r.server).is_err()
                || r.failed>r.attempts || r.note.len()>4096 || r.isp.len()>256 || r.transport.len()>128
                || [r.down,r.up,r.ping,r.jitter,r.loaded_ping].into_iter().flatten().any(|n| !n.is_finite() || n<0.0) {
                return Err("Invalid speed record in backup".into());
            }
            let raw=serde_json::to_string(&r)?;
            // Compare normalized records so backups made before network labels were added also deduplicate.
            let mut query=tx.prepare("SELECT result FROM tests WHERE ts=?1")?;
            let known=query.query_map([&date],|row|row.get::<_,String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut exists=false;
            for value in known {
                if serde_json::to_string(&serde_json::from_str::<SpeedRecord>(&value)?)? == raw { exists=true; break; }
            }
            if !exists { inserted+=tx.execute("INSERT INTO tests(ts,result) VALUES (?1,?2)",params![date,raw])?; }
        }
        tx.commit()?;
        Ok(inserted)
    }

    pub fn server_history(&self, url: &str) -> Result<Vec<(String, bool)>> {
        let mut q=self.0.prepare("SELECT ts,json_extract(result,'$.reachable') FROM scans WHERE url=?1 ORDER BY id DESC LIMIT 12")?;
        let rows=q.query_map([url], |r| Ok((r.get(0)?,r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn stale_servers(&self) -> Result<Vec<String>> {
        let mut q=self.0.prepare("SELECT url FROM scans GROUP BY url HAVING
            max(CASE WHEN json_extract(result,'$.reachable') THEN ts ELSE '' END)<datetime('now','-7 days')
            AND min(CASE WHEN NOT json_extract(result,'$.reachable') THEN ts END)<=datetime('now','-7 days')
            AND max(ts)>=datetime('now','-1 day')
            AND count(DISTINCT CASE WHEN NOT json_extract(result,'$.reachable') AND ts>=date('now','-7 days') THEN date(ts) END)>=7")?;
        let rows=q.query_map([],|r|r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn monthly_downloads(&self) -> Result<Vec<(String, f64)>> {
        let mut statement = self.0.prepare(
            "SELECT ts, result FROM tests WHERE ts >= datetime('now', '-30 days') ORDER BY id",
        )?;
        let mut rows = statement.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let raw: String = row.get(1)?;
            let record: SpeedRecord = serde_json::from_str(&raw)?;
            if let Some(speed) = record.down.filter(|_| record.mode == "normal") {
                result.push((row.get(0)?, speed));
            }
        }
        Ok(result)
    }

    pub fn export_history(&self, dir: &Path) -> Result<()> {
        let results = self.history(-1)?;
        let temp = dir.join("speed-history.json.tmp");
        fs::write(&temp, serde_json::to_vec_pretty(&results)?)?;
        fs::rename(temp, dir.join("speed-history.json"))?;

        let temp = dir.join("speed-history.csv.tmp");
        let mut file = BufWriter::new(fs::File::create(&temp)?);
        writeln!(file, "timestamp_utc,mode,server,download_mbps,upload_mbps,tcp_ping_ms,tcp_jitter_ms,loaded_tcp_ms,failed,attempts")?;
        let number = |value: Option<f64>| value.map(|value| value.to_string()).unwrap_or_default();
        for (date, result) in results {
            writeln!(file, "{},{},{},{},{},{},{},{},{},{}",
                csv_text(&date), csv_text(&result.mode), csv_text(&result.server), number(result.down),
                number(result.up), number(result.ping), number(result.jitter), number(result.loaded_ping),
                result.failed, result.attempts)?;
        }
        file.flush()?;
        fs::rename(temp, dir.join("speed-history.csv"))?;
        Ok(())
    }

    pub fn record_scans(&mut self, results: &[Probe]) -> Result<()> {
        let tx = self.0.transaction()?;
        for result in results {
            tx.execute("INSERT INTO scans(url, result) VALUES (?1, ?2)",
                params![result.url, serde_json::to_string(result)?])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn usage_window(&self, days:u32, from:&str, until:&str) -> Result<(i64,i64)> {
        if days>0 {
            let end:i64=self.0.query_row("SELECT CAST(strftime('%s','now') AS INTEGER)*1000",[],|r|r.get(0))?;
            return Ok((end-i64::from(days.clamp(1,30))*86_400_000,end));
        }
        self.0.query_row("SELECT unixepoch(?1,'utc')*1000,
              min(unixepoch(?2,'+1 day','utc'),unixepoch())*1000
              WHERE date(?1,'+0 days')=?1 AND date(?2,'+0 days')=?2 AND ?1<=?2
              AND ?2<=date('now','localtime') AND julianday(?2)-julianday(?1)<366",
              params![from,until], |r|Ok((r.get(0)?,r.get(1)?)))
            .map_err(|_|"Enter a valid local date range of up to 366 days, ending today or earlier".into())
    }

    pub fn cache_app_usage(&mut self, start:i64,end:i64,apps:&[crate::platform::AppTraffic]) -> Result<()> {
        let tx=self.0.transaction()?;
        tx.execute("DELETE FROM app_usage WHERE start_ms=?1 AND end_ms=?2",params![start,end])?;
        for app in apps {
            for (name,value) in [("wifi",Some(app.wifi)),("mobile",app.mobile)] {
                if let Some(traffic)=value {
                    tx.execute("INSERT INTO app_usage VALUES(?1,?2,?3,?4,?5,?6,?7)",
                        params![start,end,app.uid,app.packages.join(", "),name,i64::try_from(traffic.rx)?,i64::try_from(traffic.tx)?])?;
                }
            }
        }
        tx.execute("DELETE FROM app_usage WHERE (start_ms,end_ms) NOT IN
            (SELECT DISTINCT start_ms,end_ms FROM app_usage ORDER BY end_ms DESC,start_ms DESC LIMIT 24)",[])?;
        tx.commit()?;
        Ok(())
    }

    pub fn transport_days(&mut self, rows:&[(String,String,i64,i64)]) -> Result<String> {
        let tx=self.0.transaction()?;
        for (day,network,rx,sent) in rows {
            if *rx<0 || *sent<0 {continue;}
            tx.execute("INSERT OR REPLACE INTO transport_usage VALUES(?1,?2,?3,?4)",params![day,network,rx,sent])?;
        }
        let mut lines=Vec::new();
        for days in [1,7,30] {
            let mut q=tx.prepare("SELECT network,sum(rx),sum(tx),count(*) FROM transport_usage
                WHERE day BETWEEN date('now','localtime',?1) AND date('now','localtime') GROUP BY network ORDER BY network")?;
            let rows=q.query_map([format!("-{} days",days-1)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,u32>(3)?)))?;
            for row in rows {
                let (network,rx,sent,n)=row?;
                lines.push(format!("{days}d {network} · ↓ {:.1} / ↑ {:.1} MB · {n} days reported",rx as f64/1e6,sent as f64/1e6));
            }
        }
        tx.commit()?;
        Ok(lines.join("\n"))
    }

    pub fn add_usage(&self, bytes: Traffic) -> Result<()> {
        self.0.execute(
            "INSERT INTO daily VALUES (date('now', 'localtime'), ?1, ?2)
             ON CONFLICT(day) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx",
            params![i64::try_from(bytes.rx)?, i64::try_from(bytes.tx)?],
        )?;
        Ok(())
    }

    pub fn usage(&self, days: i32) -> Result<Traffic> {
        if !(1..=366).contains(&days) {
            return Err("Usage window outside supported range".into());
        }
        let (rx, tx): (i64, i64) = self.0.query_row(
            "SELECT COALESCE(SUM(rx),0), COALESCE(SUM(tx),0) FROM daily
             WHERE day >= date('now', 'localtime', ?1)",
            [format!("-{} days", days - 1)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(Traffic { rx: u64::try_from(rx)?, tx: u64::try_from(tx)? })
    }

    pub fn favorite(&self, url: &str, enabled: bool) -> Result<()> {
        if enabled {
            self.0.execute("INSERT OR IGNORE INTO favorites VALUES (?1)", [url])?;
        } else {
            self.0.execute("DELETE FROM favorites WHERE url=?1", [url])?;
        }
        Ok(())
    }

    pub fn favorites(&self) -> Result<Vec<String>> {
        let mut statement = self.0.prepare("SELECT url FROM favorites")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_servers(&mut self, servers: &[Server]) -> Result<()> {
        let tx = self.0.transaction()?;
        for server in servers {
            tx.execute(
                "INSERT INTO custom_servers VALUES (?1, ?2) ON CONFLICT(url) DO UPDATE SET info=excluded.info",
                params![server.url, serde_json::to_string(server)?],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn custom_servers(&self) -> Result<Vec<Server>> {
        let mut statement = self.0.prepare("SELECT info FROM custom_servers ORDER BY url")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }
}

fn csv_text(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_keeps_legacy_results_and_import_is_atomic() {
        let conn=Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE tests(id INTEGER PRIMARY KEY, ts TEXT NOT NULL,result TEXT NOT NULL);
            PRAGMA user_version=1;").unwrap();
        let old=serde_json::json!({"mode":"normal","server":"https://example.org/file","down":42.0,
            "up":null,"ping":null,"jitter":null,"loaded_ping":null,"failed":0,"attempts":0,"note":""});
        let date="2026-01-01 00:00:00";
        conn.execute("INSERT INTO tests(ts,result) VALUES (?1,?2)",params![date,old.to_string()]).unwrap();
        let mut db=Db::from_connection(conn).unwrap();
        let duplicate=serde_json::json!([[date,old.clone()]]);
        assert_eq!(db.import_history(&serde_json::to_vec(&duplicate).unwrap()).unwrap(),0);
        let bad=serde_json::json!([["invalid timestamp",old.clone()],["2026-01-02 00:00:00",old]]);
        assert!(db.import_history(&serde_json::to_vec(&bad).unwrap()).is_err());
        assert_eq!(db.history(-1).unwrap().len(),1);
        assert!(db.filtered_history(0,"bdix","","").unwrap().is_empty());
        assert_eq!(db.filtered_history(0,"normal","","").unwrap().len(),1);
    }

    #[test]
    fn migrations_and_usage() {
        let db = Db::from_connection(Connection::open_in_memory().unwrap()).unwrap();
        db.set("lite", "1").unwrap();
        assert_eq!(db.get("lite").unwrap().as_deref(), Some("1"));
        db.add_usage(Traffic { rx: 25, tx: 10 }).unwrap();
        db.add_usage(Traffic { rx: 5, tx: 5 }).unwrap();
        assert_eq!(db.usage(1).unwrap(), Traffic { rx: 30, tx: 15 });
        db.favorite("http://example.org/", true).unwrap();
        assert_eq!(db.favorites().unwrap(), ["http://example.org/"]);
    }
}
