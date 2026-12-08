//! Local state: one SQLite database under `PARSENTRY_HOME`, shared by the worker
//! (writer) and the web UI (reader). It is the single source of truth for what
//! the UI renders: scans, their tasks, every harness run with its usage, and
//! the activity stream (phase changes, TLC runs, transcript blocks, findings).

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
CREATE TABLE IF NOT EXISTS scans (
  id TEXT PRIMARY KEY,
  workdir TEXT NOT NULL,
  inputs TEXT NOT NULL,
  created TEXT NOT NULL,
  updated TEXT NOT NULL,
  status TEXT NOT NULL,          -- running | waiting | complete | failed
  phase TEXT,
  result TEXT,
  requirements INTEGER,
  findings INTEGER,
  errors INTEGER,
  message TEXT,
  pid INTEGER
);
CREATE TABLE IF NOT EXISTS tasks (
  scan TEXT NOT NULL,
  id TEXT NOT NULL,
  phase TEXT NOT NULL,
  state TEXT NOT NULL,           -- open | running | done | failed
  profile TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  prompt_file TEXT,
  updated TEXT NOT NULL,
  PRIMARY KEY (scan, id)
);
-- Honeytokens planted for a scan: the values never leave this table (no API, no report).
CREATE TABLE IF NOT EXISTS honeytokens (
  scan TEXT NOT NULL,
  kind TEXT NOT NULL,
  location TEXT NOT NULL,
  value TEXT NOT NULL,
  created TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan TEXT NOT NULL,
  task TEXT NOT NULL,
  phase TEXT NOT NULL,
  profile TEXT NOT NULL,
  model TEXT,
  session TEXT,
  started TEXT NOT NULL,
  ended TEXT,
  latency_ms INTEGER,
  status TEXT NOT NULL,          -- running | ok | error | failover
  exit_code INTEGER,
  input_tokens INTEGER NOT NULL DEFAULT 0,
  output_tokens INTEGER NOT NULL DEFAULT 0,
  cache_read INTEGER NOT NULL DEFAULT 0,
  cache_write INTEGER NOT NULL DEFAULT 0,
  cost_usd REAL,
  error TEXT,
  transcript TEXT
);
CREATE INDEX IF NOT EXISTS runs_scan ON runs(scan);
CREATE TABLE IF NOT EXISTS activity (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  scan TEXT NOT NULL,
  task TEXT,
  run INTEGER,
  ts TEXT NOT NULL,
  kind TEXT NOT NULL,            -- phase | ingest | check | finding | complete | text | thinking | tool_use | tool_result | result | log | guard
  tool TEXT,
  tool_use_id TEXT,
  is_error INTEGER NOT NULL DEFAULT 0,
  summary TEXT NOT NULL,
  detail TEXT
);
CREATE INDEX IF NOT EXISTS activity_scan ON activity(scan, seq);
-- The sandbox page reads guard rows across scans.
CREATE INDEX IF NOT EXISTS activity_kind ON activity(kind, seq);
-- Exploration path: what the scan set out to look at and what it found, as a graph.
-- The worker adds a node per phase and per agent task; agents add the rest with `parsentry path`.
CREATE TABLE IF NOT EXISTS path_nodes (
  scan TEXT NOT NULL,
  id TEXT NOT NULL,
  kind TEXT NOT NULL,            -- phase | task | goal | intent | fact | finding | hint
  label TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'open',
  task TEXT,
  note TEXT,
  ts TEXT NOT NULL,
  PRIMARY KEY (scan, id)
);
CREATE TABLE IF NOT EXISTS path_edges (
  scan TEXT NOT NULL,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  rel TEXT NOT NULL,             -- next | spawns | yields | proves | derived_from
  ts TEXT NOT NULL,
  PRIMARY KEY (scan, src, dst, rel)
);
CREATE TABLE IF NOT EXISTS drafts (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  inputs TEXT NOT NULL,
  source TEXT NOT NULL,          -- local | github | network
  score INTEGER NOT NULL,
  signals TEXT NOT NULL,
  reason TEXT NOT NULL,
  status TEXT NOT NULL,          -- draft | started | dismissed
  scan TEXT,
  created TEXT NOT NULL,
  updated TEXT NOT NULL
);
-- Discovery state per scope. Scopes are defined in scopes.yaml (crate::scope); a scope's id
-- is a hash of its definition. Candidates it found are drafts with drafts.scope = id.
CREATE TABLE IF NOT EXISTS scope_state (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  value TEXT NOT NULL,
  last_discovered TEXT
);
CREATE TABLE IF NOT EXISTS feedback (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  scan TEXT NOT NULL,
  finding TEXT NOT NULL,         -- finding fingerprint
  rule TEXT NOT NULL,
  title TEXT NOT NULL,
  verdict TEXT NOT NULL,         -- confirmed | false_positive
  note TEXT NOT NULL DEFAULT '',
  created TEXT NOT NULL,
  UNIQUE (scan, finding)
);
-- Discovery as an ontology (crate::ontology): typed, tagged entities and the relations
-- between them, each with the source that asserted it and the evidence.
CREATE TABLE IF NOT EXISTS entities (
  id TEXT PRIMARY KEY,
  type TEXT NOT NULL,            -- repository | host | domain | url | cloud-account | service | person | org | …
  name TEXT NOT NULL,
  source TEXT NOT NULL,          -- discovery source or agent: local | github | network | aws | agent | …
  key TEXT NOT NULL,             -- canonical identity; equal keys of one type are the same thing
  input TEXT,                    -- the scan input this entity stands for, if any
  tags TEXT NOT NULL DEFAULT '[]',
  draft TEXT,                    -- the discovery draft it mirrors (kept in step with drafts)
  created TEXT NOT NULL,
  updated TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS relations (
  src TEXT NOT NULL,
  rel TEXT NOT NULL,             -- hosts | owns | deploys-to | same-as | …
  dst TEXT NOT NULL,
  source TEXT NOT NULL,
  evidence TEXT NOT NULL,
  created TEXT NOT NULL,
  PRIMARY KEY (src, rel, dst)
);
CREATE TABLE IF NOT EXISTS profile_health (
  profile TEXT PRIMARY KEY,
  fails INTEGER NOT NULL DEFAULT 0,
  trips INTEGER NOT NULL DEFAULT 0,
  open_until INTEGER NOT NULL DEFAULT 0,
  last_error TEXT
);
"#;

/// Uses after which a young note is promoted to old.
pub const PROMOTE_AT: i64 = 2;
/// Audits a young note may go unused before it is swept.
pub const YOUNG_IDLE: i64 = 3;
/// Audits an old note may go unused before it is swept.
pub const OLD_IDLE: i64 = 10;

/// One note of the agents' memory.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Memory {
    pub id: i64,
    pub scope: String,
    pub lesson: String,
    pub generation: String,
    pub hits: i64,
    pub idle: i64,
}

