//! Optional timing log, one JSON object per line.
//!
//! Tracing is on when `$REX_ANNOTATE_TRACE` names a file, or when `trace.jsonl` exists in
//! the store folder. Every record has the command, the process ID and a wall-clock time,
//! so runs can be lined up with key presses made outside the process.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::store::{JsonObject, expand_home};

pub const FILE_NAME: &str = "trace.jsonl";

pub struct Trace {
    path: Option<PathBuf>,
    cmd: String,
    start: Instant,
}

impl Trace {
    /// Turn tracing on for command `cmd` if it is enabled, and log `start`.
    pub fn setup(data_dir: &Path, cmd: &str, env: impl Fn(&str) -> Option<String>) -> Trace {
        let path = match env("REX_ANNOTATE_TRACE").filter(|p| !p.is_empty()) {
            Some(p) => Some(expand_home(p)),
            None => Some(data_dir.join(FILE_NAME)).filter(|p| p.exists()),
        };
        let trace = Trace {
            path,
            cmd: cmd.to_string(),
            start: Instant::now(),
        };
        trace.mark("start", &[]);
        trace
    }

    pub fn enabled(&self) -> bool {
        self.path.is_some()
    }

    /// A point in time, with the milliseconds since tracing started.
    pub fn mark(&self, event: &str, fields: &[(&str, Value)]) {
        let mut all = vec![("since_ms", Value::from(round(millis_since(self.start), 1)))];
        all.extend_from_slice(fields);
        self.write(event, &all);
    }

    /// Run `f` and log how long it took.
    pub fn span<T>(&self, name: &str, f: impl FnOnce() -> T) -> T {
        if !self.enabled() {
            return f();
        }
        let t = Instant::now();
        let out = f();
        let ms = Value::from(round(millis_since(t), 1));
        self.write("span", &[("name", Value::from(name)), ("ms", ms)]);
        out
    }

    fn write(&self, event: &str, fields: &[(&str, Value)]) {
        let Some(path) = &self.path else {
            return;
        };
        let line = record(&self.cmd, event, fields) + "\n";
        // A trace that can't be written is skipped, so it never fails a command.
        if let Ok(mut f) = OpenOptions::new().append(true).create(true).open(path) {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// One record as a line of JSON: `t` (Unix seconds, to 0.1 ms), `cmd`, `pid`, `event`,
/// then `fields`.
fn record(cmd: &str, event: &str, fields: &[(&str, Value)]) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut rec = JsonObject::new();
    rec.insert("t".into(), Value::from(round(now.as_secs_f64(), 4)));
    rec.insert("cmd".into(), Value::from(cmd));
    rec.insert("pid".into(), Value::from(std::process::id()));
    rec.insert("event".into(), Value::from(event));
    for (key, value) in fields {
        rec.insert((*key).to_string(), value.clone());
    }
    Value::Object(rec).to_string()
}

fn millis_since(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn round(x: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (x * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(path: &Path) -> Vec<JsonObject> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn off_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let trace = Trace::setup(dir.path(), "paste", no_env);
        trace.span("store", || ());
        trace.mark("end", &[]);
        assert!(!trace.enabled());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn on_when_the_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "").unwrap();
        let trace = Trace::setup(dir.path(), "move-to-history", no_env);
        assert_eq!(trace.span("store", || 7), 7);
        trace.mark("moved to history", &[("count", Value::from(2))]);
        trace.mark("end", &[]);
        let recs = records(&path);
        let keys = |r: &JsonObject| r.keys().cloned().collect::<Vec<_>>().join(",");
        assert_eq!(keys(&recs[0]), "t,cmd,pid,event,since_ms");
        assert_eq!(keys(&recs[1]), "t,cmd,pid,event,name,ms");
        assert_eq!(keys(&recs[2]), "t,cmd,pid,event,since_ms,count");
        let events: Vec<_> = recs.iter().map(|r| r["event"].as_str().unwrap()).collect();
        assert_eq!(events, ["start", "span", "moved to history", "end"]);
        assert_eq!(recs[1]["name"], "store");
        assert_eq!(recs[2]["count"], 2);
        for r in &recs {
            assert_eq!(r["cmd"], "move-to-history");
            assert_eq!(r["pid"], std::process::id());
            assert!(r["t"].as_f64().unwrap() > 1e9);
        }
    }

    #[test]
    fn env_names_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("elsewhere.jsonl");
        let env_path = path.to_str().unwrap().to_string();
        let trace = Trace::setup(&dir.path().join("store"), "annotate", |k| {
            (k == "REX_ANNOTATE_TRACE").then(|| env_path.clone())
        });
        trace.mark("selection shown", &[]);
        let events: Vec<_> = records(&path).iter().map(|r| r["event"].clone()).collect();
        assert_eq!(events, ["start", "selection shown"]);
    }

    #[test]
    fn record_fields_in_order() {
        let rec: JsonObject = serde_json::from_str(&record("add", "start", &[("since_ms", Value::from(0.5))])).unwrap();
        assert_eq!(
            rec.keys().cloned().collect::<Vec<_>>(),
            ["t", "cmd", "pid", "event", "since_ms"]
        );
        assert_eq!(rec["pid"], std::process::id());
        assert_eq!(rec["since_ms"], 0.5);
    }

    #[test]
    fn rounds_to_the_given_digits() {
        assert_eq!(round(1766412345.123456, 4), 1766412345.1235);
        assert_eq!(round(12.34, 1), 12.3);
    }
}
