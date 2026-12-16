//! Persistent heart-rate history.
//!
//! Mirrors the Windows/NTPods schema in a dedicated SQLite database:
//! `$XDG_DATA_HOME/librepods/heart-rate.sqlite3` (usually
//! `~/.local/share/librepods/heart-rate.sqlite3`).
//!
//! - `sessions`: one row per monitoring run, with the AirPods address, Unix ms
//!   of the first reading, and when monitoring stopped (NULL while open or if
//!   the app exited mid-run).
//! - `samples`: every validated reading with Unix ms, BPM, and the sensor's
//!   confidence byte.
//!
//! Writes go through a channel to one writer thread so the UI and Bluetooth
//! event loop never wait on disk. If the database cannot be opened, history is
//! disabled and heart-rate monitoring keeps working normally.

use crate::bluetooth::heart_rate::HrSample;
use rusqlite::{Connection, OpenFlags, params};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};
use log::{error, warn};

const SCHEMA_VERSION: i32 = 1;
/// Maximum number of history sessions offered in the picker.
pub const MAX_SESSIONS: usize = 50;

enum Event {
    Sample {
        device: String,
        ts_ms: i64,
        bpm: u16,
        confidence: u8,
    },
    EndSession {
        ts_ms: i64,
    },
}

/// One timestamped reading used by the live and history graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeartRatePoint {
    pub ts_ms: i64,
    pub bpm: u16,
}

/// Summary of one persisted monitoring session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartRateSession {
    pub id: i64,
    pub device: String,
    pub started_at_ms: i64,
    /// Effective end time (last reading for a session left open).
    pub ended_at_ms: i64,
    pub count: u32,
    pub min_bpm: u16,
    pub avg_bpm: u16,
    pub max_bpm: u16,
}

/// One raw reading loaded for CSV export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartRateRecord {
    pub ts_ms: i64,
    pub session_id: i64,
    pub device: String,
    pub bpm: u16,
    pub confidence: u8,
}

/// Result of writing an export file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeartRateExport {
    pub path: PathBuf,
    pub rows: usize,
}

pub fn get_heart_rate_db_path() -> PathBuf {
    let data_dir = std::env::var("XDG_DATA_HOME")
        .unwrap_or_else(|_| format!("{}/.local/share", std::env::var("HOME").unwrap_or_default()));
    PathBuf::from(data_dir)
        .join("librepods")
        .join("heart-rate.sqlite3")
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Handle to the background writer thread.
pub struct HeartRateStore {
    tx: Option<Sender<Event>>,
    writer: Option<JoinHandle<()>>,
}

impl HeartRateStore {
    pub fn open() -> Self {
        Self::open_at(get_heart_rate_db_path())
    }

    pub fn open_at(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            error!(
                "Could not create heart-rate history directory {}: {} — history disabled",
                parent.display(),
                e
            );
            return Self { tx: None, writer: None };
        }
        let conn = match Connection::open(&path).and_then(|c| init(&c).map(|_| c)) {
            Ok(conn) => conn,
            Err(e) => {
                error!(
                    "Could not open heart-rate history {}: {} — history disabled",
                    path.display(),
                    e
                );
                return Self { tx: None, writer: None };
            }
        };
        log::info!("Heart-rate history enabled at {}", path.display());
        let (tx, rx) = mpsc::channel::<Event>();
        let writer = thread::Builder::new()
            .name("librepods-hr-history".to_string())
            .spawn(move || writer_loop(conn, rx))
            .ok();
        if writer.is_none() {
            error!("Could not start heart-rate history writer; history disabled");
            return Self { tx: None, writer: None };
        }
        Self { tx: Some(tx), writer }
    }

    /// Record one validated reading.
    pub fn record(&self, device: &str, ts_ms: i64, sample: HrSample) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Event::Sample {
                device: device.to_string(),
                ts_ms,
                bpm: sample.bpm,
                confidence: sample.confidence,
            });
        }
    }

    /// Close the current monitoring session, if one is open.
    pub fn end_session(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Event::EndSession { ts_ms: now_ms() });
        }
    }
}

