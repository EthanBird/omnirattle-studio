//! Read the official 0.8.1 session store and JSONL history. Never print proxy tokens.
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Duration, Utc};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

thread_local! {
    // Reuse only the SQLite handle. Each operation obtains a new transaction
    // and reads the current JSON, including changes made by the official CLI.
    static LOCK_DB: RefCell<Option<(PathBuf,Connection)>> = const { RefCell::new(None) };
}

pub struct Store {
    pub path: PathBuf,
    pub history: PathBuf,
}

pub fn valid_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && !name.contains(['/', '\\', ':', '\0', '\n', '\r'])
            && !matches!(name, "." | ".."),
        "Invalid session name."
    );
    Ok(())
}

pub fn fresh(s: &Value) -> bool {
    s["token"].as_str().is_some_and(|x| !x.is_empty())
        && s["token_expires_at"]
            .as_str()
            .and_then(|v| DateTime::parse_from_rfc3339(v).ok())
            .is_some_and(|when| when > Utc::now() + Duration::minutes(5))
}

// Locate a short, unfiltered tail without deserializing old cells or image data.
fn seek_tail(file: &mut fs::File, mut count: usize) -> Result<()> {
    let mut pos = file.metadata()?.len();
    let mut buf = [0u8; 16384];
    let mut nonempty = false;
    while pos > 0 {
        let n = pos.min(buf.len() as u64) as usize;
        pos -= n as u64;
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut buf[..n])?;
        for i in (0..n).rev() {
            if buf[i] == b'\n' && nonempty {
                count -= 1;
                if count == 0 {
                    file.seek(SeekFrom::Start(pos + i as u64 + 1))?;
                    return Ok(());
                }
                nonempty = false;
            } else if !buf[i].is_ascii_whitespace() {
                nonempty = true;
            }
        }
    }
    file.rewind()?;
    Ok(())
}

impl Store {
    pub fn new(config: Option<PathBuf>) -> Result<Self> {
        let base = std::env::home_dir()
            .context("Cannot locate home directory")?
            .join(".config/colab-cli");
        Ok(Self {
            path: config.unwrap_or_else(|| base.join("sessions.json")),
            history: base.join("history"),
        })
    }

