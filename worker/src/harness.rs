//! Local agent harnesses (Claude Code, Codex CLI, or any command that reads a
//! prompt on stdin) managed as a pool of profiles.
//!
//! * **Profiles** come from `$PARSENTRY_HOME/harness.yaml`, or are detected on PATH.
//! * **Pool**: profiles are tried in priority order; a tripped profile is skipped.
//!   Failover to the next profile happens only when a run failed *before its first
//!   tool call* — after that the run may have written files, so it is reported.
//! * **Limits**: `max_concurrent` per profile, `jobs` overall.
//! * **Recording**: every run is a row in `runs` (model, tokens, cost, latency,
//!   status) and its stream becomes `activity` rows (text, thinking, tool_use,
//!   tool_result, result). The raw stream is kept in `<workdir>/runs/<id>.jsonl`.
//! * **Sandbox**: every run executes inside sandbox-runtime (`srt`, see
//!   [`crate::sandbox`]); without a working `srt` no agent starts.

use crate::events::Events;
use crate::sandbox::{self, Allowlist, Monitor, Proxy, Recorder, Sandbox, TripWire};
use crate::scan::Task;
use crate::store::{Activity, Usage};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Command line; the prompt is written to its stdin. Empty: the built-in one of `agent`.
    #[serde(default)]
    pub command: String,
    /// `claude` | `codex`: use parsentry's command for that harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Exec wrapper run outside srt (`fdev secrets exec NAME --`); the variables it sets are
    /// passed to the agent. Resolved once per profile and process; values are never logged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env_exec: Option<String>,
    /// With `agent:`: `--model` for the harness (e.g. `claude-opus-5-5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// With `agent: claude`: `--effort` (low | medium | high | xhigh | max).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Lower runs first.
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "four")]
    pub max_concurrent: usize,
}