pub struct Store {
    conn: Mutex<Connection>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Usage {
    pub model: Option<String>,
    pub session: Option<String>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cost_usd: Option<f64>,
}

pub struct Activity<'a> {
    pub task: Option<&'a str>,
    pub run: Option<i64>,
    pub kind: &'a str,
    pub tool: Option<&'a str>,
    pub tool_use_id: Option<&'a str>,
    pub is_error: bool,
    pub summary: String,
    pub detail: Option<String>,
}

pub fn home() -> PathBuf {
    std::env::var_os("PARSENTRY_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::data_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("parsentry")
        })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(10))?;
        // Switching to WAL needs a brief exclusive lock that the busy handler
        // does not cover; retry while another process initialises the file.
        let mut tries = 0;
        while let Err(e) = conn.execute_batch(SCHEMA) {
            tries += 1;
            if tries > 50 || !e.to_string().contains("locked") {
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // Columns added after the first release of the schema.
        let _ = conn.execute(
            "ALTER TABLE scans ADD COLUMN lang TEXT NOT NULL DEFAULT 'en'",
            [],
        );
        let _ = conn.execute("ALTER TABLE drafts ADD COLUMN scope TEXT", []);
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Recorded scans, newest first: (id, workdir, inputs JSON, status, result, findings, errors, updated).
    #[allow(clippy::type_complexity)]
    pub fn scans(
        &self,
    ) -> Result<
        Vec<(
            String,
            String,
            String,
            String,
            Option<String>,
            Option<i64>,
            Option<i64>,
            String,
        )>,
    > {
        let c = self.c();
        let mut st = c.prepare("SELECT id, workdir, inputs, status, result, findings, errors, updated FROM scans ORDER BY updated DESC")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Resolve a scan given its id, a unique id prefix, or its work directory.
    pub fn scan_id(&self, arg: &str) -> Result<String> {
        let c = self.c();
        let abs = std::fs::canonicalize(arg)
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut st = c.prepare(
            "SELECT id FROM scans WHERE id = ?1 OR workdir = ?1 OR workdir = ?2 OR id LIKE ?1 || '%' ORDER BY (id = ?1 OR workdir = ?1 OR workdir = ?2) DESC, updated DESC",
        )?;
        let ids: Vec<String> = st
            .query_map(params![arg, abs], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        match ids.as_slice() {
            [] => anyhow::bail!("no scan {arg}: see `parsentry scans`"),
            [one, ..] => Ok(one.clone()),
        }
    }

    /// Add or update a node of the exploration path. Returns true when it is new.
    #[allow(clippy::too_many_arguments)]
    pub fn path_node(
        &self,
        scan: &str,
        id: &str,
        kind: &str,
        label: &str,
        state: Option<&str>,
        task: Option<&str>,
        note: Option<&str>,
    ) -> Result<bool> {
        let c = self.c();
        let fresh = c.execute(
            "INSERT OR IGNORE INTO path_nodes (scan, id, kind, label, state, task, note, ts) VALUES (?1, ?2, ?3, ?4, COALESCE(?5, 'open'), ?6, ?7, ?8)",
            params![scan, id, kind, label, state, task, note, crate::scan::now_rfc3339()],
        )? > 0;
        if !fresh {
            c.execute(
                "UPDATE path_nodes SET kind = ?3, label = ?4, state = COALESCE(?5, state), note = COALESCE(?6, note) WHERE scan = ?1 AND id = ?2",
                params![scan, id, kind, label, state, note],
            )?;
        }
        Ok(fresh)
    }

    pub fn path_edge(&self, scan: &str, src: &str, dst: &str, rel: &str) -> Result<()> {
        self.c().execute(
            "INSERT OR IGNORE INTO path_edges (scan, src, dst, rel, ts) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![scan, src, dst, rel, crate::scan::now_rfc3339()],
        )?;
        Ok(())
    }

    /// The latest phase node, which new tasks and agent nodes hang from by default.
    pub fn path_last_phase(&self, scan: &str) -> Result<Option<String>> {
        let c = self.c();
        Ok(c
            .query_row(
                "SELECT id FROM path_nodes WHERE scan = ?1 AND kind = 'phase' ORDER BY rowid DESC LIMIT 1",
                [scan],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Nodes (id, kind, label, state, task) and edges (src, dst, rel) of the scan's path.
    #[allow(clippy::type_complexity)]
    pub fn path(
        &self,
        scan: &str,
    ) -> Result<(
        Vec<(String, String, String, String, Option<String>)>,
        Vec<(String, String, String)>,
    )> {
        let c = self.c();
        let mut st = c.prepare("SELECT id, kind, label, state, task FROM path_nodes WHERE scan = ?1 ORDER BY ts, rowid")?;
        let nodes = st
            .query_map([scan], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<Result<_, _>>()?;
        let mut st =
            c.prepare("SELECT src, dst, rel FROM path_edges WHERE scan = ?1 ORDER BY ts, rowid")?;
        let edges = st
            .query_map([scan], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        Ok((nodes, edges))
    }

    pub fn open_default() -> Result<Self> {
        Self::open(&home().join("parsentry.db"))
    }

    pub(crate) fn c(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_lang(&self, id: &str, lang: &str) -> Result<()> {
        self.c().execute(
            "UPDATE scans SET lang = ?2 WHERE id = ?1",
            params![id, lang],
        )?;
        Ok(())
    }

    pub fn upsert_scan(&self, id: &str, workdir: &Path, inputs: &[String]) -> Result<()> {
        let now = crate::scan::now_rfc3339();
        self.c().execute(
            "INSERT INTO scans (id, workdir, inputs, created, updated, status, pid) VALUES (?1, ?2, ?3, ?4, ?4, 'running', ?5)
             ON CONFLICT(id) DO UPDATE SET status = 'running', updated = ?4, pid = ?5, message = NULL",
            params![id, workdir.display().to_string(), serde_json::to_string(inputs)?, now, std::process::id()],
        )?;
        Ok(())
    }

    pub fn scan_state(
        &self,
        id: &str,
        status: &str,
        phase: Option<&str>,
        message: Option<&str>,
    ) -> Result<()> {
        self.c().execute(
            "UPDATE scans SET status = ?2, phase = COALESCE(?3, phase), message = ?4, updated = ?5 WHERE id = ?1",
            params![id, status, phase, message, crate::scan::now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn scan_result(
        &self,
        id: &str,
        result: &str,
        requirements: usize,
        findings: usize,
        errors: usize,
    ) -> Result<()> {
        self.c().execute(
            "UPDATE scans SET status = 'complete', phase = 'report', result = ?2, requirements = ?3, findings = ?4, errors = ?5, message = NULL, updated = ?6 WHERE id = ?1",
            params![id, result, requirements as i64, findings as i64, errors as i64, crate::scan::now_rfc3339()],
        )?;
        Ok(())
    }

    /// Register the tasks of a phase as open. Tasks of the same scan that are not
    /// in `ids` and still open belong to an older round and are dropped.
    pub fn open_tasks(&self, scan: &str, phase: &str, tasks: &[(String, PathBuf)]) -> Result<()> {
        let now = crate::scan::now_rfc3339();
        let c = self.c();
        c.execute(
            "DELETE FROM tasks WHERE scan = ?1 AND state IN ('open', 'running')",
            params![scan],
        )?;
        for (id, file) in tasks {
            c.execute(
                "INSERT INTO tasks (scan, id, phase, state, prompt_file, updated) VALUES (?1, ?2, ?3, 'open', ?4, ?5)
                 ON CONFLICT(scan, id) DO UPDATE SET phase = ?3, state = 'open', prompt_file = ?4, updated = ?5",
                params![scan, id, phase, file.display().to_string(), now],
            )?;
        }
        Ok(())
    }

    /// Atomically claim an open task: open → running. Returns false if someone else holds it.
    pub fn claim(&self, scan: &str, task: &str, profile: &str) -> Result<bool> {
        let n = self.c().execute(
            "UPDATE tasks SET state = 'running', profile = ?3, attempts = attempts + 1, updated = ?4 WHERE scan = ?1 AND id = ?2 AND state = 'open'",
            params![scan, task, profile, crate::scan::now_rfc3339()],
        )?;
        Ok(n == 1)
    }

    pub fn finish_task(&self, scan: &str, task: &str, ok: bool) -> Result<()> {
        self.c().execute(
            "UPDATE tasks SET state = ?3, updated = ?4 WHERE scan = ?1 AND id = ?2",
            params![
                scan,
                task,
                if ok { "done" } else { "failed" },
                crate::scan::now_rfc3339()
            ],
        )?;
        Ok(())
    }

    /// Give a task back after a failover so the next profile can claim it.
    /// The sandbox's log for a task: allowed and denied file and network access.
    pub fn guard_log(&self, scan: &str, task: &str) -> Result<Vec<String>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT summary FROM activity WHERE scan = ?1 AND task = ?2 AND kind = 'guard' ORDER BY seq",
        )?;
        let rows = st.query_map(params![scan, task], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The agents' memory: scope notes from audits, kept per scope (`global` or `target:<key>`) and collected
    /// like a generational heap — a note the audit marks as used is reachable, idle notes are swept.
    fn memory_table(c: &Connection) -> Result<()> {
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS memory (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               scope TEXT NOT NULL,
               lesson TEXT NOT NULL,
               gen TEXT NOT NULL DEFAULT 'young',  -- young | old
               hits INTEGER NOT NULL DEFAULT 0,
               idle INTEGER NOT NULL DEFAULT 0,    -- audits since its last use
               created TEXT NOT NULL,
               last_hit TEXT,
               hit_scan TEXT,                      -- uses and idleness count once per scan
               seen_scan TEXT,
               UNIQUE(scope, lesson));
             CREATE TABLE IF NOT EXISTS agent_lessons (lesson TEXT PRIMARY KEY, scan TEXT NOT NULL, created TEXT NOT NULL);
             INSERT OR IGNORE INTO memory (scope, lesson, created) SELECT 'global', lesson, created FROM agent_lessons;
             DELETE FROM agent_lessons;",
        )?;
        for col in ["hit_scan", "seen_scan"] {
            let _ = c.execute(&format!("ALTER TABLE memory ADD COLUMN {col} TEXT"), []);
        }
        Ok(())
    }

    /// The notes for these scopes, most proven first: old before young, then by uses.
    pub fn memories(&self, scopes: &[String], limit: usize) -> Result<Vec<Memory>> {
        let c = self.c();
        Self::memory_table(&c)?;
        let mut st = c.prepare(
            "SELECT id, scope, lesson, gen, hits, idle FROM memory WHERE scope IN (SELECT value FROM json_each(?1))
             ORDER BY gen = 'old' DESC, hits DESC, idle ASC, id DESC LIMIT ?2",
        )?;
        let rows = st.query_map(params![serde_json::to_string(scopes)?, limit as i64], |r| {
            Ok(Memory {
                id: r.get(0)?,
                scope: r.get(1)?,
                lesson: r.get(2)?,
                generation: r.get(3)?,
                hits: r.get(4)?,
                idle: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Mark: a note the audit found applied or broken was in use (reset idle, promote after two uses);
    /// a note shown but unused ages by one.
    pub fn mark_memory(&self, id: i64, used: bool, scan: &str) -> Result<()> {
        let c = self.c();
        Self::memory_table(&c)?;
        if used {
            c.execute(
                "UPDATE memory SET hits = hits + 1, idle = 0, last_hit = ?2, hit_scan = ?4,
                   gen = CASE WHEN hits + 1 >= ?3 THEN 'old' ELSE gen END
                 WHERE id = ?1 AND hit_scan IS NOT ?4",
                params![id, crate::scan::now_rfc3339(), PROMOTE_AT, scan],
            )?;
        } else {
            c.execute(
                "UPDATE memory SET idle = idle + 1 WHERE id = ?1 AND seen_scan IS NOT ?2 AND hit_scan IS NOT ?2",
                params![id, scan],
            )?;
        }
        c.execute(
            "UPDATE memory SET seen_scan = ?2 WHERE id = ?1",
            params![id, scan],
        )?;
        Ok(())
    }

    /// Allocate a young note in a scope; the same text again counts as a use of the existing one.
    pub fn add_memory(&self, scope: &str, lesson: &str, scan: &str) -> Result<()> {
        let lesson = lesson.trim();
        if lesson.is_empty() {
            return Ok(());
        }
        let id: Option<i64> = {
            let c = self.c();
            Self::memory_table(&c)?;
            let id = c
                .query_row(
                    "SELECT id FROM memory WHERE scope = ?1 AND lesson = ?2",
                    params![scope, lesson],
                    |r| r.get(0),
                )
                .optional()?;
            if id.is_none() {
                c.execute(
                    "INSERT INTO memory (scope, lesson, created, seen_scan) VALUES (?1, ?2, ?3, ?4)",
                    params![scope, lesson, crate::scan::now_rfc3339(), scan],
                )?;
            }
            id
        };
        if let Some(id) = id {
            self.mark_memory(id, true, scan)?;
        }
        Ok(())
    }

    /// Sweep: drop young notes idle for `YOUNG_IDLE` audits and old ones idle for `OLD_IDLE`, then evict
    /// down to the scope's capacity — young before old, fewest uses and longest idle first.
    pub fn sweep_memory(&self, scope: &str, capacity: usize) -> Result<usize> {
        let c = self.c();
        Self::memory_table(&c)?;
        let mut n = c.execute(
            "DELETE FROM memory WHERE scope = ?1 AND ((gen = 'young' AND idle >= ?2) OR (gen = 'old' AND idle >= ?3))",
            params![scope, YOUNG_IDLE, OLD_IDLE],
        )?;
        n += c.execute(
            "DELETE FROM memory WHERE id IN (SELECT id FROM memory WHERE scope = ?1
               ORDER BY gen = 'old' DESC, hits DESC, idle ASC, id DESC LIMIT -1 OFFSET ?2)",
            params![scope, capacity as i64],
        )?;
        Ok(n)
    }

    /// The inputs of a task's tool calls, in order: what its agents opened and ran.
    pub fn tool_inputs(&self, scan: &str, task: &str) -> Result<Vec<String>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT COALESCE(detail, summary) FROM activity WHERE scan = ?1 AND task = ?2 AND kind = 'tool_use' ORDER BY seq",
        )?;
        let rows = st.query_map(params![scan, task], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Entities in the discovery ontology.
    pub fn entity_count(&self) -> Result<usize> {
        let n: i64 = self
            .c()
            .query_row("SELECT count(*) FROM entities", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// A task's phase, prompt file, and its last run's profile and harness session.
    pub fn task_session(
        &self,
        scan: &str,
        task: &str,
    ) -> Result<Option<(String, PathBuf, String, String)>> {
        let c = self.c();
        let r = c.query_row(
            "SELECT t.phase, t.prompt_file, r.profile, r.session FROM tasks t JOIN runs r ON r.scan = t.scan AND r.task = t.id
             WHERE t.scan = ?1 AND t.id = ?2 AND r.session IS NOT NULL ORDER BY r.id DESC LIMIT 1",
            params![scan, task],
            |r| Ok((r.get::<_, String>(0)?, PathBuf::from(r.get::<_, String>(1)?), r.get(2)?, r.get(3)?)),
        );
        match r {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn open_tasks_reopen(&self, scan: &str, task: &str) -> Result<()> {
        self.c().execute(
            "UPDATE tasks SET state = 'open', updated = ?3 WHERE scan = ?1 AND id = ?2",
            params![scan, task, crate::scan::now_rfc3339()],
        )?;
        Ok(())
    }

    /// Replace a scan's honeytokens with a fresh set (rotated every scan run).
    pub fn set_honeytokens(&self, scan: &str, tokens: &[crate::honeytoken::Token]) -> Result<()> {
        let mut c = self.c();
        let tx = c.transaction()?;
        tx.execute("DELETE FROM honeytokens WHERE scan = ?1", params![scan])?;
        let now = crate::scan::now_rfc3339();
        for t in tokens {
            tx.execute(
                "INSERT INTO honeytokens (scan, kind, location, value, created) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![scan, t.kind, t.location, t.value, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_transcript(&self, run: i64, path: &Path) -> Result<()> {
        self.c().execute(
            "UPDATE runs SET transcript = ?2 WHERE id = ?1",
            params![run, path.display().to_string()],
        )?;
        Ok(())
    }

    pub fn start_run(
        &self,
        scan: &str,
        task: &str,
        phase: &str,
        profile: &str,
        transcript: &Path,
    ) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO runs (scan, task, phase, profile, started, status, transcript) VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6)",
            params![scan, task, phase, profile, crate::scan::now_rfc3339(), transcript.display().to_string()],
        )?;
        Ok(c.last_insert_rowid())
    }

    pub fn end_run(
        &self,
        run: i64,
        status: &str,
        exit_code: Option<i32>,
        latency_ms: u128,
        u: &Usage,
        error: Option<&str>,
    ) -> Result<()> {
        self.c().execute(
            "UPDATE runs SET ended = ?2, status = ?3, exit_code = ?4, latency_ms = ?5, model = ?6, session = ?7,
               input_tokens = ?8, output_tokens = ?9, cache_read = ?10, cache_write = ?11, cost_usd = ?12, error = ?13 WHERE id = ?1",
            params![
                run,
                crate::scan::now_rfc3339(),
                status,
                exit_code,
                latency_ms as i64,
                u.model,
                u.session,
                u.input_tokens,
                u.output_tokens,
                u.cache_read,
                u.cache_write,
                u.cost_usd,
                error
            ],
        )?;
        Ok(())
    }

    pub fn activity(&self, scan: &str, a: Activity) -> Result<i64> {
        let c = self.c();
        c.execute(
            "INSERT INTO activity (scan, task, run, ts, kind, tool, tool_use_id, is_error, summary, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![scan, a.task, a.run, crate::scan::now_rfc3339(), a.kind, a.tool, a.tool_use_id, a.is_error as i64, a.summary, a.detail],
        )?;
        Ok(c.last_insert_rowid())
    }

    /// Insert or refresh a discovery draft. Returns true when it is new. A draft
    /// someone started or dismissed keeps that status; its score and signals refresh.
    pub fn upsert_draft(&self, id: &str, c: &crate::discover::Candidate) -> Result<bool> {
        let now = crate::scan::now_rfc3339();
        let c2 = self.c();
        let existed: bool = c2.query_row(
            "SELECT count(*) FROM drafts WHERE id = ?1",
            params![id],
            |r| r.get::<_, i64>(0),
        )? > 0;
        let inputs = serde_json::to_string(&c.inputs)?;
        // Already scanned these exact inputs: not a candidate any more.
        let scanned: bool = c2.query_row(
            "SELECT count(*) FROM scans WHERE inputs = ?1",
            params![inputs],
            |r| r.get::<_, i64>(0),
        )? > 0;
        c2.execute(
            "INSERT INTO drafts (id, title, inputs, source, score, signals, reason, status, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT(id) DO UPDATE SET title = ?2, score = ?5, signals = ?6, reason = ?7, updated = ?9",
            params![id, c.title, inputs, c.source, c.score, serde_json::to_string(&c.signals)?, c.reason, if scanned { "started" } else { "draft" }, now],
        )?;
        // The scope that found it last; a later run without a scope keeps the old one.
        c2.execute(
            "UPDATE drafts SET scope = coalesce(?2, scope) WHERE id = ?1",
            params![id, c.scope],
        )?;
        Ok(!existed)
    }

    /// Follow scopes.yaml: remember the scopes in force, and forget the ones that are
    /// gone with the open drafts only they found (started and dismissed drafts stay).
    /// Returns how many scopes were forgotten.
    pub fn scope_sync(&self, scopes: &[crate::scope::Scope]) -> Result<usize> {
        let c = self.c();
        for s in scopes {
            c.execute(
                "INSERT INTO scope_state (id, kind, value) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO NOTHING",
                params![s.id, s.kind, s.value],
            )?;
        }
        let ids: Vec<String> = {
            let mut st = c.prepare("SELECT id FROM scope_state")?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let mut gone = 0;
        for id in ids.iter().filter(|id| !scopes.iter().any(|s| &s.id == *id)) {
            c.execute("DELETE FROM scope_state WHERE id = ?1", params![id])?;
            c.execute(
                "DELETE FROM drafts WHERE scope = ?1 AND status = 'draft'",
                params![id],
            )?;
            gone += 1;
        }
        Ok(gone)
    }

    /// When each scope was last discovered.
    pub fn scope_discovered_at(&self) -> Result<std::collections::HashMap<String, String>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT id, last_discovered FROM scope_state WHERE last_discovered IS NOT NULL",
        )?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn scope_discovered(&self, s: &crate::scope::Scope) -> Result<()> {
        self.c().execute(
            "INSERT INTO scope_state (id, kind, value, last_discovered) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET last_discovered = ?4",
            params![s.id, s.kind, s.value, crate::scan::now_rfc3339()],
        )?;
        Ok(())
    }

    /// Withdraw open drafts for these inputs (e.g. a duplicate checkout); started
    /// and dismissed drafts keep their status.
    pub fn withdraw_drafts(&self, inputs: &[Vec<String>]) -> Result<usize> {
        let c = self.c();
        let now = crate::scan::now_rfc3339();
        let mut n = 0;
        for i in inputs {
            n += c.execute(
                "UPDATE drafts SET status = 'dismissed', updated = ?2 WHERE inputs = ?1 AND status = 'draft'",
                params![serde_json::to_string(i)?, now],
            )?;
        }
        Ok(n)
    }

    /// The harness model id that last completed each task of a scan: task -> model.
    pub fn task_models(&self, scan: &str) -> Result<std::collections::BTreeMap<String, String>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT task, model FROM runs WHERE scan = ?1 AND status = 'ok' AND model IS NOT NULL ORDER BY id",
        )?;
        let rows = st.query_map(params![scan], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Triage verdicts for a scan's findings: fingerprint -> (verdict, note).
    pub fn verdicts(
        &self,
        scan: &str,
    ) -> Result<std::collections::HashMap<String, (String, String)>> {
        let c = self.c();
        let mut st = c.prepare("SELECT finding, verdict, note FROM feedback WHERE scan = ?1")?;
        let rows = st.query_map(params![scan], |r| {
            Ok((
                r.get::<_, String>(0)?,
                (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Lessons for the next scan: this scan's triage first, then recent triage
    /// from other scans (people's corrections generalise across systems).
    /// Human triage, the scans of the same target first (locality is the target, not one scan id).
    pub fn lessons(
        &self,
        same_target: &[String],
        limit: usize,
    ) -> Result<Vec<(String, String, String, String)>> {
        let c = self.c();
        let mut st = c.prepare(
            "SELECT verdict, rule, title, note FROM feedback
             ORDER BY scan IN (SELECT value FROM json_each(?1)) DESC, created DESC LIMIT ?2",
        )?;
        let rows = st.query_map(
            params![serde_json::to_string(same_target)?, limit as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Circuit breaker: whether a harness profile is currently tripped.
    pub fn profile_open_until(&self, profile: &str) -> Result<i64> {
        Ok(self
            .c()
            .query_row(
                "SELECT open_until FROM profile_health WHERE profile = ?1",
                params![profile],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0))
    }

    /// Record a harness failure. `hard` (auth, quota) trips immediately; otherwise
    /// the third consecutive failure trips. Backoff grows 1m → 5m → 30m.
    pub fn profile_failure(&self, profile: &str, error: &str, hard: bool, now: i64) -> Result<()> {
        let c = self.c();
        let (fails, trips): (i64, i64) = c
            .query_row(
                "SELECT fails, trips FROM profile_health WHERE profile = ?1",
                params![profile],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or((0, 0));
        let fails = fails + 1;
        let (trips, open_until) = if hard || fails >= 3 {
            let backoff = [60, 300, 1800][(trips as usize).min(2)];
            (trips + 1, now + backoff)
        } else {
            (trips, 0)
        };
        c.execute(
            "INSERT INTO profile_health (profile, fails, trips, open_until, last_error) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(profile) DO UPDATE SET fails = ?2, trips = ?3, open_until = ?4, last_error = ?5",
            params![profile, if open_until > 0 { 0 } else { fails }, trips, open_until, error],
        )?;
        Ok(())
    }

    pub fn profile_success(&self, profile: &str) -> Result<()> {
        self.c().execute(
            "INSERT INTO profile_health (profile, fails, trips, open_until) VALUES (?1, 0, 0, 0)
             ON CONFLICT(profile) DO UPDATE SET fails = 0, trips = 0, open_until = 0",
            params![profile],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_scoped_marked_promoted_and_swept() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("p.db")).unwrap();
        let (a, b) = ("target:a".to_string(), "target:b".to_string());
        s.add_memory(&a, "read the lockfile", "s1").unwrap();
        s.add_memory(&b, "open each action", "s1").unwrap();
        // Locality: a target sees its own notes only.
        let m = s.memories(std::slice::from_ref(&a), 10).unwrap();
        assert_eq!(m.len(), 1);
        let id = m[0].id;
        // The same text again is a use; uses count once per scan; two scans' uses promote.
        s.add_memory(&a, "read the lockfile", "s1").unwrap();
        s.mark_memory(id, true, "s1").unwrap();
        assert_eq!(
            s.memories(std::slice::from_ref(&a), 10).unwrap()[0].generation,
            "young"
        );
        s.mark_memory(id, true, "s2").unwrap();
        assert_eq!(
            s.memories(std::slice::from_ref(&a), 10).unwrap()[0].generation,
            "old"
        );
        // A young note left unused is swept; the old one survives.
        s.add_memory(&a, "young", "s2").unwrap();
        let young = s.memories(std::slice::from_ref(&a), 10).unwrap()[1].id;
        for n in 0..YOUNG_IDLE {
            for _ in 0..3 {
                s.mark_memory(young, false, &format!("t{n}")).unwrap();
                s.mark_memory(id, false, &format!("t{n}")).unwrap();
            }
        }
        assert_eq!(s.sweep_memory(&a, 7).unwrap(), 1);
        assert_eq!(s.memories(std::slice::from_ref(&a), 10).unwrap().len(), 1);
        // Sweeping one target leaves another's notes.
        assert_eq!(s.memories(std::slice::from_ref(&b), 10).unwrap().len(), 1);
        // Capacity evicts young before old.
        for i in 0..3 {
            s.add_memory(&a, &format!("n{i}"), "s3").unwrap();
        }
        s.sweep_memory(&a, 2).unwrap();
        let m = s.memories(std::slice::from_ref(&a), 10).unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].id, id);
    }

    #[test]
    fn scope_state_follows_the_file() {
        use crate::scope::Scope;
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("p.db")).unwrap();
        let a = Scope::new("keyword", "payment");
        let b = Scope::new("repo", "acme/pay");
        assert_eq!(s.scope_sync(&[a.clone(), b.clone()]).unwrap(), 0);
        let cand = crate::discover::Candidate {
            title: "acme/pay".into(),
            inputs: vec!["acme/pay".into()],
            source: "github".into(),
            score: 50,
            signals: Default::default(),
            reason: String::new(),
            scope: Some(a.id.clone()),
            explicit: false,
        };
        s.upsert_draft("d1", &cand).unwrap();
        // Rediscovered without a scope: keeps the one that found it.
        s.upsert_draft(
            "d1",
            &crate::discover::Candidate {
                scope: None,
                ..cand.clone()
            },
        )
        .unwrap();
        s.scope_discovered(&a).unwrap();
        assert!(s.scope_discovered_at().unwrap().contains_key(&a.id));
        assert!(!s.scope_discovered_at().unwrap().contains_key(&b.id));
        // `payment` is edited out of scopes.yaml: its state and open drafts go.
        assert_eq!(s.scope_sync(std::slice::from_ref(&b)).unwrap(), 1);
        let n: i64 = s
            .c()
            .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
        assert!(s.scope_discovered_at().unwrap().is_empty());
    }

    #[test]
    fn claim_is_exclusive() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("p.db")).unwrap();
        s.open_tasks("s1", "conformance", &[("T1".into(), "p".into())])
            .unwrap();
        assert!(s.claim("s1", "T1", "claude").unwrap());
        assert!(!s.claim("s1", "T1", "codex").unwrap());
    }

    #[test]
    fn breaker_trips_and_resets() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("p.db")).unwrap();
        for _ in 0..2 {
            s.profile_failure("c", "boom", false, 1000).unwrap();
        }
        assert_eq!(s.profile_open_until("c").unwrap(), 0);
        s.profile_failure("c", "boom", false, 1000).unwrap();
        assert_eq!(s.profile_open_until("c").unwrap(), 1060);
        s.profile_failure("c", "quota", true, 2000).unwrap();
        assert_eq!(s.profile_open_until("c").unwrap(), 2300);
        s.profile_success("c").unwrap();
        assert_eq!(s.profile_open_until("c").unwrap(), 0);
    }
}
