//! Progress events. Always appended to `<workdir>/events.jsonl`; with `--json`
//! they are also printed as NDJSON on stdout for the web UI to stream.

use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Events {
    file: Option<PathBuf>,
    stdout: bool,
    lock: Mutex<()>,
}

impl Events {
    pub fn new(file: Option<PathBuf>, stdout: bool) -> Self {
        Self {
            file,
            stdout,
            lock: Mutex::new(()),
        }
    }

    pub fn emit(&self, kind: &str, data: Value) {
        let line =
            json!({ "ts": crate::scan::now_rfc3339(), "type": kind, "data": data }).to_string();
        let _g = self.lock.lock();
        if let Some(f) = &self.file {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(mut fh) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(f)
            {
                let _ = writeln!(fh, "{line}");
            }
        }
        if self.stdout {
            let mut o = std::io::stdout().lock();
            let _ = writeln!(o, "{line}");
            let _ = o.flush();
        }
    }
}