fn four() -> usize {
    4
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HarnessConfig {
    /// Language of agent-written text and reports when a scan does not pass
    /// `--lang`: `en` | `ja`.
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub profiles: Vec<Profile>,
    /// Extra destinations agents may reach (`host`, `*.domain`, IP, each with an optional
    /// `:port`), beyond their model API and the scan's `url:` inputs.
    #[serde(default)]
    pub egress: Vec<String>,
}

/// `egress:` of harness.yaml (none without the file).
pub fn configured_egress() -> Result<Vec<String>> {
    let path = config_path();
    if !path.is_file() {
        return Ok(vec![]);
    }
    Ok(serde_yaml::from_str::<HarnessConfig>(&std::fs::read_to_string(&path)?)?.egress)
}

/// The configured default language (`language:` in harness.yaml), if any.
pub fn configured_language() -> Option<String> {
    let s = std::fs::read_to_string(config_path()).ok()?;
    let c: HarnessConfig = serde_yaml::from_str(&s).ok()?;
    c.language.filter(|l| l == "en" || l == "ja")
}

/// Settings the audit may change: only how a profile thinks (model, effort), never what it runs, reaches or holds.
pub fn tune(profile: &str, model: Option<&str>, effort: Option<&str>) -> Result<()> {
    let path = config_path();
    let mut doc: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(&path)?)?;
    tune_doc(&mut doc, profile, model, effort)?;
    let tmp = path.with_extension("yaml.tmp");
    std::fs::write(&tmp, serde_yaml::to_string(&doc)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn tune_doc(
    doc: &mut serde_yaml::Value,
    profile: &str,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<()> {
    let safe = |v: &str| {
        !v.is_empty()
            && v.len() <= 64
            && v.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
    };
    if [model, effort].iter().flatten().any(|v| !safe(v)) {
        bail!("model / effort may hold only letters, digits, - . _");
    }
    let p = doc
        .get_mut("profiles")
        .and_then(|v| v.as_sequence_mut())
        .and_then(|ps| {
            ps.iter_mut()
                .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(profile))
        })
        .ok_or_else(|| anyhow::anyhow!("no profile `{profile}` in harness.yaml"))?;
    if p.get("agent").is_none() {
        bail!("profile `{profile}` has its own command; only `agent:` profiles are tuned");
    }
    let m = p
        .as_mapping_mut()
        .ok_or_else(|| anyhow::anyhow!("profile `{profile}` is not a map"))?;
    for (k, v) in [("model", model), ("effort", effort)] {
        if let Some(v) = v {
            m.insert(k.into(), v.into());
        }
    }
    Ok(())
}

pub fn config_path() -> PathBuf {
    crate::store::home().join("harness.yaml")
}

/// Profiles from config, or the harnesses found on PATH when config lists none.
pub fn profiles(agent_override: Option<&str>) -> Result<Vec<Profile>> {
    if let Some(cmd) = agent_override {
        return Ok(vec![Profile {
            name: "agent".into(),
            command: cmd.into(),
            priority: 0,
            max_concurrent: 4,
            agent: None,
            env_exec: None,
            model: None,
            effort: None,
        }]);
    }
    let path = config_path();
    let mut ps = if path.is_file() {
        serde_yaml::from_str::<HarnessConfig>(&std::fs::read_to_string(&path)?)?.profiles
    } else {
        vec![]
    };
    // harness.yaml with only language/egress keeps the detected harnesses
    if ps.is_empty() {
        ps = detected();
    }
    if ps.is_empty() {
        bail!(
            "no agent harness found: install Claude Code or Codex CLI, or describe one in {}",
            path.display()
        );
    }
    for p in &mut ps {
        if p.command.trim().is_empty() {
            let safe = |v: &str| {
                v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
            };
            if ![&p.model, &p.effort]
                .iter()
                .all(|v| v.as_deref().is_none_or(safe))
            {
                bail!(
                    "profile `{}`: model / effort may hold only letters, digits, - . _",
                    p.name
                );
            }
            let (base, model, effort) = match p.agent.as_deref() {
                Some("claude") => (
                    CLAUDE_COMMAND.to_string(),
                    p.model.as_ref().map(|m| format!(" --model {m}")),
                    p.effort.as_ref().map(|e| format!(" --effort {e}")),
                ),
                Some("codex") => (
                    CODEX_COMMAND.trim_end_matches(" -").to_string(),
                    p.model.as_ref().map(|m| format!(" --model {m}")),
                    p.effort
                        .as_ref()
                        .map(|e| format!(" -c model_reasoning_effort={e}")),
                ),
                other => bail!(
                    "profile `{}`: no command, and agent {other:?} is not claude or codex",
                    p.name
                ),
            };
            let tail = if p.agent.as_deref() == Some("codex") {
                " -"
            } else {
                ""
            };
            p.command = format!(
                "{base}{}{}{tail}",
                model.unwrap_or_default(),
                effort.unwrap_or_default()
            );
        }
    }
    ps.sort_by_key(|p| p.priority);
    Ok(ps)
}

/// The detected harnesses run inside srt, which cannot nest a sandbox of their own
/// (macOS refuses a second seatbelt profile): their built-in sandbox is off and srt is the
/// boundary. Claude may read and run shell commands without asking (inside srt; it reads
/// the scan inputs outside its working directory and calls `parsentry broadcast`), and
/// loads none of the user's settings (hooks, plugins, env) or MCP servers.
pub const CLAUDE_COMMAND: &str = r#"claude -p --output-format stream-json --verbose --permission-mode auto --setting-sources '' --strict-mcp-config --settings '{"sandbox":{"enabled":false},"permissions":{"allow":["Read","Glob","Grep","Bash"]}}'"#;
pub const CODEX_COMMAND: &str = "codex exec --json --sandbox danger-full-access -";

/// Why a profile cannot work inside srt, with the command to use instead. Only `claude` and
/// `codex` are checked: any other program is the user's own.
pub fn command_problem(p: &Profile) -> Option<String> {
    let words = shell_words(&p.command);
    let prog = words.first()?.rsplit('/').next()?;
    let has = |flag: &str| words.iter().any(|w| w == flag);
    let (why, fix) = match prog {
        "claude" => {
            let settings = words
                .iter()
                .position(|w| w == "--settings")
                .and_then(|i| words.get(i + 1))
                .and_then(|s| serde_json::from_str::<Value>(s).ok());
            let ok = settings.is_some_and(|v| {
                v["sandbox"]["enabled"] == false
                    && ["Read", "Glob", "Grep", "Bash"].iter().all(|t| {
                        v["permissions"]["allow"]
                            .as_array()
                            .is_some_and(|a| a.iter().any(|x| x == t))
                    })
            });
            if ok {
                return None;
            }
            (
                "without --settings that disables Claude's own sandbox and allows Read, Glob, Grep and Bash, Claude Code refuses to read the scan inputs and to run `parsentry broadcast` inside srt",
                CLAUDE_COMMAND,
            )
        }
        "codex" => {
            let sandbox_off = has("--dangerously-bypass-approvals-and-sandbox")
                || words
                    .windows(2)
                    .any(|w| (w[0] == "--sandbox" || w[0] == "-s") && w[1] == "danger-full-access");
            if sandbox_off {
                return None;
            }
            (
                "Codex's own sandbox cannot nest inside srt (`sandbox_apply: Operation not permitted`)",
                CODEX_COMMAND,
            )
        }
        _ => return None,
    };
    Some(format!(
        "profile `{}` cannot work inside srt: {why}. Use `command: {fix}`",
        p.name
    ))
}

pub fn detected() -> Vec<Profile> {
    let on_path = |bin: &str| {
        std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
    };
    let mut v = Vec::new();
    if on_path("claude") {
        v.push(Profile {
            name: "claude".into(),
            command: CLAUDE_COMMAND.into(),
            priority: 0,
            max_concurrent: 4,
            agent: None,
            env_exec: None,
            model: None,
            effort: None,
        });
    }
    if on_path("codex") {
        v.push(Profile {
            name: "codex".into(),
            command: CODEX_COMMAND.into(),
            priority: 1,
            max_concurrent: 4,
            agent: None,
            env_exec: None,
            model: None,
            effort: None,
        });
    }
    v
}

/// The variables `wrapper` adds or changes, from `<wrapper> /usr/bin/env -0` run outside srt.
fn exec_env(wrapper: &str) -> Result<Vec<(String, String)>> {
    let mut argv = shell_words(wrapper);
    if argv.is_empty() {
        bail!("empty env_exec");
    }
    argv.extend(["/usr/bin/env".into(), "-0".into()]);
    let out = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    if !out.status.success() {
        // stderr only: stdout would hold the secrets
        bail!(
            "env_exec `{wrapper}` failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out
        .stdout
        .split(|b| *b == 0)
        .filter_map(|kv| {
            let kv = String::from_utf8_lossy(kv);
            let (k, v) = kv.split_once('=')?;
            (std::env::var(k).ok().as_deref() != Some(v)).then(|| (k.to_string(), v.to_string()))
        })
        .collect())
}

type Env = Vec<(String, String)>;

/// Run a helper command outside srt with a profile's sign-in (its `env_exec` variables), e.g.
/// `claude mcp list`. Returns stdout.
/// Variables of the worker's environment an agent inherits.
fn inherit_env(k: &str) -> bool {
    matches!(
        k,
        "PATH" | "HOME" | "USER" | "LOGNAME" | "SHELL" | "LANG" | "TERM" | "TZ" | "JAVA_HOME"
            | "NODE_EXTRA_CA_CERTS" | "SSL_CERT_FILE"
    ) || k.starts_with("LC_")
        || k.starts_with("PARSENTRY_")
        // Names listed in PARSENTRY_PASS_ENV (comma-separated), e.g. a test agent's fixtures.
        || std::env::var("PARSENTRY_PASS_ENV").is_ok_and(|v| v.split(',').any(|n| n.trim() == k))
}

/// The sandbox's boundary, told to the agent so a refusal reads as a rule instead of a failure to retry.
fn sandbox_note(p: &sandbox::Policy, tmp: &std::path::Path) -> String {
    let list = |v: &[std::path::PathBuf]| {
        v.iter()
            .map(|x| format!("`{}`", x.display()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "\n\n## Sandbox\n\nYou run in a sandbox. Writable: {} only; use `$TMPDIR` ({}) for scratch files, never `/tmp`. \
Unreadable: {}. Network: only {}. Everything else is read-only. A refusal (`operation not permitted`, \
`Read-only file system`, a refused connection) is this boundary, not a transient error: do not retry it or work around it. \
Search only within the inputs' directories, not `/` or the home directory; what you cannot reach, record as unknown.\n",
        list(&p.allow_write),
        tmp.display(),
        if p.deny_read.is_empty() {
            "none listed".into()
        } else {
            list(&p.deny_read)
        },
        if p.egress.is_empty() {
            "the model API".into()
        } else {
            p.egress.join(", ")
        },
    )
}

pub fn run_with_profile_env(p: &Profile, argv: &[&str]) -> Result<String> {
    let env = match p.env_exec.as_deref() {
        Some(w) => cached_exec_env(w)?,
        None => vec![],
    };
    let out = Command::new(argv[0])
        .args(&argv[1..])
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// [`exec_env`] once per wrapper and process.
fn cached_exec_env(wrapper: &str) -> Result<Vec<(String, String)>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<String, Env>>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(v) = cache.lock().unwrap().get(wrapper) {
        return Ok(v.clone());
    }
    let v = exec_env(wrapper)?;
    cache.lock().unwrap().insert(wrapper.into(), v.clone());
    Ok(v)
}

/// Counting semaphore per profile.
#[derive(Default)]
struct Slots {
    used: Mutex<HashMap<String, usize>>,
    cv: Condvar,
}

impl Slots {
    fn try_acquire(&self, p: &Profile) -> bool {
        let mut u = self.used.lock().unwrap();
        let n = u.entry(p.name.clone()).or_default();
        if *n < p.max_concurrent.max(1) {
            *n += 1;
            true
        } else {
            false
        }
    }
    fn release(&self, p: &Profile) {
        if let Some(n) = self.used.lock().unwrap().get_mut(&p.name) {
            *n = n.saturating_sub(1);
        }
        self.cv.notify_all();
    }
    fn wait(&self) {
        let g = self.used.lock().unwrap();
        let _ = self
            .cv
            .wait_timeout(g, std::time::Duration::from_millis(200));
    }
}

pub struct Pool<'a> {
    pub profiles: Vec<Profile>,
    pub events: &'a Events,
    pub workdir: PathBuf,
    pub jobs: usize,
    /// Required to run an agent: a run without it fails before it starts.
    pub sandbox: Option<Sandbox>,
}

impl Pool<'_> {
    /// Run every task, in parallel up to `jobs`; each task fails over across profiles.
    pub fn run(&self, phase: &str, tasks: &[Task]) -> Result<()> {
        if let Some(s) = &self.events.store {
            s.open_tasks(
                &self.events.scan,
                phase,
                &tasks
                    .iter()
                    .map(|t| (t.id.clone(), t.file.clone()))
                    .collect::<Vec<_>>(),
            )?;
        }
        let queue = Arc::new(Mutex::new(tasks.to_vec()));
        let failures = Arc::new(Mutex::new(Vec::new()));
        let slots = Slots::default();
        // macOS: the kernel's sandbox reports, attributed to runs by their token.
        let monitor = self.sandbox.as_ref().and_then(|_| Monitor::start());
        std::thread::scope(|s| {
            for _ in 0..self.jobs.max(1).min(tasks.len().max(1)) {
                let (queue, failures, slots, monitor) =
                    (queue.clone(), failures.clone(), &slots, monitor.as_ref());
                s.spawn(move || {
                    while let Some(t) = queue.lock().unwrap().pop() {
                        if let Err(e) = self.run_task(phase, &t, slots, monitor) {
                            failures.lock().unwrap().push(format!("{}: {e}", t.id));
                        }
                    }
                });
            }
        });
        if let Some(m) = monitor {
            m.stop();
        }
        let f = failures.lock().unwrap();
        if !f.is_empty() {
            bail!("agent failed — {}", f.join("; "));
        }
        Ok(())
    }

    fn run_task(
        &self,
        phase: &str,
        t: &Task,
        slots: &Slots,
        monitor: Option<&Monitor>,
    ) -> Result<()> {
        let store = self.events.store.clone();
        let scan = self.events.scan.clone();
        let mut last_err = String::from("no harness profile available");
        let mut tried = Vec::new();
        loop {
            let now = unix_now();
            let candidates: Vec<&Profile> = self
                .profiles
                .iter()
                .filter(|p| !tried.contains(&p.name))
                .filter(|p| {
                    store
                        .as_ref()
                        .is_none_or(|s| s.profile_open_until(&p.name).unwrap_or(0) <= now)
                })
                .collect();
            // Every profile tripped: still try the first untried one rather than give up.
            let candidates = if candidates.is_empty() {
                self.profiles
                    .iter()
                    .filter(|p| !tried.contains(&p.name))
                    .take(1)
                    .collect()
            } else {
                candidates
            };
            // All candidates busy: wait for a slot.
            let Some(p) = candidates.into_iter().find(|p| slots.try_acquire(p)) else {
                if self.profiles.iter().all(|p| tried.contains(&p.name)) {
                    if let Some(s) = &store {
                        let _ = s.finish_task(&scan, &t.id, false);
                    }
                    bail!("{last_err}");
                }
                slots.wait();
                continue;
            };
            if let Some(s) = &store {
                let _ = s.claim(&scan, &t.id, &p.name);
            }
            let outcome = self.attempt(phase, t, p, monitor);
            slots.release(p);
            tried.push(p.name.clone());
            match outcome {
                Attempt::Ok => {
                    if let Some(s) = &store {
                        let _ = s.profile_success(&p.name);
                        let _ = s.finish_task(&scan, &t.id, true);
                    }
                    return Ok(());
                }
                Attempt::Failover { error, hard } => {
                    if let Some(s) = &store {
                        let _ = s.profile_failure(&p.name, &error, hard, unix_now());
                        let _ = s.open_tasks_reopen(&scan, &t.id);
                    }
                    self.events.emit(
                        "failover",
                        serde_json::json!({ "task": t.id, "profile": p.name, "error": error }),
                    );
                    last_err = error;
                }
                Attempt::Failed(error) => {
                    if let Some(s) = &store {
                        let _ = s.profile_failure(&p.name, &error, false, unix_now());
                        let _ = s.finish_task(&scan, &t.id, false);
                    }
                    bail!("{error}");
                }
            }
        }
    }

    fn attempt(&self, phase: &str, t: &Task, p: &Profile, monitor: Option<&Monitor>) -> Attempt {
        let argv = shell_words(&p.command);
        if argv.is_empty() {
            return Attempt::Failover {
                error: format!("{}: empty command", p.name),
                hard: true,
            };
        }
        // Fail closed: no sandbox, no agent.
        let Some(sb) = &self.sandbox else {
            return Attempt::Failed(format!(
                "{}: the agent sandbox is required: {}",
                p.name,
                sandbox::INSTALL_HINT
            ));
        };
        // Before the run row: a wrapper failure starts nothing and fails over.
        let extra_env = match p.env_exec.as_deref().map(cached_exec_env).transpose() {
            Ok(v) => v.unwrap_or_default(),
            Err(e) => {
                return Attempt::Failover {
                    error: format!("{}: {e:#}", p.name),
                    hard: true,
                };
            }
        };
        let runs_dir = self.workdir.join("runs");
        let _ = std::fs::create_dir_all(&runs_dir);
        self.events.path_task(&t.id, phase);
        let store = self.events.store.clone();
        let run = store.as_ref().and_then(|s| {
            s.start_run(
                &self.events.scan,
                &t.id,
                phase,
                &p.name,
                &runs_dir.join("pending.jsonl"),
            )
            .ok()
        });
        let transcript = runs_dir.join(format!(
            "{}-{}.jsonl",
            run.unwrap_or(0),
            crate::scan::sanitize(&t.id)
        ));
        let fail = |err: String| {
            if let (Some(s), Some(r)) = (&store, run) {
                let _ = s.end_run(r, "error", None, 0, &Usage::default(), Some(&err));
            }
            Attempt::Failed(err)
        };
        let guard = Recorder {
            events: self.events.clone(),
            task: t.id.clone(),
            run,
        };
        let agent = sandbox::agent_of(&argv[0]);
        let tmp = sandbox::tmp_dir(&t.id, &t.file);
        let settings_file = sandbox::settings_path(&t.id, &t.file);
        let _ = std::fs::create_dir_all(&tmp);
        let mut policy = sb.policy(&t.id, &t.file, agent);
        // A token in the environment signs Claude in: the keychain is not needed.
        let keychain = sb.home.join("Library/Keychains");
        if extra_env
            .iter()
            .any(|(k, _)| k == "CLAUDE_CODE_OAUTH_TOKEN" || k == "ANTHROPIC_API_KEY")
            && keychain.exists()
            && !policy.deny_read.contains(&keychain)
        {
            policy.deny_read.push(keychain);
        }
        let allow = match Allowlist::new(&policy.egress) {
            Ok(a) => a,
            Err(e) => return fail(format!("{}: sandbox: {e:#}", p.name)),
        };
        // Honeytokens: the first one seen kills the run's process group at once.
        let trip = Arc::new(Trip::default());
        let wire = sb.honey.clone().map(|set| {
            let (trip, guard) = (trip.clone(), guard.clone());
            TripWire {
                set,
                trip: Arc::new(move |t| trip.fire(&guard, "connect", &t.location)),
            }
        });
        let g = guard.clone();
        let proxy = match Proxy::start(allow, Arc::new(move |e| g.net(&e)), wire, sb.active.clone())
        {
            Ok(px) => px,
            Err(e) => return fail(format!("{}: sandbox proxy: {e}", p.name)),
        };
        let written = serde_json::to_vec_pretty(&sandbox::settings(
            &policy,
            proxy.http_port,
            proxy.socks_port,
        ))
        .map_err(anyhow::Error::from)
        .and_then(|b| Ok(std::fs::write(&settings_file, b)?));
        if let Err(e) = written {
            proxy.stop();
            return fail(format!(
                "{}: cannot write the sandbox settings {}: {e:#}",
                p.name,
                settings_file.display()
            ));
        }
        let token = sandbox::token();
        if let Some(m) = monitor {
            m.register(&token, guard.clone());
        }
        let cmd = sb.wrap(&settings_file, &token, &tmp, &argv);
        let started = Instant::now();
        let mut command = Command::new(&cmd[0]);
        // Only what the agent needs: the caller's session (terminal multiplexers, other agents' temp dirs) stays out.
        command
            .env_clear()
            .envs(std::env::vars().filter(|(k, _)| inherit_env(k)));
        // macOS /bin/bash 3.2 puts here-documents in the working directory, not TMPDIR, so inside the sandbox they fail; zsh follows TMPPREFIX.
        if std::path::Path::new("/bin/zsh").exists() {
            command
                .env("SHELL", "/bin/zsh")
                .env("CLAUDE_CODE_SHELL", "/bin/zsh");
        }
        command.envs(extra_env.iter().map(|(k, v)| (k, v)));
        // Signed in by a token, Claude needs nothing from the user's home: its own home keeps the user's shell rc
        // (which Claude Code sources for its shell snapshot) and settings out of the run.
        if agent == sandbox::Agent::Claude
            && extra_env
                .iter()
                .any(|(k, _)| k == "CLAUDE_CODE_OAUTH_TOKEN" || k == "ANTHROPIC_API_KEY")
        {
            command
                .env("HOME", &tmp)
                .env("PARSENTRY_HOME", crate::store::home());
        }
        if let Some(t) = sb.honey.as_ref().and_then(|h| h.env()) {
            command.env(crate::honeytoken::ENV_VAR, &t.value);
        }
        // Its own process group, so a honeytoken trip can kill srt and everything under it.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = command
            .args(&cmd[1..])
            .current_dir(&self.workdir)
            .env("PARSENTRY_TASK", &t.id)
            .env("PARSENTRY_PROMPT_FILE", &t.file)
            .env("PARSENTRY_WORKDIR", &self.workdir)
            .env("PARSENTRY_SCAN", &self.events.scan)
            // srt's own name for the temp directory it hands the command (Claude Code reads it
            // too). Not TMPDIR: srt puts its Linux bridge sockets there, and a socket path may
            // not exceed 108 bytes.
            .env("CLAUDE_CODE_TMPDIR", &tmp)
            // Update checks and error reports are not the agent's work. The managed OTEL telemetry is separate and allowed.
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let mut child = match child {
            Ok(c) => c,
            Err(e) => {
                proxy.stop();
                return fail(format!(
                    "{}: cannot start the sandbox {}: {e}; {}",
                    p.name,
                    sb.srt.display(),
                    sandbox::INSTALL_HINT
                ));
            }
        };
        trip.pid
            .store(child.id(), std::sync::atomic::Ordering::SeqCst);
        if let Some(mut stdin) = child.stdin.take() {
            let prompt = format!("{}{}", t.prompt, sandbox_note(&policy, &tmp));
            std::thread::spawn(move || {
                let _ = stdin.write_all(prompt.as_bytes());
            });
        }
        let stderr = child.stderr.take().unwrap();
        let (err_honey, err_trip, err_guard) = (sb.honey.clone(), trip.clone(), guard.clone());
        let err_t = std::thread::spawn(move || {
            let mut tail = String::new();
            let mut refused = String::new();
            for l in std::io::BufReader::new(stderr)
                .lines()
                .map_while(Result::ok)
            {
                if let Some(t) = err_honey.as_ref().and_then(|h| h.find(&l)) {
                    err_trip.fire(&err_guard, "read", &t.location);
                    continue;
                }
                if l.contains("Read-only file system") && refused.len() < 20_000 {
                    refused.push_str(&l);
                    refused.push('\n');
                }
                tail.push_str(&l);
                tail.push('\n');
                if tail.len() > 8000 {
                    tail.drain(..tail.len() - 4000);
                }
            }
            (tail, refused)
        });
        // Linux: srt's CLI keeps no violation log; a refused write shows in the agent's output.
        let mut refused = HashSet::new();
        let report_refused = |text: &str, seen: &mut HashSet<String>| {
            if cfg!(target_os = "macos") {
                return;
            }
            for e in sandbox::denials_in(text) {
                if seen.insert(e.summary()) {
                    guard.fs(&e);
                }
            }
        };
        let mut parser = StreamParser::default();
        let mut raw = std::fs::File::create(&transcript).ok();
        for line in std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
        {
            // A honeytoken in anything the agent said, read or ran: stop it, keep the value out.
            if let Some(t) = sb.honey.as_ref().and_then(|h| h.find(&line)) {
                trip.fire(&guard, "read", &t.location);
                if let Some(f) = raw.as_mut() {
                    let _ = writeln!(f, r#"{{"type":"parsentry","redacted":"honeytoken"}}"#);
                }
                continue;
            }
            if trip.fired().is_some() {
                continue;
            }
            if let Some(f) = raw.as_mut() {
                let _ = writeln!(f, "{line}");
            }
            for b in parser.feed(&line) {
                if b.kind == "tool_result" && b.is_error {
                    report_refused(b.detail.as_deref().unwrap_or(""), &mut refused);
                }
                self.events.transcript(Activity {
                    task: Some(&t.id),
                    run,
                    kind: b.kind,
                    tool: b.tool.as_deref(),
                    tool_use_id: b.tool_use_id.as_deref(),
                    is_error: b.is_error,
                    summary: b.summary,
                    detail: b.detail,
                });
            }
        }
        let status = child.wait();
        let (stderr_tail, stderr_refused) = err_t.join().unwrap_or_default();
        report_refused(&stderr_refused, &mut refused);
        proxy.stop();
        let _ = std::fs::remove_dir_all(&tmp);
        let code = status.as_ref().ok().and_then(|s| s.code());
        let latency = started.elapsed().as_millis();
        let exited_ok = status.map(|s| s.success()).unwrap_or(false) && !parser.result_error;
        // A refused tool call (e.g. no verdict from auto mode's classifier) can end the run in
        // error after the task's output is written: that output is still checked downstream.
        let wrote_output = sandbox::own_outputs(&t.id)
            .iter()
            .filter_map(|o| std::fs::metadata(sandbox::task_dir(&t.file).join(o)).ok())
            .filter_map(|m| m.modified().ok())
            .any(|m| m.elapsed().is_ok_and(|e| e.as_millis() <= latency));
        let ok = exited_ok || (parser.tool_calls > 0 && wrote_output);
        // A honeytoken trip ends the task: no failover, no retry.
        if let Some(location) = trip.fired() {
            let err = format!(
                "{}: honeytoken: the agent read a decoy outside its task ({location}); the run was stopped",
                p.name
            );
            if let (Some(s), Some(r)) = (&store, run) {
                let _ = s.end_run(r, "honeytoken", code, latency, &parser.usage, Some(&err));
                let _ = s.set_transcript(r, &transcript);
            }
            return Attempt::Failed(err);
        }
        let err_text = (!ok).then(|| {
            let tail = parser.last_error.clone().unwrap_or_else(|| {
                stderr_tail
                    .trim()
                    .lines()
                    .rev()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(" | ")
            });
            format!("{} exited {:?}: {}", p.name, code, tail)
        });
        let before_first_tool = parser.tool_calls == 0;
        let status_s = if ok {
            "ok"
        } else if before_first_tool {
            "failover"
        } else {
            "error"
        };
        if let (Some(s), Some(r)) = (&store, run) {
            let _ = s.end_run(
                r,
                status_s,
                code,
                latency,
                &parser.usage,
                err_text.as_deref(),
            );
            let _ = s.set_transcript(r, &transcript);
        }
        match err_text {
            None => Attempt::Ok,
            Some(e) if before_first_tool => {
                let l = format!("{e}\n{stderr_tail}").to_lowercase();
                let hard = [
                    "usage limit",
                    "rate limit",
                    "credit",
                    "quota",
                    "401",
                    "unauthorized",
                    "authentication",
                    "not logged in",
                    "invalid api key",
                ]
                .iter()
                .any(|w| l.contains(w));
                Attempt::Failover { error: e, hard }
            }
            Some(e) => Attempt::Failed(e),
        }
    }
}

/// A honeytoken trip of one run: where the decoy was, and the process group to kill.
#[derive(Default)]
struct Trip {
    hit: Mutex<Option<String>>,
    pid: std::sync::atomic::AtomicU32,
}

impl Trip {
    /// Record the first trip and kill the run's process group (srt and the agent under it).
    fn fire(&self, guard: &Recorder, op: &str, location: &str) {
        {
            let mut hit = self.hit.lock().unwrap();
            if hit.is_some() {
                return;
            }
            *hit = Some(location.to_string());
        }
        let pid = self.pid.load(std::sync::atomic::Ordering::SeqCst);
        if pid > 0 {
            let _ = Command::new("kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .stderr(Stdio::null())
                .status();
        }
        guard.honeytoken(op, location);
    }
    fn fired(&self) -> Option<String> {
        self.hit.lock().unwrap().clone()
    }
}

enum Attempt {
    Ok,
    Failover { error: String, hard: bool },
    Failed(String),
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// One transcript block derived from a harness stream line.
#[derive(Debug, PartialEq)]
pub struct Block {
    pub kind: &'static str,
    pub tool: Option<String>,
    pub tool_use_id: Option<String>,
    pub is_error: bool,
    pub summary: String,
    pub detail: Option<String>,
}

/// Parses Claude Code `stream-json`, Codex `exec --json`, and plain text.
#[derive(Default)]
pub struct StreamParser {
    pub usage: Usage,
    pub tool_calls: usize,
    pub result_error: bool,
    pub last_error: Option<String>,
}

fn first_line(s: &str) -> String {
    let l = s.trim().lines().next().unwrap_or("");
    if l.chars().count() > 200 {
        format!("{}…", l.chars().take(200).collect::<String>())
    } else {
        l.to_string()
    }
}

fn block(kind: &'static str, summary: String, detail: Option<String>) -> Block {
    Block {
        kind,
        tool: None,
        tool_use_id: None,
        is_error: false,
        summary,
        detail,
    }
}

impl StreamParser {
    pub fn feed(&mut self, line: &str) -> Vec<Block> {
        let line = line.trim();
        if line.is_empty() {
            return vec![];
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return vec![block("log", first_line(line), Some(line.to_string()))];
        };
        let ty = v["type"].as_str().unwrap_or("");
        match ty {
            // ---- Claude Code stream-json ----
            "system" => {
                if let Some(m) = v["model"].as_str() {
                    self.usage.model = Some(m.into());
                }
                if let Some(s) = v["session_id"].as_str() {
                    self.usage.session = Some(s.into());
                }
                vec![]
            }
            "assistant" | "user" => {
                let mut out = Vec::new();
                for c in v["message"]["content"].as_array().into_iter().flatten() {
                    match c["type"].as_str().unwrap_or("") {
                        "text" => {
                            let t = c["text"].as_str().unwrap_or("");
                            out.push(block("text", first_line(t), Some(t.into())));
                        }
                        "thinking" => {
                            let t = c["thinking"].as_str().unwrap_or("");
                            if !t.is_empty() {
                                out.push(block("thinking", first_line(t), Some(t.into())));
                            }
                        }
                        "tool_use" => {
                            self.tool_calls += 1;
                            let name = c["name"].as_str().unwrap_or("tool").to_string();
                            let input = &c["input"];
                            let hint = [
                                "file_path",
                                "command",
                                "pattern",
                                "path",
                                "description",
                                "url",
                            ]
                            .iter()
                            .find_map(|k| input[k].as_str())
                            .unwrap_or("");
                            out.push(Block {
                                kind: "tool_use",
                                tool: Some(name.clone()),
                                tool_use_id: c["id"].as_str().map(String::from),
                                is_error: false,
                                summary: first_line(&format!("{name} {hint}")),
                                detail: Some(input.to_string()),
                            });
                        }
                        "tool_result" => {
                            let text = match &c["content"] {
                                Value::String(s) => s.clone(),
                                Value::Array(a) => a
                                    .iter()
                                    .filter_map(|x| x["text"].as_str())
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                                other => other.to_string(),
                            };
                            out.push(Block {
                                kind: "tool_result",
                                tool: None,
                                tool_use_id: c["tool_use_id"].as_str().map(String::from),
                                is_error: c["is_error"].as_bool().unwrap_or(false),
                                summary: first_line(&text),
                                detail: Some(text.chars().take(20_000).collect()),
                            });
                        }
                        _ => {}
                    }
                }
                out
            }
            "result" => {
                let u = &v["usage"];
                self.usage.input_tokens = u["input_tokens"].as_i64().unwrap_or(0);
                self.usage.output_tokens = u["output_tokens"].as_i64().unwrap_or(0);
                self.usage.cache_read = u["cache_read_input_tokens"].as_i64().unwrap_or(0);
                self.usage.cache_write = u["cache_creation_input_tokens"].as_i64().unwrap_or(0);
                self.usage.cost_usd = v["total_cost_usd"].as_f64();
                let is_error = v["is_error"].as_bool().unwrap_or(false)
                    || v["subtype"].as_str().is_some_and(|s| s != "success");
                let text = v["result"].as_str().unwrap_or("").to_string();
                if is_error {
                    self.result_error = true;
                    self.last_error = Some(first_line(&text));
                }
                vec![Block {
                    kind: "result",
                    tool: None,
                    tool_use_id: None,
                    is_error,
                    summary: first_line(&text),
                    detail: Some(text),
                }]
            }
            // ---- Codex exec --json ----
            "thread.started" => {
                self.usage.session = v["thread_id"].as_str().map(String::from);
                vec![]
            }
            "item.started" | "item.completed" => {
                let it = &v["item"];
                let id = it["id"].as_str().map(String::from);
                match (ty, it["type"].as_str().unwrap_or("")) {
                    ("item.completed", "agent_message") => {
                        let t = it["text"].as_str().unwrap_or("");
                        vec![block("text", first_line(t), Some(t.into()))]
                    }
                    ("item.completed", "reasoning") => {
                        let t = it["text"].as_str().unwrap_or("");
                        vec![block("thinking", first_line(t), Some(t.into()))]
                    }
                    (
                        "item.started",
                        kind @ ("command_execution" | "file_change" | "mcp_tool_call"
                        | "web_search"),
                    ) => {
                        self.tool_calls += 1;
                        let hint = it["command"]
                            .as_str()
                            .or(it["query"].as_str())
                            .unwrap_or("");
                        vec![Block {
                            kind: "tool_use",
                            tool: Some(kind.into()),
                            tool_use_id: id,
                            is_error: false,
                            summary: first_line(&format!("{kind} {hint}")),
                            detail: Some(it.to_string()),
                        }]
                    }
                    (
                        "item.completed",
                        "command_execution" | "file_change" | "mcp_tool_call" | "web_search",
                    ) => {
                        let out = it["aggregated_output"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| it.to_string());
                        let failed = it["status"].as_str() == Some("failed")
                            || it["exit_code"].as_i64().is_some_and(|c| c != 0);
                        vec![Block {
                            kind: "tool_result",
                            tool: None,
                            tool_use_id: id,
                            is_error: failed,
                            summary: first_line(&out),
                            detail: Some(out.chars().take(20_000).collect()),
                        }]
                    }
                    _ => vec![],
                }
            }
            "turn.completed" => {
                let u = &v["usage"];
                self.usage.input_tokens += u["input_tokens"].as_i64().unwrap_or(0);
                self.usage.cache_read += u["cached_input_tokens"].as_i64().unwrap_or(0);
                self.usage.output_tokens += u["output_tokens"].as_i64().unwrap_or(0);
                vec![]
            }
            "turn.failed" | "error" => {
                let msg = v["error"]["message"]
                    .as_str()
                    .or(v["message"].as_str())
                    .unwrap_or("error")
                    .to_string();
                self.result_error = true;
                self.last_error = Some(first_line(&msg));
                vec![Block {
                    kind: "result",
                    tool: None,
                    tool_use_id: None,
                    is_error: true,
                    summary: first_line(&msg),
                    detail: Some(msg),
                }]
            }
            _ => vec![],
        }
    }
}

/// Minimal POSIX-ish word splitting with single and double quotes.
pub fn shell_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn audit_tunes_only_model_and_effort_of_agent_profiles() {
        let mut d: serde_yaml::Value = serde_yaml::from_str(
            "profiles:\n- name: a\n  agent: claude\n  env_exec: x --\n- name: c\n  command: claude -p\n",
        )
        .unwrap();
        super::tune_doc(&mut d, "a", Some("m-1"), Some("high")).unwrap();
        let p = &d["profiles"][0];
        assert_eq!(p["model"].as_str(), Some("m-1"));
        assert_eq!(p["effort"].as_str(), Some("high"));
        assert_eq!(p["env_exec"].as_str(), Some("x --"));
        assert!(super::tune_doc(&mut d, "c", Some("m"), None).is_err());
        assert!(super::tune_doc(&mut d, "zz", Some("m"), None).is_err());
        assert!(super::tune_doc(&mut d, "a", Some("m --dangerous"), None).is_err());
    }

    use super::*;

    #[test]
    fn harness_config_has_a_language() {
        let c: HarnessConfig = serde_yaml::from_str("language: ja\nprofiles: []\n").unwrap();
        assert_eq!(c.language.as_deref(), Some("ja"));
        let c: HarnessConfig = serde_yaml::from_str("profiles: []\n").unwrap();
        assert_eq!(c.language, None);
    }

    #[test]
    fn exec_env_passes_only_what_the_wrapper_sets() {
        let v = exec_env("/usr/bin/env PARSENTRY_T_SECRET=s3").unwrap();
        assert_eq!(v, vec![("PARSENTRY_T_SECRET".into(), "s3".into())]);
        let e = exec_env("/usr/bin/false").unwrap_err().to_string();
        assert!(e.contains("failed"));
    }

    fn prof(command: &str) -> Profile {
        Profile {
            name: "x".into(),
            command: command.into(),
            priority: 0,
            max_concurrent: 4,
            agent: None,
            env_exec: None,
            model: None,
            effort: None,
        }
    }

    #[test]
    fn warns_for_an_old_claude_command() {
        let old = prof("claude -p --output-format stream-json --verbose --permission-mode auto");
        let m = command_problem(&old).unwrap();
        assert!(m.contains(CLAUDE_COMMAND), "{m}");
        assert!(command_problem(&prof(CLAUDE_COMMAND)).is_none());
        let partial = prof(
            r#"claude -p --settings '{"sandbox":{"enabled":false},"permissions":{"allow":["Read"]}}'"#,
        );
        assert!(command_problem(&partial).is_some());
    }

    #[test]
    fn warns_for_an_old_codex_command() {
        let m = command_problem(&prof("codex exec --json --full-auto -")).unwrap();
        assert!(m.contains(CODEX_COMMAND), "{m}");
        assert!(command_problem(&prof(CODEX_COMMAND)).is_none());
        assert!(command_problem(&prof("/usr/bin/codex exec -s danger-full-access -")).is_none());
        assert!(command_problem(&prof("my-agent --full-auto")).is_none());
    }

    #[test]
    fn splits_words() {
        assert_eq!(
            shell_words("claude -p --x 'a b' \"c\""),
            vec!["claude", "-p", "--x", "a b", "c"]
        );
        assert_eq!(shell_words("  "), Vec::<String>::new());
    }

    #[test]
    fn parses_claude_stream() {
        let mut p = StreamParser::default();
        assert!(
            p.feed(
                r#"{"type":"system","subtype":"init","model":"claude-opus-5-5","session_id":"s1"}"#
            )
            .is_empty()
        );
        let b = p.feed(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Reading inputs"},{"type":"tool_use","id":"tu1","name":"Read","input":{"file_path":"/x/controls.md"}}]}}"#);
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].summary, "Read /x/controls.md");
        assert_eq!(b[1].tool_use_id.as_deref(), Some("tu1"));
        let r = p.feed(r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"tu1","content":[{"type":"text","text":"Controls"}]}]}}"#);
        assert_eq!(r[0].kind, "tool_result");
        p.feed(r#"{"type":"result","subtype":"success","is_error":false,"result":"done","total_cost_usd":0.42,"usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":30,"cache_creation_input_tokens":40}}"#);
        assert_eq!(
            p.usage,
            Usage {
                model: Some("claude-opus-5-5".into()),
                session: Some("s1".into()),
                input_tokens: 10,
                output_tokens: 20,
                cache_read: 30,
                cache_write: 40,
                cost_usd: Some(0.42)
            }
        );
        assert_eq!(p.tool_calls, 1);
        assert!(!p.result_error);
    }

    #[test]
    fn parses_codex_stream() {
        let mut p = StreamParser::default();
        p.feed(r#"{"type":"thread.started","thread_id":"t1"}"#);
        let b = p.feed(r#"{"type":"item.started","item":{"id":"i1","type":"command_execution","command":"cat a.md"}}"#);
        assert_eq!(b[0].kind, "tool_use");
        let b = p.feed(r#"{"type":"item.completed","item":{"id":"i1","type":"command_execution","aggregated_output":"x","exit_code":1,"status":"failed"}}"#);
        assert!(b[0].is_error);
        p.feed(r#"{"type":"turn.completed","usage":{"input_tokens":5,"cached_input_tokens":2,"output_tokens":3}}"#);
        assert_eq!(
            (
                p.usage.input_tokens,
                p.usage.cache_read,
                p.usage.output_tokens
            ),
            (5, 2, 3)
        );
        assert_eq!(p.feed("plain text")[0].kind, "log");
    }
}