impl Drop for HeartRateStore {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(Event::EndSession { ts_ms: now_ms() });
            drop(tx);
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

fn init(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "busy_timeout", 5_000)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sessions (
             id          INTEGER PRIMARY KEY,
             device      TEXT    NOT NULL,          -- AirPods address, aa:bb:cc:dd:ee:ff
             started_at  INTEGER NOT NULL,          -- Unix ms of the first reading
             ended_at    INTEGER                    -- Unix ms; NULL if open / app died
         );
         CREATE TABLE IF NOT EXISTS samples (
             id          INTEGER PRIMARY KEY,
             session_id  INTEGER NOT NULL REFERENCES sessions(id),
             ts          INTEGER NOT NULL,          -- Unix ms
             bpm         INTEGER NOT NULL,
             confidence  INTEGER NOT NULL           -- payload[2]; >= 128 = locked
         );
         CREATE INDEX IF NOT EXISTS samples_ts      ON samples(ts);
         CREATE INDEX IF NOT EXISTS samples_session ON samples(session_id);",
    )?;
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

fn writer_loop(conn: Connection, rx: mpsc::Receiver<Event>) {
    // (session id, device) of the currently open session.
    let mut open: Option<(i64, String)> = None;
    for event in rx {
        let result: rusqlite::Result<()> = (|| {
            match event {
                Event::Sample {
                    device,
                    ts_ms,
                    bpm,
                    confidence,
                } => {
                    // A different pair of AirPods starts its own session.
                    if let Some((id, open_device)) = &open
                        && open_device != &device
                    {
                        conn.execute(
                            "UPDATE sessions SET ended_at = ?1 WHERE id = ?2",
                            params![ts_ms, id],
                        )?;
                        open = None;
                    }
                    let session_id = match &open {
                        Some((id, _)) => *id,
                        None => {
                            conn.execute(
                                "INSERT INTO sessions (device, started_at) VALUES (?1, ?2)",
                                params![device, ts_ms],
                            )?;
                            let id = conn.last_insert_rowid();
                            open = Some((id, device));
                            id
                        }
                    };
                    conn.execute(
                        "INSERT INTO samples (session_id, ts, bpm, confidence) VALUES (?1, ?2, ?3, ?4)",
                        params![session_id, ts_ms, bpm, confidence],
                    )?;
                }
                Event::EndSession { ts_ms } => {
                    if let Some((id, _)) = open.take() {
                        conn.execute(
                            "UPDATE sessions SET ended_at = ?1 WHERE id = ?2",
                            params![ts_ms, id],
                        )?;
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            warn!("Heart-rate history write failed: {}", e);
        }
    }
    // Channel closed without an explicit end event: close any open session.
    if let Some((id, _)) = open.take() {
        let _ = conn.execute(
            "UPDATE sessions SET ended_at = ?1 WHERE id = ?2",
            params![now_ms(), id],
        );
    }
}

fn open_reader(path: &Path) -> Option<Connection> {
    if !path.exists() {
        return None;
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(2));
    Some(conn)
}

/// Most recent sessions that have readings, newest first.
pub fn load_sessions(limit: usize) -> Vec<HeartRateSession> {
    load_sessions_at(&get_heart_rate_db_path(), limit)
}

pub fn load_sessions_at(path: &Path, limit: usize) -> Vec<HeartRateSession> {
    let Some(conn) = open_reader(path) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT s.id, s.device, s.started_at, COALESCE(s.ended_at, MAX(x.ts)),
                COUNT(x.id), MIN(x.bpm), AVG(x.bpm), MAX(x.bpm)
         FROM sessions s JOIN samples x ON x.session_id = s.id
         GROUP BY s.id
         ORDER BY s.started_at DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map(params![limit as i64], |row| {
        let avg: f64 = row.get(6)?;
        Ok(HeartRateSession {
            id: row.get(0)?,
            device: row.get(1)?,
            started_at_ms: row.get(2)?,
            ended_at_ms: row.get(3)?,
            count: row.get::<_, i64>(4)?.max(0) as u32,
            min_bpm: row.get::<_, i64>(5)?.clamp(0, u16::MAX as i64) as u16,
            avg_bpm: avg.round().clamp(0.0, u16::MAX as f64) as u16,
            max_bpm: row.get::<_, i64>(7)?.clamp(0, u16::MAX as i64) as u16,
        })
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(e) => {
            warn!("Could not read heart-rate history sessions: {}", e);
            Vec::new()
        }
    }
}

/// Every reading of one session, oldest first.
pub fn load_session_samples(session_id: i64) -> Vec<HeartRatePoint> {
    load_session_samples_at(&get_heart_rate_db_path(), session_id)
}

pub fn load_session_samples_at(path: &Path, session_id: i64) -> Vec<HeartRatePoint> {
    let Some(conn) = open_reader(path) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT ts, bpm FROM samples WHERE session_id = ?1 ORDER BY ts, id",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map(params![session_id], |row| {
        Ok(HeartRatePoint {
            ts_ms: row.get::<_, i64>(0)?,
            bpm: row.get::<_, i64>(1)?.clamp(0, u16::MAX as i64) as u16,
        })
    });
    match rows {
        Ok(rows) => rows.filter_map(Result::ok).collect(),
        Err(e) => {
            warn!("Could not read heart-rate history samples: {}", e);
            Vec::new()
        }
    }
}

/// Earliest and latest persisted sample timestamps, if any.
pub fn time_bounds() -> Option<(i64, i64)> {
    time_bounds_at(&get_heart_rate_db_path())
}

pub fn time_bounds_at(path: &Path) -> Option<(i64, i64)> {
    let conn = open_reader(path)?;
    let (start, end): (Option<i64>, Option<i64>) = conn
        .query_row("SELECT MIN(ts), MAX(ts) FROM samples", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .ok()?;
    Some((start?, end?))
}

/// All readings whose timestamp falls in the inclusive range, oldest first.
/// `from_ms` / `to_ms` can be omitted to leave that side unbounded.
pub fn load_records(from_ms: Option<i64>, to_ms: Option<i64>) -> Result<Vec<HeartRateRecord>, String> {
    load_records_at(
        &get_heart_rate_db_path(),
        from_ms.unwrap_or(i64::MIN),
        to_ms.unwrap_or(i64::MAX),
    )
}

pub fn load_records_at(
    path: &Path,
    from_ms: i64,
    to_ms: i64,
) -> Result<Vec<HeartRateRecord>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Could not open heart-rate history: {e}"))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|e| format!("Could not read heart-rate history: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT x.ts, x.session_id, s.device, x.bpm, x.confidence
             FROM samples x JOIN sessions s ON s.id = x.session_id
             WHERE x.ts >= ?1 AND x.ts <= ?2
             ORDER BY x.ts, x.id",
        )
        .map_err(|e| format!("Could not read heart-rate history: {e}"))?;
    let rows = stmt
        .query_map(params![from_ms, to_ms], |row| {
            Ok(HeartRateRecord {
                ts_ms: row.get(0)?,
                session_id: row.get(1)?,
                device: row.get(2)?,
                bpm: row.get::<_, i64>(3)?.clamp(0, u16::MAX as i64) as u16,
                confidence: row.get::<_, i64>(4)?.clamp(0, u8::MAX as i64) as u8,
            })
        })
        .map_err(|e| format!("Could not read heart-rate history: {e}"))?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| format!("Could not read heart-rate history: {e}"))
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// Builds the CSV document for exported readings.
pub fn records_to_csv(records: &[HeartRateRecord]) -> String {
    let mut out = String::from("timestamp_local,unix_ms,session_id,device,bpm,confidence\n");
    for record in records {
        out.push_str(&csv_field(&crate::utils::format_local_datetime_seconds(record.ts_ms)));
        out.push(',');
        out.push_str(&record.ts_ms.to_string());
        out.push(',');
        out.push_str(&record.session_id.to_string());
        out.push(',');
        out.push_str(&csv_field(&record.device));
        out.push(',');
        out.push_str(&record.bpm.to_string());
        out.push(',');
        out.push_str(&record.confidence.to_string());
        out.push('\n');
    }
    out
}

fn export_path_in(dir: &Path) -> PathBuf {
    let stamp = crate::utils::format_local_file_stamp(now_ms());
    let base = format!("librepods-heart-rate-{stamp}");
    let mut path = dir.join(format!("{base}.csv"));
    let mut suffix = 1;
    while path.exists() {
        path = dir.join(format!("{base}-{suffix}.csv"));
        suffix += 1;
    }
    path
}

/// Writes readings in the selected range to a timestamped CSV in Downloads.
pub fn export_csv(
    from_ms: Option<i64>,
    to_ms: Option<i64>,
) -> Result<HeartRateExport, String> {
    let records = load_records(from_ms, to_ms)?;
    if records.is_empty() {
        return Err("No heart-rate readings in the selected time range.".to_string());
    }
    let dir = crate::utils::get_download_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create export folder {}: {e}", dir.display()))?;
    let path = export_path_in(&dir);
    std::fs::write(&path, records_to_csv(&records))
        .map_err(|e| format!("Could not write CSV file {}: {e}", path.display()))?;
    Ok(HeartRateExport {
        path,
        rows: records.len(),
    })
}

/// Average a long session into at most `max_points` buckets for drawing while
/// keeping each bucket's middle timestamp.
pub fn downsample(points: &[HeartRatePoint], max_points: usize) -> Vec<HeartRatePoint> {
    if points.len() <= max_points || max_points < 2 {
        return points.to_vec();
    }
    let mut result = Vec::with_capacity(max_points);
    for bucket in 0..max_points {
        let from = bucket * points.len() / max_points;
        let to = (bucket + 1) * points.len() / max_points;
        if to <= from {
            continue;
        }
        let slice = &points[from..to];
        let avg = slice.iter().map(|p| p.bpm as u32).sum::<u32>() as f64 / slice.len() as f64;
        result.push(HeartRatePoint {
            ts_ms: slice[slice.len() / 2].ts_ms,
            bpm: avg.round() as u16,
        });
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "librepods-hr-test-{}-{}-{}.sqlite3",
            std::process::id(),
            name,
            nanos
        ))
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn samples_persist_and_sessions_close() {
        let path = temp_db_path("session");
        let store = HeartRateStore::open_at(&path);
        store.record(
            "AA:BB:CC:DD:EE:FF",
            1_700_000_000_000,
            HrSample { bpm: 72, confidence: 180 },
        );
        store.record(
            "AA:BB:CC:DD:EE:FF",
            1_700_000_001_000,
            HrSample { bpm: 75, confidence: 190 },
        );
        store.end_session();
        // Dropping joins the writer thread, so the DB is complete and closed.
        drop(store);

        let sessions = load_sessions_at(&path, 10);
        assert_eq!(sessions.len(), 1);
        let session = &sessions[0];
        assert_eq!(session.device, "AA:BB:CC:DD:EE:FF");
        assert_eq!(session.started_at_ms, 1_700_000_000_000);
        assert_eq!(session.count, 2);
        assert_eq!(session.min_bpm, 72);
        assert_eq!(session.avg_bpm, 74);
        assert_eq!(session.max_bpm, 75);
        assert!(session.ended_at_ms >= session.started_at_ms);

        let samples = load_session_samples_at(&path, session.id);
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].bpm, 72);
        assert_eq!(samples[1].bpm, 75);
        cleanup(&path);
    }

    #[test]
    fn a_different_device_starts_a_new_session() {
        let path = temp_db_path("devices");
        let store = HeartRateStore::open_at(&path);
        store.record(
            "AA:AA:AA:AA:AA:AA",
            1_000,
            HrSample { bpm: 70, confidence: 160 },
        );
        store.record(
            "BB:BB:BB:BB:BB:BB",
            2_000,
            HrSample { bpm: 90, confidence: 200 },
        );
        drop(store);

        let sessions = load_sessions_at(&path, 10);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].device, "BB:BB:BB:BB:BB:BB");
        assert_eq!(sessions[1].device, "AA:AA:AA:AA:AA:AA");
        assert!(sessions[1].ended_at_ms >= 1_000);
        cleanup(&path);
    }

    #[test]
    fn open_sessions_report_last_sample_as_end() {
        let path = temp_db_path("open");
        // Simulate a session left open by a crash: ended_at stays NULL.
        let conn = Connection::open(&path).unwrap();
        init(&conn).unwrap();
        conn.execute(
            "INSERT INTO sessions (device, started_at) VALUES (?1, ?2)",
            params!["AA:BB:CC:DD:EE:FF", 5_000_i64],
        )
        .unwrap();
        let session_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO samples (session_id, ts, bpm, confidence) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, 5_000_i64, 68_i64, 170_i64],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO samples (session_id, ts, bpm, confidence) VALUES (?1, ?2, ?3, ?4)",
            params![session_id, 6_000_i64, 69_i64, 171_i64],
        )
        .unwrap();
        drop(conn);

        let sessions = load_sessions_at(&path, 10);
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].ended_at_ms, 6_000);
        cleanup(&path);
    }

    #[test]
    fn loads_records_in_inclusive_time_range_and_builds_csv() {
        let path = temp_db_path("export");
        let store = HeartRateStore::open_at(&path);
        store.record(
            "AA:BB:CC:DD:EE:FF",
            1_700_000_000_000,
            HrSample { bpm: 70, confidence: 160 },
        );
        store.record(
            "AA:BB:CC:DD:EE:FF",
            1_700_000_001_000,
            HrSample { bpm: 75, confidence: 190 },
        );
        store.record(
            "AA:BB:CC:DD:EE:FF",
            1_700_000_002_000,
            HrSample { bpm: 80, confidence: 220 },
        );
        drop(store);

        assert_eq!(
            time_bounds_at(&path),
            Some((1_700_000_000_000, 1_700_000_002_000))
        );
        let rows = load_records_at(&path, 1_700_000_001_000, 1_700_000_002_000).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].bpm, 75);
        assert_eq!(rows[0].confidence, 190);
        assert_eq!(rows[0].device, "AA:BB:CC:DD:EE:FF");
        assert_eq!(rows[1].bpm, 80);
        assert!(rows[0].session_id > 0);

        let csv = records_to_csv(&rows);
        let lines: Vec<_> = csv.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(
            lines[0],
            "timestamp_local,unix_ms,session_id,device,bpm,confidence"
        );
        assert!(lines[1].contains(",1700000001000,"));
        assert!(lines[1].ends_with(",AA:BB:CC:DD:EE:FF,75,190"));
        assert!(load_records_at(&path, 1_800_000_000_000, 1_800_000_001_000)
            .unwrap()
            .is_empty());
        assert_eq!(load_records_at(&temp_db_path("missing"), 0, 1).unwrap(), Vec::new());
        cleanup(&path);
    }

    #[test]
    fn csv_escapes_special_characters() {
        let records = vec![HeartRateRecord {
            ts_ms: 1_700_000_000_000,
            session_id: 3,
            device: "AA,\"BB\"\nCC".to_string(),
            bpm: 72,
            confidence: 200,
        }];
        let csv = records_to_csv(&records);
        let mut lines = csv.lines();
        assert_eq!(
            lines.next(),
            Some("timestamp_local,unix_ms,session_id,device,bpm,confidence")
        );
        assert!(csv.contains(",\"AA,\"\"BB\"\"\nCC\",72,200\n"));
    }

    #[test]
    fn downsample_averages_buckets() {
        let points: Vec<_> = (0..10)
            .map(|i| HeartRatePoint { ts_ms: i * 1000, bpm: 60 + i as u16 })
            .collect();
        let reduced = downsample(&points, 5);
        assert_eq!(reduced.len(), 5);
        assert_eq!(reduced[0].bpm, 61); // avg of 60 and 61 rounds to 61
        assert_eq!(reduced[4].bpm, 69); // avg of 68 and 69 rounds to 69
    }
}
