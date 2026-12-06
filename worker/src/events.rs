//! The single emit point: every event is written to the local store (the UI's
//! source of truth) and, with `--json`, printed as NDJSON on stdout.

use crate::store::{Activity, Store};
use serde_json::{Value, json};
use std::io::Write;
use std::sync::Arc;

#[derive(Clone)]
pub struct Events {
    pub store: Option<Arc<Store>>,
    pub scan: String,
    stdout: bool,
}

impl Events {
    pub fn new(store: Option<Arc<Store>>, scan: String, stdout: bool) -> Self {
        Self {
            store,
            scan,
            stdout,
        }
    }

    /// Scan-level event (phase, ingest, check, finding, complete).
    pub fn emit(&self, kind: &str, data: Value) {
        if kind == "phase"
            && let Some(p) = data["phase"].as_str()
        {
            self.path_phase(p);
        }
        let summary = summarize(kind, &data);
        self.record(
            Activity {
                task: None,
                run: None,
                kind,
                tool: None,
                tool_use_id: None,
                is_error: false,
                summary,
                detail: Some(data.to_string()),
            },
            &data,
        );
    }

    /// Seed the exploration path: phases chain one after another.
    fn path_phase(&self, phase: &str) {
        let Some(st) = &self.store else { return };
        let id = format!("phase:{phase}");
        let prev = st.path_last_phase(&self.scan).ok().flatten();
        // A phase entered again (report after translation, a re-scan) keeps its place in the chain.
        let fresh = st
            .path_node(&self.scan, &id, "phase", phase, None, None, None)
            .unwrap_or(false);
        if let Some(prev) = prev.filter(|p| fresh && *p != id) {
            let _ = st.path_edge(&self.scan, &prev, &id, "next");
        }
    }

    /// Seed the exploration path: each agent task hangs from the phase that started it.
    pub fn path_task(&self, task: &str, phase: &str) {
        let Some(st) = &self.store else { return };
        let id = format!("task:{task}");
        let _ = st.path_node(&self.scan, &id, "task", task, None, Some(task), None);
        let _ = st.path_edge(&self.scan, &format!("phase:{phase}"), &id, "spawns");
    }

    /// Transcript-level event from a harness run.
    pub fn transcript(&self, a: Activity) {
        let data = json!({ "task": a.task, "run": a.run, "tool": a.tool, "summary": a.summary, "is_error": a.is_error });
        self.record(a, &data);
    }

    fn record(&self, a: Activity, data: &Value) {
        let kind = a.kind.to_string();
        if let Some(Err(e)) = self.store.as_ref().map(|s| s.activity(&self.scan, a)) {
            eprintln!("parsentry: cannot record activity: {e}");
        }
        if self.stdout {
            let line =
                json!({ "ts": crate::scan::now_rfc3339(), "type": kind, "data": data }).to_string();
            let mut o = std::io::stdout().lock();
            let _ = writeln!(o, "{line}");
            let _ = o.flush();
        }
    }
}

fn summarize(kind: &str, d: &Value) -> String {
    let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match kind {
        "phase" => format!("phase {}", s("phase")),
        "ingest" => format!("ingested {} artifacts", d["artifacts"]),
        "check" => match d.get("violated").and_then(Value::as_str) {
            Some(v) => format!(
                "TLC {} {} — {v}",
                s("config"),
                d["status"].as_str().unwrap_or("")
            ),
            None => format!("TLC {} {}", s("config"), d["status"].as_str().unwrap_or("")),
        },
        "finding" => format!("[{}] {}", s("level"), s("title")),
        "complete" => format!("evaluation {}: {} findings", s("result"), d["findings"]),
        _ => d.to_string().chars().take(200).collect(),
    }
}