    // filelock.ReadWriteLock uses SQLite transactions on <sessions.json>.lock.
    fn locked<T>(&self, write: bool, body: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".lock");
        let path = PathBuf::from(name);
        LOCK_DB.with_borrow_mut(|slot| {
            if slot.as_ref().is_none_or(|(prior, _)| prior != &path) {
                let db = Connection::open(&path)?;
                db.busy_timeout(std::time::Duration::from_secs(5))?;
                *slot = Some((path, db));
            }
            let db = &mut slot.as_mut().unwrap().1;
            let mode = if write {
                rusqlite::TransactionBehavior::Exclusive
            } else {
                rusqlite::TransactionBehavior::Deferred
            };
            let tx = db.transaction_with_behavior(mode)?;
            if !write {
                tx.execute_batch("SELECT name FROM sqlite_master LIMIT 1;")?;
            }
            let mode: String = tx.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
            ensure!(mode != "wal", "Unsafe session lock mode (WAL)");
            let result = body();
            tx.rollback()?;
            result
        })
    }

    fn read_unlocked(&self) -> Result<Value> {
        let data = fs::read(&self.path).context("Cannot read session state")?;
        let value: Value = serde_json::from_slice(&data)
            .map_err(|_| anyhow::anyhow!("Invalid session JSON. The file was left untouched."))?;
        ensure!(value.is_object(), "Expected a map of Colab sessions");
        Ok(value)
    }

    pub fn read(&self) -> Result<Value> {
        if !self.path.try_exists()? {
            return Ok(json!({}));
        }
        self.locked(false, || self.read_unlocked())
    }

    // Merge only fields owned by this command. A concurrent logout, stop or
    // token refresh must never be undone by a late execution callback.
    pub fn update(
        &self,
        name: &str,
        before: &Value,
        edit: impl FnOnce(&mut Value) -> Result<()>,
    ) -> Result<()> {
        self.locked(true, || {
            let mut data = self.read_unlocked()?;
            let entry = data
                .get_mut(name)
                .context("Session removed during execution")?;
            ensure!(
                entry.is_object() && entry["endpoint"] == before["endpoint"],
                "Session was replaced"
            );
            // Upstream stores the last execution at second precision. Several
            // short calls can produce exactly the same state. Keep the file
            // intact in this case, while still logging every execution.
            let previous = entry.clone();
            edit(entry)?;
            if *entry == previous {
                return Ok(());
            }
            let mut tmp = NamedTempFile::new_in(
                self.path
                    .parent()
                    .context("Missing configuration directory")?,
            )?;
            tmp.write_all(&serde_json::to_vec_pretty(&data)?)?;
            tmp.as_file_mut().sync_all()?;
            tmp.persist(&self.path).map_err(|e| e.error)?;
            Ok(())
        })
    }

    pub fn event(&self, name: &str, kind: &str, mut data: Value) -> Result<()> {
        valid_name(name)?;
        fs::create_dir_all(&self.history)?;
        data["timestamp"] = json!(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, false));
        data["event_type"] = json!(kind);
        let mut opt = OpenOptions::new();
        opt.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opt.mode(0o600);
        }
        let mut line = serde_json::to_vec(&data)?;
        line.push(b'\n');
        opt.open(self.history.join(format!("{name}.jsonl")))?
            .write_all(&line)?;
        Ok(())
    }

    pub fn show(&self, status: bool, name: Option<&str>) -> Result<()> {
        let map = self.read()?;
        eprintln!("[fastcolab] Local snapshot only. Server state may differ.");
        if let Some(n) = name {
            ensure!(map.get(n).is_some(), "Session '{n}' not found.");
        }
        if map.as_object().unwrap().is_empty() {
            println!("[colab] No active sessions.");
        }
        for (key, s) in map.as_object().unwrap() {
            if name.is_some_and(|n| n != key) {
                continue;
            }
            let hardware = match s["accelerator"].as_str() {
                None | Some("NONE") => "CPU",
                Some(v) => v,
            };
            let shape = if s["machine_shape"] == "HIGH_RAM" || s["machine_shape"] == 1 {
                "High-RAM"
            } else {
                "Standard"
            };
            let variant = s["variant"].as_str().unwrap_or("DEFAULT");
            let endpoint = s["endpoint"].as_str().context("Missing runtime endpoint")?;
            let mut line = format!(
                "[{key}] {endpoint} | Hardware: {hardware} | Shape: {shape} | Variant: {variant}"
            );
            if status {
                let label = if let Some(v) = s["running"].as_str() {
                    format!("BUSY ({v})")
                } else {
                    "IDLE".into()
                };
                line.push_str(&format!(" | Status: {label}"));
            }
            println!("{line}");
            if status
                && let Some(exec) = s["last_execution"].as_array()
                && exec.len() >= 3
            {
                let suffix = exec[1]
                    .as_str()
                    .map(|v| format!(" | Cell: {v}"))
                    .unwrap_or_default();
                println!(
                    "  Last Execution: {}{suffix} at {}",
                    exec[0].as_str().unwrap_or(""),
                    exec[2].as_str().unwrap_or("")
                );
            }
        }
        Ok(())
    }

    pub fn url(&self, name: &str, host: &str) -> Result<()> {
        let map = self.read()?;
        let endpoint = map[name]["endpoint"]
            .as_str()
            .with_context(|| format!("Session '{name}' not found."))?;
        let path = format!("/tun/m/{endpoint}");
        let host = host.trim_end_matches('/');
        println!(
            "{host}/notebooks/empty.ipynb?dbu={}#datalabBackendUrl={host}{path}",
            quote(&path, false)
        );
        Ok(())
    }

    pub fn log(
        &self,
        session: Option<&str>,
        lines: Option<usize>,
        kind: Option<&str>,
        output: Option<&Path>,
    ) -> Result<()> {
        let Some(name) = session else {
            let mut names = vec![];
            if self.history.try_exists()? {
                for item in fs::read_dir(&self.history)? {
                    let p = item?.path();
                    if p.is_file() && p.extension().is_some_and(|v| v == "jsonl") {
                        names.push(p.file_stem().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
            if names.is_empty() {
                println!("[colab] No session history found.");
            } else {
                names.sort();
                println!("[colab] Sessions with history logs:");
                for n in names {
                    println!("  {n}");
                }
            }
            return Ok(());
        };
        valid_name(name)?;
        let path = self.history.join(format!("{name}.jsonl"));
        let mut events = VecDeque::new();
        let mut found = false;
        if path.try_exists()? {
            let mut file = fs::File::open(path)?;
            if let Some(n) = lines.filter(|n| *n > 0 && kind.is_none()) {
                seek_tail(&mut file, n)?;
            }
            for line in BufReader::new(file).lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                found = true;
                let event: Value = serde_json::from_str(&line)
                    .map_err(|_| anyhow::anyhow!("Invalid history JSON in session '{name}'"))?;
                if kind.is_some_and(|k| event["event_type"] != k) {
                    continue;
                }
                if lines.is_some_and(|n| n > 0 && events.len() >= n) {
                    events.pop_front();
                }
                events.push_back(event);
            }
        }
        if !found {
            println!("[colab] No history found for session '{name}'.");
        } else if let Some(dest) = output {
            if dest.extension().is_none_or(|e| e != "jsonl") {
                bail!("Expected .jsonl output");
            }
            let mut out = fs::File::create(dest)?;
            for event in events {
                writeln!(out, "{event}")?;
            }
            println!("[colab] Exported history to '{}'.", dest.display());
        } else {
            for e in events {
                let text = |key: &str| e[key].as_str().unwrap_or_default();
                let ts = text("timestamp")
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .replace('T', " ");
                let kind = e["event_type"].as_str().unwrap_or("unknown");
                let detail = match kind {
                    "execution" => format!(
                        "EXEC: {}...",
                        text("code")
                            .trim()
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(60)
                            .collect::<String>()
                    ),
                    "file_operation" => format!(
                        "FILE: {} {}",
                        text("op"),
                        e["path"].as_str().unwrap_or(text("remote"))
                    ),
                    "automation" => format!("AUTO: {}", text("op")),
                    "stdin_request" => format!("INPT: {}", text("prompt").trim()),
                    "input_reply" => format!("RPLY: {}", text("value").trim()),
                    _ => format!("EVENT: {kind}"),
                };
                println!("[{ts}] {detail}");
            }
        }
        Ok(())
    }
}

pub fn quote(s: &str, slash: bool) -> String {
    let mut encoded = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || slash && b == b'/' {
            encoded.push(b as char);
        } else {
            use std::fmt::Write;
            write!(encoded, "%{b:02X}").unwrap();
        }
    }
    encoded
}
