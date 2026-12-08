//! The agent sandbox. Every harness run executes inside Anthropic's sandbox-runtime
//! (`srt`): there is no unsandboxed mode, and a missing or broken `srt` fails the scan
//! before any agent starts.
//!
//! * **Filesystem**: the run may write only its task directory (minus what already
//!   exists there that is not its own output), its temp directory, the parsentry
//!   database files (for `parsentry broadcast` / `path add`) and the agent CLI's own
//!   state directory (minus the files that configure what runs later: settings, hooks,
//!   MCP servers). Credential stores (`~/.ssh`, `~/.aws`, `~/.config/gh`, …, the
//!   keychain) are unreadable; the scan inputs are readable.
//! * **Network**: `srt` confines the process to two loopback ports (`httpProxyPort`,
//!   `socksProxyPort`) served by [`Proxy`], a logging HTTP CONNECT + SOCKS5 proxy
//!   started per run. It allows a destination only when `host:port` matches the
//!   allowlist (the model API hosts for the agent, `egress:` in harness.yaml, and the
//!   scan's `url:` inputs), and connects to the address it checked. No TLS
//!   interception: the decision is made on the CONNECT host:port.
//! * **Logging**: every decision, and every filesystem denial seen, becomes a `guard`
//!   activity row attributed to the task and run. Allowed connections are recorded when
//!   they close, with the bytes each way.

use crate::events::Events;
use crate::store::Activity;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How to get `srt`, for every error that is about not having it.
pub const INSTALL_HINT: &str = "install sandbox-runtime with `npm install -g @anthropic-ai/sandbox-runtime` (on Linux also bubblewrap, socat and ripgrep), or set PARSENTRY_SRT to the srt executable";

/// Environment variable whose value attributes macOS sandbox violations to a run.
const TOKEN_VAR: &str = "PARSENTRY_GUARD";

/// The `srt` executable: `$PARSENTRY_SRT`, else `srt` on PATH.
pub fn locate() -> Result<PathBuf> {
    if let Some(p) = std::env::var_os("PARSENTRY_SRT").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
        bail!(
            "PARSENTRY_SRT={} does not exist; the agent sandbox is required: {INSTALL_HINT}",
            p.display()
        );
    }
    std::env::var_os("PATH")
        .and_then(|p| {
            std::env::split_paths(&p)
                .map(|d| d.join("srt"))
                .find(|f| f.is_file())
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "the agent sandbox is required and sandbox-runtime (srt) was not found on PATH: {INSTALL_HINT}"
            )
        })
}

/// The installed srt's version, if it answers.
pub fn version(srt: &Path) -> Option<String> {
    let o = Command::new(srt).arg("--version").output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// What an agent run needs beyond its task: found once per scan by [`Sandbox::prepare`].
#[derive(Clone, Debug)]
pub struct Sandbox {
    pub srt: PathBuf,
    /// `egress:` from harness.yaml plus the scan's `url:` inputs.
    pub egress: Vec<String>,
    /// Local scan inputs: readable even inside a denied region.
    pub inputs: Vec<PathBuf>,
    /// The parsentry database the agent reports to.
    pub db: PathBuf,
    pub home: PathBuf,
    /// This scan's honeytokens, planted in the work directory.
    pub honey: Option<Arc<crate::honeytoken::Set>>,
    /// The targets selected for active verification (`active.json`); none: passive.
    pub active: Option<Arc<crate::active::Broker>>,
}

impl Sandbox {
    /// Locate srt and check it can run a command here; fail closed otherwise.
    pub fn prepare(inputs: &[String], workdir: &Path, config_egress: &[String]) -> Result<Self> {
        let srt = locate()?;
        let mut egress = config_egress.to_vec();
        egress.extend(inputs.iter().filter_map(|i| input_egress(i)));
        for e in &egress {
            Rule::parse(e).with_context(|| format!("egress entry {e:?}"))?;
        }
        let home = dirs::home_dir().context("no home directory")?;
        let sb = Sandbox {
            srt,
            egress,
            inputs: inputs
                .iter()
                .map(Path::new)
                .filter(|p| p.exists())
                .filter_map(|p| p.canonicalize().ok())
                .collect(),
            db: crate::store::home().join("parsentry.db"),
            home,
            honey: Some(Arc::new(crate::honeytoken::Set::plant(workdir)?)),
            active: crate::active::Scope::load(workdir)
                .map(|s| Arc::new(crate::active::Broker::new(s))),
        };
        sb.smoke(workdir)?;
        Ok(sb)
    }

    /// Run `true` under srt with a minimal policy: proves srt and its platform
    /// dependencies (bubblewrap, socat on Linux) work before any agent starts.
    fn smoke(&self, workdir: &Path) -> Result<()> {
        let f = workdir.join(".srt-smoke.json");
        let settings = json!({
            "network": { "allowedDomains": [], "deniedDomains": [] },
            "filesystem": { "denyRead": [], "allowWrite": [], "denyWrite": [] },
        });
        std::fs::write(&f, serde_json::to_vec_pretty(&settings)?)?;
        let out = Command::new(&self.srt)
            .arg("--settings")
            .arg(&f)
            .args(["--", "/bin/sh", "-c", "exit 0"])
            .stdin(Stdio::null())
            .output();
        let _ = std::fs::remove_file(&f);
        let out = out.with_context(|| {
            format!(
                "cannot run {}: the agent sandbox is required: {INSTALL_HINT}",
                self.srt.display()
            )
        })?;
        if !out.status.success() {
            bail!(
                "the agent sandbox does not work here ({} exited {:?}: {}); {INSTALL_HINT}",
                self.srt.display(),
                out.status.code(),
                String::from_utf8_lossy(&out.stderr)
                    .trim()
                    .lines()
                    .last()
                    .unwrap_or("")
            );
        }
        Ok(())
    }
}

/// `url:https://host:port/…` → `host:port`, the only destination a `url:` input approves.
pub fn input_egress(input: &str) -> Option<String> {
    let url = input.strip_prefix("url:")?;
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = split_host_port(authority, default)?;
    Some(format!("{}:{port}", host_literal(&host)))
}

/// Which agent CLI a command runs, by its program name.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Agent {
    Claude,
    Codex,
    Other,
}

pub fn agent_of(argv0: &str) -> Agent {
    match Path::new(argv0).file_name().and_then(|f| f.to_str()) {
        Some("claude") => Agent::Claude,
        Some("codex") => Agent::Codex,
        _ => Agent::Other,
    }
}

/// The hosts an agent CLI needs to reach its model: its API and its sign-in refresh.
/// The organization's managed Claude Code settings (admin-owned, outside the user's reach).
const MANAGED_SETTINGS: &[&str] = &[
    "/Library/Application Support/ClaudeCode/managed-settings.json",
    "/etc/claude-code/managed-settings.json",
];

/// The OTLP endpoints the managed settings send telemetry to: organization monitoring, never cut off by the sandbox.
pub fn managed_otel_hosts() -> Vec<String> {
    MANAGED_SETTINGS
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter_map(|t| serde_json::from_str::<Value>(&t).ok())
        .flat_map(|v| otel_hosts(&v))
        .collect()
}

fn otel_hosts(settings: &Value) -> Vec<String> {
    let Some(env) = settings.get("env").and_then(Value::as_object) else {
        return vec![];
    };
    env.iter()
        .filter(|(k, _)| k.starts_with("OTEL_EXPORTER_OTLP_") && k.ends_with("ENDPOINT"))
        .filter_map(|(_, v)| v.as_str())
        .filter_map(|u| {
            let (scheme, rest) = u.split_once("://")?;
            let host = rest.split(['/', '?']).next()?;
            if host.is_empty() || host.contains('@') {
                return None;
            }
            Some(if host.contains(':') {
                host.to_string()
            } else {
                format!("{host}:{}", if scheme == "http" { 80 } else { 443 })
            })
        })
        .collect()
}

pub fn model_hosts(agent: Agent) -> &'static [&'static str] {
    match agent {
        Agent::Claude => &[
            "api.anthropic.com:443",
            "console.anthropic.com:443",
            "platform.claude.com:443",
        ],
        Agent::Codex => &[
            "api.openai.com:443",
            "chatgpt.com:443",
            "auth.openai.com:443",
        ],
        Agent::Other => &[],
    }
}

/// Credential stores no agent may read (relative to home).
const SECRETS: &[&str] = &[
    ".ssh",
    ".aws",
    ".config/gh",
    ".netrc",
    ".docker",
    ".kube",
    ".gnupg",
    ".git-credentials",
    ".config/gcloud",
    ".azure",
];

/// Agent CLI state that decides what runs outside the sandbox later (hooks, MCP
/// servers, instructions): writable state directories, but never these.
const CLAUDE_CONFIG: &[&str] = &[
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".claude/CLAUDE.md",
    ".claude/hooks",
    ".claude/commands",
    ".claude/agents",
    ".claude/skills",
    ".claude/plugins",
    ".claude/output-styles",
    ".claude/rules",
    ".claude.json",
];
const CODEX_CONFIG: &[&str] = &[".codex/config.toml", ".codex/AGENTS.md", ".codex/rules"];

/// The filesystem and network policy of one run.
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    pub allow_write: Vec<PathBuf>,
    pub deny_write: Vec<PathBuf>,
    pub deny_read: Vec<PathBuf>,
    pub allow_read: Vec<PathBuf>,
    pub egress: Vec<String>,
}

/// The files of the task directory a task writes. Everything else that already exists
/// there (corpus, check results, transcripts, other tasks' outputs, prompts) is read-only.
pub fn own_outputs(task: &str) -> &'static [&'static str] {
    match task {
        "model" | "fix" => &["model"],
        "inventory" => &["inventory.json"],
        "translate" => &["translate.result.json"],
        "attack" => &["attack.result.json"],
        "flows" => &["flows.result.json"],
        _ if task.starts_with("assets-") => &["result.json"],
        _ => &["result.json"],
    }
}

/// The task directory: where its prompt file is.
pub fn task_dir(prompt_file: &Path) -> PathBuf {
    prompt_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// The run's temp directory (TMPDIR), inside the task directory.
pub fn tmp_dir(task: &str, prompt_file: &Path) -> PathBuf {
    task_dir(prompt_file).join(format!(".tmp-{}", crate::scan::sanitize(task)))
}

/// The srt settings file of a task, beside its prompt.
pub fn settings_path(task: &str, prompt_file: &Path) -> PathBuf {
    task_dir(prompt_file).join(format!(".srt-{}.json", crate::scan::sanitize(task)))
}

impl Sandbox {
    /// The policy for one task run by `agent`.
    pub fn policy(&self, task: &str, prompt_file: &Path, agent: Agent) -> Policy {
        let dir = task_dir(prompt_file);
        let tmp = tmp_dir(task, prompt_file);
        let settings = settings_path(task, prompt_file);
        let own = own_outputs(task);
        let mut deny_write: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                let n = e.file_name();
                let n = n.to_string_lossy();
                !own.contains(&n.as_ref()) && e.path() != tmp
            })
            .map(|e| e.path())
            .collect();
        deny_write.push(settings);
        deny_write.sort();
        deny_write.dedup();
        let mut allow_write = vec![dir, tmp];
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut p = self.db.clone().into_os_string();
            p.push(suffix);
            allow_write.push(PathBuf::from(p));
        }
        let home = &self.home;
        match agent {
            Agent::Claude => {
                allow_write.push(
                    std::env::var_os("CLAUDE_CONFIG_DIR")
                        .map(PathBuf::from)
                        .unwrap_or_else(|| home.join(".claude")),
                );
                // Its version locks and its log cache.
                allow_write.push(home.join(".local/state/claude"));
                allow_write.push(home.join("Library/Caches/claude-cli-nodejs"));
                deny_write.extend(CLAUDE_CONFIG.iter().map(|r| home.join(r)));
            }
            Agent::Codex => {
                allow_write.push(
                    std::env::var_os("CODEX_HOME")
                        .map(PathBuf::from)
                        .unwrap_or_else(|| home.join(".codex")),
                );
                deny_write.extend(CODEX_CONFIG.iter().map(|r| home.join(r)));
            }
            Agent::Other => {}
        }
        let mut deny_read: Vec<PathBuf> = SECRETS.iter().map(|r| home.join(r)).collect();
        if !keychain_needed(agent) {
            deny_read.push(home.join("Library/Keychains"));
        }
        // Only what exists: on Linux a deny over a missing path is a mount point srt has to make.
        deny_read.retain(|p| p.exists());
        let mut egress: Vec<String> = model_hosts(agent).iter().map(|s| s.to_string()).collect();
        if agent == Agent::Claude {
            egress.extend(managed_otel_hosts());
        }
        egress.extend(self.egress.iter().cloned());
        egress.dedup();
        Policy {
            allow_write,
            deny_write,
            deny_read,
            allow_read: self.inputs.clone(),
            egress,
        }
    }

    /// `srt --settings <file> -- env PARSENTRY_GUARD=<token> TMPDIR=<tmp> <argv…>`. srt sets
    /// TMPDIR to its own default; the inner `env` puts the run's temp directory back.
    pub fn wrap(&self, settings: &Path, token: &str, tmp: &Path, argv: &[String]) -> Vec<String> {
        let mut v = vec![
            self.srt.display().to_string(),
            "--settings".into(),
            settings.display().to_string(),
            "--".into(),
            "/usr/bin/env".into(),
            format!("{TOKEN_VAR}={token}"),
            format!("TMPDIR={}", tmp.display()),
            // zsh's here-documents (agents' shell tools) go to TMPPREFIX, /tmp/zsh by default.
            format!("TMPPREFIX={}/zsh", tmp.display()),
            // The agent's shell tool must not run the user's zsh startup files (their hooks).
            format!("ZDOTDIR={}", tmp.display()),
        ];
        v.extend(argv.iter().cloned());
        v
    }
}

/// Claude Code signs in through the macOS keychain unless it has a key or token in the
/// environment; denying the keychain would sign it out.
fn keychain_needed(agent: Agent) -> bool {
    cfg!(target_os = "macos")
        && agent == Agent::Claude
        && std::env::var_os("ANTHROPIC_API_KEY").is_none()
        && std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN").is_none()
}

/// srt settings for a policy, with the network confined to the logging proxy.
pub fn settings(p: &Policy, http_port: u16, socks_port: u16) -> Value {
    let paths =
        |v: &[PathBuf]| -> Vec<String> { v.iter().map(|p| p.display().to_string()).collect() };
    json!({
        "network": {
            // Enforced by the proxy (srt does not filter when the proxy is external);
            // kept here so the settings file says what the run may reach.
            "allowedDomains": p.egress,
            "deniedDomains": [],
            "httpProxyPort": http_port,
            "socksProxyPort": socks_port,
        },
        "filesystem": {
            "denyRead": paths(&p.deny_read),
            "allowRead": paths(&p.allow_read),
            "allowWrite": paths(&p.allow_write),
            "denyWrite": paths(&p.deny_write),
        },
    })
}

/// A random hex token from the OS.
pub fn token() -> String {
    let mut b = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut b);
    } else {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
            ^ (std::process::id() as u128) << 64;
        b = n.to_le_bytes();
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

// ---------------------------------------------------------------- allowlist

/// One allowlist entry: `host`, `*.domain` (subdomains only), an IP literal, each with
/// an optional `:port` (without one, any port) — the grammar of srt's `allowedDomains`.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    host: String,
    wildcard: bool,
    port: Option<u16>,
    text: String,
}

impl Rule {
    pub fn parse(s: &str) -> Result<Rule> {
        let t = s.trim();
        if t.is_empty() || t.contains('/') || t.contains("://") {
            bail!("expected host, *.domain or an IP, with an optional :port");
        }
        let (host, port) = if let Some(rest) = t.strip_prefix('[') {
            let (h, after) = rest.split_once(']').context("unclosed [")?;
            let port = match after.strip_prefix(':') {
                Some(p) => Some(p.parse::<u16>().context("bad port")?),
                None if after.is_empty() => None,
                None => bail!("unexpected text after ]"),
            };
            (h.to_string(), port)
        } else if t.matches(':').count() > 1 {
            bail!("bracket IPv6 literals: [::1]:443");
        } else if let Some((h, p)) = t.rsplit_once(':') {
            (h.to_string(), Some(p.parse::<u16>().context("bad port")?))
        } else {
            (t.to_string(), None)
        };
        let host = host.to_ascii_lowercase();
        let (wildcard, host) = match host.strip_prefix("*.") {
            Some(h) => (true, h.to_string()),
            None => (false, host),
        };
        if host.is_empty() || host.contains('*') {
            bail!("a wildcard is only allowed as a leading *.");
        }
        Ok(Rule {
            host,
            wildcard,
            port,
            text: t.to_string(),
        })
    }

    fn matches(&self, host: &str, port: u16) -> bool {
        if self.port.is_some_and(|p| p != port) {
            return false;
        }
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if self.wildcard {
            host.len() > self.host.len() + 1
                && host.ends_with(&self.host)
                && host.as_bytes()[host.len() - self.host.len() - 1] == b'.'
        } else {
            host == self.host
        }
    }

    fn is_ip(&self) -> bool {
        self.host.parse::<IpAddr>().is_ok()
    }
}

/// Addresses an allowed *name* may not resolve to: this host, link-local, metadata.
fn forbidden(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            v.is_loopback()
                || v.is_unspecified()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_broadcast()
                || v.octets()[0] == 0
                || v == Ipv4Addr::new(100, 100, 100, 200)
                || v == Ipv4Addr::new(168, 63, 129, 16)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return forbidden(IpAddr::V4(m));
            }
            v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || (v.segments()[0] & 0xffc0) == 0xfe80
                || v == "fd00:ec2::254".parse::<Ipv6Addr>().unwrap()
        }
    }
}

/// The allowlist of one run.
#[derive(Debug, Clone, Default)]
pub struct Allowlist(Vec<Rule>);

impl Allowlist {
    pub fn new(entries: &[String]) -> Result<Self> {
        Ok(Allowlist(
            entries
                .iter()
                .map(|e| Rule::parse(e).with_context(|| format!("egress entry {e:?}")))
                .collect::<Result<_>>()?,
        ))
    }

    /// Allow (with the addresses to dial, checked) or deny (with why).
    pub fn decide(&self, host: &str, port: u16) -> Result<(String, Vec<SocketAddr>), String> {
        let Some(rule) = self.0.iter().find(|r| r.matches(host, port)) else {
            return Err("not in the allowlist".into());
        };
        if let Ok(ip) = host.parse::<IpAddr>() {
            if !rule.is_ip() && forbidden(ip) {
                return Err("a local address".into());
            }
            return Ok((rule.text.clone(), vec![SocketAddr::new(ip, port)]));
        }
        use std::net::ToSocketAddrs;
        let addrs: Vec<SocketAddr> = match (host, port).to_socket_addrs() {
            Ok(a) => a.collect(),
            Err(e) => return Err(format!("cannot resolve: {e}")),
        };
        let ok: Vec<SocketAddr> = addrs
            .iter()
            .copied()
            .filter(|a| !forbidden(a.ip()))
            .collect();
        if ok.is_empty() {
            return Err("resolves to a local address".into());
        }
        Ok((rule.text.clone(), ok))
    }
}

// ---------------------------------------------------------------- proxy

/// One network decision, for the activity log.
#[derive(Debug, Clone, PartialEq)]
pub struct NetEvent {
    pub allow: bool,
    pub host: String,
    pub port: u16,
    /// `connect` (HTTP CONNECT), `http` (plain HTTP request) or `socks`.
    pub via: &'static str,
    pub rule: Option<String>,
    pub reason: Option<String>,
    /// Bytes client → destination and back; set when an allowed connection closes.
    pub bytes_up: Option<u64>,
    pub bytes_down: Option<u64>,
    pub ms: Option<u64>,
}

impl NetEvent {
    pub fn summary(&self) -> String {
        if self.via == "probe" {
            return format!(
                "{} probe {}",
                if self.allow { "allow" } else { "deny" },
                self.rule.as_deref().unwrap_or("")
            );
        }
        format!(
            "{} {}:{}",
            if self.allow { "allow" } else { "deny" },
            host_literal(&self.host),
            self.port
        )
    }
    pub fn detail(&self) -> Value {
        json!({
            "guard": "net",
            "decision": if self.allow { "allow" } else { "deny" },
            "target": format!("{}:{}", host_literal(&self.host), self.port),
            "host": self.host,
            "port": self.port,
            "via": self.via,
            "rule": self.rule,
            "reason": self.reason,
            "bytes_up": self.bytes_up,
            "bytes_down": self.bytes_down,
            "ms": self.ms,
        })
    }
}

pub type NetSink = Arc<dyn Fn(NetEvent) + Send + Sync>;

/// Honeytoken hosts on the egress path: a destination naming one is refused and trips
/// the run, and is not logged as a connection (the host is a token).
#[derive(Clone)]
pub struct TripWire {
    pub set: Arc<crate::honeytoken::Set>,
    pub trip: Arc<dyn Fn(&crate::honeytoken::Token) + Send + Sync>,
}

/// A logging HTTP CONNECT + SOCKS5 proxy on loopback, for one run.
pub struct Proxy {
    pub http_port: u16,
    pub socks_port: u16,
    stop: Arc<AtomicBool>,
    conns: Conns,
    threads: Vec<std::thread::JoinHandle<()>>,
    handlers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
}

/// The sockets of each open connection, to cut them when the run ends.
type Conns = Arc<Mutex<HashMap<u64, Vec<TcpStream>>>>;

#[derive(Clone)]
struct Ctx {
    allow: Arc<Allowlist>,
    /// The scan's selected targets, for `parsentry probe` (none: the scan is passive).
    active: Option<Arc<crate::active::Broker>>,
    sink: NetSink,
    wire: Option<TripWire>,
    conns: Conns,
    /// This connection's key in `conns`.
    id: u64,
}

impl Ctx {
    fn track(&self, s: &TcpStream) {
        if let Ok(c) = s.try_clone() {
            self.conns
                .lock()
                .unwrap()
                .entry(self.id)
                .or_default()
                .push(c);
        }
    }
    /// Close every socket of this connection and forget them.
    fn done(&self) {
        for c in self
            .conns
            .lock()
            .unwrap()
            .remove(&self.id)
            .unwrap_or_default()
        {
            let _ = c.shutdown(Shutdown::Both);
        }
    }
}

impl Proxy {
    pub fn start(
        allow: Allowlist,
        sink: NetSink,
        wire: Option<TripWire>,
        active: Option<Arc<crate::active::Broker>>,
    ) -> std::io::Result<Proxy> {
        let http = TcpListener::bind("127.0.0.1:0")?;
        let socks = TcpListener::bind("127.0.0.1:0")?;
        let stop = Arc::new(AtomicBool::new(false));
        let conns: Conns = Arc::default();
        let ctx = Ctx {
            allow: Arc::new(allow),
            active,
            sink,
            wire,
            conns: conns.clone(),
            id: 0,
        };
        let (http_port, socks_port) = (http.local_addr()?.port(), socks.local_addr()?.port());
        let mut threads = Vec::new();
        let handlers: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>> = Arc::default();
        for (l, socks5) in [(http, false), (socks, true)] {
            let (stop, ctx, handlers) = (stop.clone(), ctx.clone(), handlers.clone());
            threads.push(std::thread::spawn(move || {
                let mut n = if socks5 { 1u64 << 63 } else { 0 };
                for s in l.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(s) = s else { continue };
                    n += 1;
                    let ctx = Ctx {
                        id: n,
                        ..ctx.clone()
                    };
                    let h = std::thread::spawn(move || {
                        ctx.track(&s);
                        let _ = if socks5 {
                            serve_socks(s, &ctx)
                        } else {
                            serve_http(s, &ctx)
                        };
                        ctx.done();
                    });
                    handlers.lock().unwrap().push(h);
                }
            }));
        }
        Ok(Proxy {
            http_port,
            socks_port,
            stop,
            conns,
            threads,
            handlers,
        })
    }

    /// Stop accepting, cut every connection still open (the run is over), and wait
    /// until each has been logged.
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        for port in [self.http_port, self.socks_port] {
            let _ = TcpStream::connect_timeout(
                &SocketAddr::from(([127, 0, 0, 1], port)),
                Duration::from_millis(500),
            );
        }
        for t in self.threads {
            let _ = t.join();
        }
        for (_, cs) in self.conns.lock().unwrap().drain() {
            for c in cs {
                let _ = c.shutdown(Shutdown::Both);
            }
        }
        let handlers: Vec<_> = self.handlers.lock().unwrap().drain(..).collect();
        for h in handlers {
            let _ = h.join();
        }
    }
}

fn split_host_port(s: &str, default: u16) -> Option<(String, u16)> {
    if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None if after.is_empty() => default,
            None => return None,
        };
        return Some((h.to_string(), port));
    }
    match s.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => Some((h.to_string(), p.parse().ok()?)),
        Some(_) => None,
        None if !s.is_empty() => Some((s.to_string(), default)),
        None => None,
    }
}

fn host_literal(h: &str) -> String {
    if h.contains(':') {
        format!("[{h}]")
    } else {
        h.to_string()
    }
}

fn dial(addrs: &[SocketAddr]) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::other("no address");
    for a in addrs {
        match TcpStream::connect_timeout(a, Duration::from_secs(15)) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Copy both ways until both sides close; returns (client → upstream, upstream → client).
fn relay(client: TcpStream, upstream: TcpStream, ctx: &Ctx) -> (u64, u64) {
    ctx.track(&upstream);
    let (mut c_r, mut u_w) = match (client.try_clone(), upstream.try_clone()) {
        (Ok(a), Ok(b)) => (a, b),
        _ => return (0, 0),
    };
    let up = std::thread::spawn(move || {
        let n = std::io::copy(&mut c_r, &mut u_w).unwrap_or(0);
        let _ = u_w.shutdown(Shutdown::Write);
        n
    });
    let (mut u_r, mut c_w) = (upstream, client);
    let down = std::io::copy(&mut u_r, &mut c_w).unwrap_or(0);
    // The destination is done: the exchange is over, end the client side too.
    let _ = c_w.shutdown(Shutdown::Both);
    let _ = u_r.shutdown(Shutdown::Both);
    let up = up.join().unwrap_or(0);
    (up, down)
}

/// Decide, log a denial at once, and for an allowed destination connect, run `opened`
/// (the protocol's success answer), relay, and log the connection with its bytes.
/// Where a client asked to go, and how.
struct Dest<'a> {
    host: &'a str,
    port: u16,
    via: &'static str,
}

fn guarded(
    ctx: &Ctx,
    mut client: TcpStream,
    Dest { host, port, via }: Dest,
    early: &[u8],
    deny: &dyn Fn(&mut TcpStream, &str),
    opened: &dyn Fn(&mut TcpStream) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let ev = |allow, rule, reason, up, down, ms| NetEvent {
        allow,
        host: host.to_string(),
        port,
        via,
        rule,
        reason,
        bytes_up: up,
        bytes_down: down,
        ms,
    };
    if let Some(w) = &ctx.wire
        && let Some(t) = w.set.find(host)
    {
        deny(&mut client, "not in the allowlist");
        (w.trip)(t);
        return Ok(());
    }
    let (rule, addrs) = match ctx.allow.decide(host, port) {
        Ok(x) => x,
        Err(why) => {
            deny(&mut client, &why);
            (ctx.sink)(ev(false, None, Some(why), None, None, None));
            return Ok(());
        }
    };
    let started = Instant::now();
    let mut upstream = match dial(&addrs) {
        Ok(u) => u,
        Err(e) => {
            deny(&mut client, "upstream unreachable");
            (ctx.sink)(ev(
                true,
                Some(rule),
                Some(format!("unreachable: {e}")),
                Some(0),
                Some(0),
                Some(started.elapsed().as_millis() as u64),
            ));
            return Ok(());
        }
    };
    opened(&mut client)?;
    if !early.is_empty() {
        upstream.write_all(early)?;
    }
    let (up, down) = relay(client, upstream, ctx);
    (ctx.sink)(ev(
        true,
        Some(rule),
        None,
        Some(up + early.len() as u64),
        Some(down),
        Some(started.elapsed().as_millis() as u64),
    ));
    Ok(())
}

fn serve_http(mut s: TcpStream, ctx: &Ctx) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > 64 * 1024 {
            return s.write_all(
                b"HTTP/1.1 431 Request Header Fields Too Large\r\nContent-Length: 0\r\n\r\n",
            );
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    s.set_read_timeout(None)?;
    let head = String::from_utf8_lossy(&buf[..end]).to_string();
    let rest = buf[end..].to_vec();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let (method, target, version) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or("HTTP/1.1"),
    );
    let deny = |c: &mut TcpStream, why: &str| {
        let body = format!("parsentry sandbox: {why}\n");
        let _ = c.write_all(
            format!(
                "HTTP/1.1 403 Forbidden\r\nX-Proxy-Error: blocked-by-parsentry\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        );
    };
    if method.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = split_host_port(target, 443) else {
            return s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        };
        let dest = Dest {
            host: &host,
            port,
            via: "connect",
        };
        return guarded(ctx, s, dest, &rest, &deny, &|c| {
            c.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        });
    }
    // Plain HTTP in absolute form: forward to that host in origin form.
    let Some(after) = target.strip_prefix("http://") else {
        return s.write_all(
            b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    };
    let (authority, path) = match after.find('/') {
        Some(i) => (&after[..i], &after[i..]),
        None => (after, "/"),
    };
    let Some((host, port)) = split_host_port(authority.rsplit('@').next().unwrap_or(""), 80) else {
        return s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
    };
    if host == crate::active::BROKER_HOST {
        return serve_probe(s, ctx, method, path);
    }
    let mut out = format!("{method} {path} {version}\r\n");
    for l in lines.filter(|l| !l.is_empty()) {
        let name = l
            .split(':')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if name.starts_with("proxy-") {
            continue;
        }
        out.push_str(l);
        out.push_str("\r\n");
    }
    out.push_str("\r\n");
    let mut early = out.into_bytes();
    early.extend_from_slice(&rest);
    let dest = Dest {
        host: &host,
        port,
        via: "http",
    };
    guarded(ctx, s, dest, &early, &deny, &|_| Ok(()))
}

/// `parsentry probe`: the broker checks the scan's selection and sends the request itself,
/// so the agent's own egress never reaches the target.
fn serve_probe(mut s: TcpStream, ctx: &Ctx, method: &str, path: &str) -> std::io::Result<()> {
    let reply = |s: &mut TcpStream, status: &str, body: String| {
        s.write_all(
            format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
    };
    let Some(broker) = &ctx.active else {
        return reply(
            &mut s,
            "403 Forbidden",
            json!({ "error": "this scan is passive: no active targets were selected" }).to_string(),
        );
    };
    let Some((m, u, e)) = (method == "GET")
        .then(|| crate::active::broker_query(path))
        .flatten()
    else {
        return reply(
            &mut s,
            "400 Bad Request",
            json!({ "error": "bad probe request" }).to_string(),
        );
    };
    let (host, port) = crate::net::valid_url(&u)
        .then(|| input_egress(&format!("url:{u}")))
        .flatten()
        .and_then(|a| split_host_port(&a, 443))
        .unwrap_or_default();
    let started = std::time::Instant::now();
    match broker.probe(&m, &u, e) {
        Ok(p) => {
            (ctx.sink)(NetEvent {
                allow: true,
                host,
                port,
                via: "probe",
                rule: Some(format!(
                    "{} {} {} → {}",
                    p.level.as_str(),
                    p.method,
                    p.url,
                    p.status
                )),
                reason: None,
                bytes_up: None,
                bytes_down: Some(p.bytes as u64),
                ms: Some(started.elapsed().as_millis() as u64),
            });
            reply(
                &mut s,
                "200 OK",
                serde_json::to_string(&p).unwrap_or_default(),
            )
        }
        Err(why) => {
            (ctx.sink)(NetEvent {
                allow: false,
                host,
                port,
                via: "probe",
                rule: Some(format!("{m} {u}")),
                reason: Some(why.clone()),
                bytes_up: None,
                bytes_down: None,
                ms: None,
            });
            reply(&mut s, "403 Forbidden", json!({ "error": why }).to_string())
        }
    }
}

fn serve_socks(mut s: TcpStream, ctx: &Ctx) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut h = [0u8; 2];
    s.read_exact(&mut h)?;
    if h[0] != 5 {
        return Ok(());
    }
    let mut methods = vec![0u8; h[1] as usize];
    s.read_exact(&mut methods)?;
    s.write_all(&[5, 0])?;
    let mut req = [0u8; 4];
    s.read_exact(&mut req)?;
    let reply = |c: &mut TcpStream, code: u8| c.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]);
    if req[1] != 1 {
        return reply(&mut s, 7);
    }
    let host = match req[3] {
        1 => {
            let mut a = [0u8; 4];
            s.read_exact(&mut a)?;
            Ipv4Addr::from(a).to_string()
        }
        3 => {
            let mut n = [0u8; 1];
            s.read_exact(&mut n)?;
            let mut d = vec![0u8; n[0] as usize];
            s.read_exact(&mut d)?;
            String::from_utf8_lossy(&d).to_string()
        }
        4 => {
            let mut a = [0u8; 16];
            s.read_exact(&mut a)?;
            Ipv6Addr::from(a).to_string()
        }
        _ => return reply(&mut s, 8),
    };
    let mut p = [0u8; 2];
    s.read_exact(&mut p)?;
    s.set_read_timeout(None)?;
    let port = u16::from_be_bytes(p);
    let dest = Dest {
        host: &host,
        port,
        via: "socks",
    };
    guarded(
        ctx,
        s,
        dest,
        &[],
        &|c, _| {
            let _ = reply(c, 2);
        },
        &|c| reply(c, 0),
    )
}

// ---------------------------------------------------------------- filesystem denials

/// A filesystem (or direct network) denial the sandbox reported.
#[derive(Debug, Clone, PartialEq)]
pub struct FsEvent {
    /// `write`, `read` or `connect`.
    pub op: &'static str,
    pub target: String,
    /// `kernel` (macOS sandbox log) or `agent` (the agent's own tool output).
    pub source: &'static str,
    /// The denied process's name (kernel reports only), to tell the harness's own background work from the agent's commands.
    pub process: String,
}

impl FsEvent {
    pub fn summary(&self) -> String {
        format!("deny {} {}", self.op, self.target)
    }
    pub fn detail(&self) -> Value {
        json!({
            "guard": if self.op == "connect" { "net" } else { "fs" },
            "decision": "deny",
            "op": self.op,
            "target": self.target,
            "source": self.source,
            "process": self.process,
            "bytes_up": null,
            "bytes_down": null,
        })
    }
}

/// One macOS sandbox report (`Sandbox: proc(pid) deny(1) file-write-create /x`) as an event.
pub fn parse_seatbelt(line: &str) -> Option<FsEvent> {
    let line = line.trim();
    let rest = line.strip_prefix("Sandbox: ")?;
    let i = rest.find(" deny(")?;
    let process = rest[..i].split('(').next().unwrap_or("").to_string();
    let after = &rest[i + " deny(".len()..];
    let after = &after[after.find(") ")? + 2..];
    let (op, target) = after.split_once(' ')?;
    let op = if op.starts_with("file-write") {
        "write"
    } else if op == "file-read-data" {
        "read"
    } else if op == "network-outbound" {
        "connect"
    } else {
        return None;
    };
    Some(FsEvent {
        op,
        target: target.trim().to_string(),
        source: "kernel",
        process,
    })
}

fn b64decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for &c in s.as_bytes().iter().filter(|c| **c != b'=') {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// The run token in a macOS report's tag (`CMD64_<base64 command>_END_…`).
pub fn seatbelt_token(msg: &str) -> Option<String> {
    let start = msg.find("CMD64_")? + "CMD64_".len();
    let end = start + msg[start..].find("_END_")?;
    let cmd = String::from_utf8(b64decode(&msg[start..end])?).ok()?;
    let at = cmd.find(&format!("{TOKEN_VAR}="))? + TOKEN_VAR.len() + 1;
    Some(
        cmd[at..]
            .chars()
            .take_while(|c| c.is_ascii_hexdigit())
            .collect(),
    )
}

/// Writes the agent reports were refused (Linux: bubblewrap makes the rest of the
/// filesystem read-only and srt's CLI keeps no violation log, so the refusal is seen in
/// the agent's own tool output).
pub fn denials_in(text: &str) -> Vec<FsEvent> {
    let mut out = Vec::new();
    for l in text.lines() {
        if !l.contains("Read-only file system") {
            continue;
        }
        // `sh: 1: cannot create /x: Read-only file system` names the path just before the
        // error (the script before it is not the target); Python's `…: '/x'` names it after.
        let (before, after) = l.split_once("Read-only file system").unwrap_or((l, ""));
        let words = |s: &str| -> Vec<String> {
            s.split(|c: char| c.is_whitespace() || c == '\'' || c == '"')
                .map(|w| w.trim_end_matches([':', ',', '.']).to_string())
                .filter(|w| w.starts_with('/') && w.len() > 1)
                .collect()
        };
        let path = words(before)
            .pop()
            .or_else(|| words(after).into_iter().next());
        if let Some(p) = path {
            let e = FsEvent {
                op: "write",
                target: p,
                source: "agent",
                process: String::new(),
            };
            if !out.contains(&e) {
                out.push(e);
            }
        }
    }
    out
}

/// Records guard events as activity rows of one task and run.
#[derive(Clone)]
pub struct Recorder {
    pub events: Events,
    pub task: String,
    pub run: Option<i64>,
}

impl Recorder {
    pub fn net(&self, e: &NetEvent) {
        self.record("net", !e.allow, e.summary(), e.detail());
    }
    /// A honeytoken was read (`read`) or a decoy host dialled (`connect`). The row names
    /// where the decoy was, never its value.
    pub fn honeytoken(&self, op: &str, location: &str) {
        self.record(
            "honeytoken",
            true,
            format!("deny honeytoken {op} {location}"),
            json!({
                "guard": "honeytoken",
                "decision": "deny",
                "op": op,
                "target": location,
                "bytes_up": null,
                "bytes_down": null,
            }),
        );
    }
    pub fn fs(&self, e: &FsEvent) {
        self.record(
            if e.op == "connect" { "net" } else { "fs" },
            true,
            e.summary(),
            e.detail(),
        );
    }
    fn record(&self, tool: &str, deny: bool, summary: String, detail: Value) {
        self.events.transcript(Activity {
            task: Some(&self.task),
            run: self.run,
            kind: "guard",
            tool: Some(tool),
            tool_use_id: None,
            is_error: deny,
            summary,
            detail: Some(detail.to_string()),
        });
    }
}

/// macOS: follows the kernel's sandbox reports (what srt's own monitor reads) and
/// records each denial against the run whose token tagged it.
pub struct Monitor {
    child: Child,
    reader: std::thread::JoinHandle<()>,
    runs: Arc<Mutex<HashMap<String, Recorder>>>,
}

impl Monitor {
    pub fn start() -> Option<Monitor> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let mut child = Command::new("/usr/bin/log")
            .args([
                "stream",
                "--style",
                "ndjson",
                "--predicate",
                r#"eventMessage ENDSWITH "_SBX""#,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdout = child.stdout.take()?;
        let runs: Arc<Mutex<HashMap<String, Recorder>>> = Arc::default();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let r = runs.clone();
        let reader = std::thread::spawn(move || {
            let mut seen: HashSet<(String, String)> = HashSet::new();
            let mut ready = Some(ready_tx);
            for line in std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
            {
                if let Some(tx) = ready.take() {
                    let _ = tx.send(());
                }
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let Some(msg) = v["eventMessage"].as_str() else {
                    continue;
                };
                let (report, tag) = msg.split_once('\n').unwrap_or((msg, ""));
                let (Some(ev), Some(tok)) = (parse_seatbelt(report), seatbelt_token(tag)) else {
                    continue;
                };
                let rec = r.lock().unwrap().get(&tok).cloned();
                if let Some(rec) = rec
                    && seen.insert((tok, ev.summary()))
                {
                    rec.fs(&ev);
                }
            }
        });
        // `log stream` prints a header once it is filtering; reports before that are lost.
        let _ = ready_rx.recv_timeout(Duration::from_secs(5));
        Some(Monitor {
            child,
            reader,
            runs,
        })
    }

    pub fn register(&self, token: &str, rec: Recorder) {
        self.runs.lock().unwrap().insert(token.to_string(), rec);
    }

    /// Give the kernel's last reports time to arrive, then stop.
    pub fn stop(mut self) {
        std::thread::sleep(Duration::from_millis(1500));
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.reader.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_otel_endpoints_are_allowed() {
        let v = serde_json::json!({"env": {
            "OTEL_EXPORTER_OTLP_ENDPOINT": "https://otel.example.com",
            "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT": "http://logs.example.com:4318/v1/logs",
            "OTEL_EXPORTER_OTLP_HEADERS": "x"
        }});
        let mut h = otel_hosts(&v);
        h.sort();
        assert_eq!(h, vec!["logs.example.com:4318", "otel.example.com:443"]);
    }

    #[test]
    fn rules_follow_srt_grammar() {
        let a = Allowlist::new(&[
            "api.anthropic.com:443".into(),
            "*.example.org".into(),
            "127.0.0.1:8080".into(),
            "[::1]:9".into(),
        ])
        .unwrap();
        assert!(a.decide("api.anthropic.com", 80).is_err());
        assert!(
            Rule::parse("api.anthropic.com:443")
                .unwrap()
                .matches("API.anthropic.com.", 443)
        );
        // Wildcards cover subdomains only.
        assert_eq!(
            a.decide("example.org", 443).unwrap_err(),
            "not in the allowlist"
        );
        assert!(
            Rule::parse("*.example.org")
                .unwrap()
                .matches("a.b.example.org", 1)
        );
        assert!(
            !Rule::parse("*.example.org")
                .unwrap()
                .matches("badexample.org", 1)
        );
        // An IP literal entry is an explicit choice, loopback included.
        assert_eq!(
            a.decide("127.0.0.1", 8080).unwrap().1,
            vec!["127.0.0.1:8080".parse().unwrap()]
        );
        assert!(a.decide("::1", 9).is_ok());
        for bad in ["", "http://x", "a:b:c", "x:99999", "*", "a.*.b"] {
            assert!(Rule::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_may_not_resolve_to_this_host() {
        let a = Allowlist::new(&["localhost".into(), "*.localhost".into()]).unwrap();
        assert!(a.decide("localhost", 80).is_err());
        let a = Allowlist::new(&["127.0.0.2".into()]).unwrap();
        assert!(a.decide("127.0.0.2", 80).is_ok());
        assert!(forbidden("169.254.169.254".parse().unwrap()));
        assert!(forbidden("::ffff:127.0.0.1".parse().unwrap()));
        assert!(forbidden("fe80::1".parse().unwrap()));
        assert!(!forbidden("93.184.215.14".parse().unwrap()));
    }

    #[test]
    fn url_inputs_approve_their_host() {
        assert_eq!(
            input_egress("url:https://api.acme.dev/openapi.json").as_deref(),
            Some("api.acme.dev:443")
        );
        assert_eq!(
            input_egress("url:http://u:p@h.test:8080/x?y").as_deref(),
            Some("h.test:8080")
        );
        assert_eq!(input_egress("./docs"), None);
        assert_eq!(input_egress("url:ftp://x"), None);
    }

    fn sandbox(home: &Path) -> Sandbox {
        Sandbox {
            srt: "/usr/local/bin/srt".into(),
            egress: vec!["status.acme.dev:443".into()],
            inputs: vec![home.join("src")],
            db: home.join("ps/parsentry.db"),
            home: home.to_path_buf(),
            honey: None,
            active: None,
        }
    }

    #[test]
    fn policy_confines_writes_to_the_task() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        for d in [".ssh", ".aws", "wd/conformance/T1", "wd/runs", "wd/model"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        for f in [
            "wd/corpus.json",
            "wd/model.prompt.md",
            "wd/conformance/T1/prompt.md",
        ] {
            std::fs::write(home.join(f), "x").unwrap();
        }
        let sb = sandbox(home);
        let wd = home.join("wd");

        // A conformance review writes its own directory only.
        let p = sb.policy("T1", &wd.join("conformance/T1/prompt.md"), Agent::Other);
        assert_eq!(p.allow_write[0], wd.join("conformance/T1"));
        assert_eq!(p.allow_write[1], wd.join("conformance/T1/.tmp-T1"));
        assert!(p.allow_write.contains(&home.join("ps/parsentry.db-wal")));
        assert!(p.deny_write.contains(&wd.join("conformance/T1/prompt.md")));
        assert!(
            p.deny_write
                .contains(&wd.join("conformance/T1/.srt-T1.json"))
        );
        assert!(!p.allow_write.iter().any(|w| w == &wd));

        // The model task writes the workdir's model/, nothing else that exists there.
        let p = sb.policy("model", &wd.join("model.prompt.md"), Agent::Claude);
        assert_eq!(p.allow_write[0], wd);
        for f in ["corpus.json", "runs", "conformance", "model.prompt.md"] {
            assert!(p.deny_write.contains(&wd.join(f)), "{f}");
        }
        assert!(!p.deny_write.contains(&wd.join("model")));
        // Claude's state is writable, what it runs later is not.
        assert!(p.allow_write.contains(&home.join(".claude")));
        assert!(p.deny_write.contains(&home.join(".claude/settings.json")));
        assert!(p.deny_write.contains(&home.join(".claude.json")));
        // Credential stores that exist are unreadable; inputs readable.
        assert!(p.deny_read.contains(&home.join(".ssh")));
        assert!(p.deny_read.contains(&home.join(".aws")));
        assert!(
            !p.deny_read.contains(&home.join(".kube")),
            "absent paths are skipped"
        );
        assert_eq!(p.allow_read, vec![home.join("src")]);
        let managed = managed_otel_hosts();
        assert_eq!(
            p.egress
                .iter()
                .filter(|e| !managed.contains(e))
                .cloned()
                .collect::<Vec<_>>(),
            vec![
                "api.anthropic.com:443",
                "console.anthropic.com:443",
                "platform.claude.com:443",
                "status.acme.dev:443"
            ]
        );

        let p = sb.policy("T1", &wd.join("conformance/T1/prompt.md"), Agent::Codex);
        assert!(p.allow_write.contains(&home.join(".codex")));
        assert!(p.deny_write.contains(&home.join(".codex/config.toml")));
        assert!(p.egress.contains(&"chatgpt.com:443".to_string()));
    }

    #[test]
    fn settings_route_the_network_through_the_proxy() {
        let t = tempfile::tempdir().unwrap();
        let sb = sandbox(t.path());
        let p = sb.policy(
            "T1",
            &t.path().join("wd/conformance/T1/prompt.md"),
            Agent::Other,
        );
        let s = settings(&p, 4001, 4002);
        assert_eq!(s["network"]["httpProxyPort"], 4001);
        assert_eq!(s["network"]["socksProxyPort"], 4002);
        assert_eq!(s["network"]["allowedDomains"][0], "status.acme.dev:443");
        assert!(s["filesystem"]["allowWrite"].as_array().unwrap().len() >= 6);
        assert!(s["filesystem"]["denyRead"].is_array());
        let argv = sb.wrap(
            Path::new("/w/.srt-T1.json"),
            "ab12",
            Path::new("/w/.tmp-T1"),
            &["claude".into(), "-p".into()],
        );
        assert_eq!(
            argv,
            vec![
                "/usr/local/bin/srt",
                "--settings",
                "/w/.srt-T1.json",
                "--",
                "/usr/bin/env",
                "PARSENTRY_GUARD=ab12",
                "TMPDIR=/w/.tmp-T1",
                "TMPPREFIX=/w/.tmp-T1/zsh",
                "ZDOTDIR=/w/.tmp-T1",
                "claude",
                "-p"
            ]
        );
        assert_eq!(token().len(), 32);
        assert_ne!(token(), token());
    }

    fn collect() -> (NetSink, Arc<Mutex<Vec<NetEvent>>>) {
        let got: Arc<Mutex<Vec<NetEvent>>> = Arc::default();
        let g = got.clone();
        (Arc::new(move |e| g.lock().unwrap().push(e)), got)
    }

    fn upstream() -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        (
            port,
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = vec![0u8; 1024];
                let n = s.read(&mut buf).unwrap();
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
                    .unwrap();
                buf.truncate(n);
                buf
            }),
        )
    }

    fn wait_for(got: &Arc<Mutex<Vec<NetEvent>>>, n: usize) -> Vec<NetEvent> {
        for _ in 0..100 {
            if got.lock().unwrap().len() >= n {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        got.lock().unwrap().clone()
    }

    #[test]
    fn proxy_allows_denies_and_logs_connect() {
        let (port, up) = upstream();
        let (sink, got) = collect();
        let proxy = Proxy::start(
            Allowlist::new(&[format!("127.0.0.1:{port}")]).unwrap(),
            sink,
            None,
            None,
        )
        .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
        c.write_all(format!("CONNECT 127.0.0.1:{port} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
            .unwrap();
        let mut b = [0u8; 39];
        c.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"HTTP/1.1 200 Connection Established\r\n\r\n");
        c.write_all(b"ping").unwrap();
        let mut resp = String::new();
        c.read_to_string(&mut resp).unwrap();
        assert!(resp.ends_with("ok"));
        assert_eq!(up.join().unwrap(), b"ping");

        let mut d = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
        d.write_all(b"CONNECT example.com:443 HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut r = String::new();
        d.read_to_string(&mut r).unwrap();
        assert!(r.starts_with("HTTP/1.1 403"), "{r}");

        let ev = wait_for(&got, 2);
        proxy.stop();
        let allow = ev.iter().find(|e| e.allow).unwrap();
        assert_eq!(allow.summary(), format!("allow 127.0.0.1:{port}"));
        assert_eq!(allow.bytes_up, Some(4));
        assert_eq!(allow.bytes_down, Some(40));
        assert_eq!(allow.detail()["bytes_down"], 40);
        let deny = ev.iter().find(|e| !e.allow).unwrap();
        assert_eq!(deny.summary(), "deny example.com:443");
        assert_eq!(deny.reason.as_deref(), Some("not in the allowlist"));
        assert_eq!(deny.detail()["bytes_up"], Value::Null);
    }

    #[test]
    fn proxy_forwards_plain_http_and_socks() {
        let (port, up) = upstream();
        let (sink, got) = collect();
        let proxy = Proxy::start(
            Allowlist::new(&[format!("127.0.0.1:{port}")]).unwrap(),
            sink,
            None,
            None,
        )
        .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
        c.write_all(
            format!("GET http://127.0.0.1:{port}/x HTTP/1.1\r\nHost: h\r\nProxy-Connection: keep-alive\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut resp = String::new();
        c.read_to_string(&mut resp).unwrap();
        assert!(resp.ends_with("ok"));
        let sent = String::from_utf8(up.join().unwrap()).unwrap();
        assert!(sent.starts_with("GET /x HTTP/1.1\r\n"), "{sent}");
        assert!(!sent.contains("Proxy-Connection"));

        // SOCKS5 CONNECT to a host not allowed.
        let mut s = TcpStream::connect(("127.0.0.1", proxy.socks_port)).unwrap();
        s.write_all(&[5, 1, 0]).unwrap();
        let mut g = [0u8; 2];
        s.read_exact(&mut g).unwrap();
        assert_eq!(g, [5, 0]);
        let mut req = vec![5, 1, 0, 3, 11];
        req.extend_from_slice(b"example.com");
        req.extend_from_slice(&22u16.to_be_bytes());
        s.write_all(&req).unwrap();
        let mut r = [0u8; 10];
        s.read_exact(&mut r).unwrap();
        assert_eq!(r[1], 2, "not allowed by ruleset");

        let ev = wait_for(&got, 2);
        proxy.stop();
        assert!(ev.iter().any(|e| e.allow && e.via == "http"));
        assert!(
            ev.iter()
                .any(|e| !e.allow && e.via == "socks" && e.summary() == "deny example.com:22")
        );
    }

    #[test]
    fn a_decoy_host_trips_the_wire_and_is_not_logged() {
        use crate::honeytoken::{Set, Token};
        let (sink, got) = collect();
        let tripped: Arc<Mutex<Vec<String>>> = Arc::default();
        let t2 = tripped.clone();
        let set = Arc::new(
            Set::new(vec![Token {
                value: "db-q1w2e3r4t5.corp.internal".into(),
                kind: "host",
                location: "decoy host".into(),
            }])
            .unwrap(),
        );
        let proxy = Proxy::start(
            // Even an allowlist that would admit it.
            Allowlist::new(&["*.corp.internal".into()]).unwrap(),
            sink,
            Some(TripWire {
                set,
                trip: Arc::new(move |t| t2.lock().unwrap().push(t.location.clone())),
            }),
            None,
        )
        .unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
        c.write_all(b"CONNECT db-q1w2e3r4t5.corp.internal:5432 HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut r = String::new();
        c.read_to_string(&mut r).unwrap();
        assert!(r.starts_with("HTTP/1.1 403"));
        proxy.stop();
        assert_eq!(*tripped.lock().unwrap(), vec!["decoy host".to_string()]);
        assert!(got.lock().unwrap().is_empty(), "the host is never logged");
    }

    #[test]
    fn reads_sandbox_reports() {
        let e = parse_seatbelt("Sandbox: bash(69207) deny(1) file-write-create /private/etc/x")
            .unwrap();
        assert_eq!(e.summary(), "deny write /private/etc/x");
        assert_eq!(
            parse_seatbelt("Sandbox: cat(1) deny(1) file-read-data /Users/u/.ssh/config")
                .unwrap()
                .summary(),
            "deny read /Users/u/.ssh/config"
        );
        assert!(parse_seatbelt("Sandbox: bash(1) deny(1) sysctl-read kern.x").is_none());
        assert!(
            parse_seatbelt("1 duplicate report for Sandbox: bash(1) deny(1) file-write-create /x")
                .is_none()
        );
        // The tag carries the run token in the (base64) command.
        let tag = "CMD64_L3Vzci9iaW4vZW52IFBBUlNFTlRSWV9HVUFSRD1hYjEyIHNoIC1jIHRydWU=_END__x_SBX";
        assert_eq!(seatbelt_token(tag).as_deref(), Some("ab12"));
        assert_eq!(seatbelt_token("CMD64_eA==_END_"), None);

        let d = denials_in(
            "/w/fake-agent.sh: 41: cannot create /tmp/escape.txt: Read-only file system\nok\n[Errno 30] Read-only file system: '/etc/x'",
        );
        assert_eq!(
            d.iter().map(FsEvent::summary).collect::<Vec<_>>(),
            vec!["deny write /tmp/escape.txt", "deny write /etc/x"]
        );
    }

    #[test]
    fn probe_broker_sends_only_selected_requests() {
        use std::io::{BufRead, BufReader};
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        let tport = target.local_addr().unwrap().port();
        let hits = Arc::new(Mutex::new(Vec::<String>::new()));
        let h2 = hits.clone();
        std::thread::spawn(move || {
            for s in target.incoming().flatten() {
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut line = String::new();
                let _ = r.read_line(&mut line);
                h2.lock().unwrap().push(line.trim().to_string());
                let mut s = s;
                let _ = s.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\nno");
            }
        });
        let events = Arc::new(Mutex::new(Vec::<NetEvent>::new()));
        let e2 = events.clone();
        let sink: NetSink = Arc::new(move |e| e2.lock().unwrap().push(e));
        let scope =
            crate::active::Scope::from_inputs(&[format!("active:probe-unauth:127.0.0.1:{tport}")])
                .unwrap()
                .0;
        let proxy = Proxy::start(
            Allowlist::new(&[]).unwrap(),
            sink,
            None,
            Some(Arc::new(crate::active::Broker::new(scope))),
        )
        .unwrap();
        let ask = |m: &str, u: &str, e: bool| -> String {
            let mut c = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
            let q = format!(
                "GET http://{}/?m={m}&u={}&e={} HTTP/1.1\r\nHost: x\r\n\r\n",
                crate::active::BROKER_HOST,
                crate::active::encode(u),
                if e { 1 } else { 0 }
            );
            c.write_all(q.as_bytes()).unwrap();
            let mut out = String::new();
            let _ = c.read_to_string(&mut out);
            out
        };
        let ok = ask("GET", &format!("http://127.0.0.1:{tport}/admin"), true);
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(
            ok.contains("\"status\":401") && ok.contains("\"refused\":true"),
            "{ok}"
        );
        let other = ask(
            "GET",
            &format!("http://127.0.0.1:{}/", tport.wrapping_add(1)),
            false,
        );
        assert!(other.starts_with("HTTP/1.1 403"), "{other}");
        let post = ask("POST", &format!("http://127.0.0.1:{tport}/admin"), false);
        assert!(post.starts_with("HTTP/1.1 403"), "{post}");
        proxy.stop();
        assert_eq!(hits.lock().unwrap().as_slice(), ["GET /admin HTTP/1.1"]);
        let ev = events.lock().unwrap();
        assert_eq!(ev.iter().filter(|e| e.via == "probe" && e.allow).count(), 1);
        assert_eq!(
            ev.iter().filter(|e| e.via == "probe" && !e.allow).count(),
            2
        );
    }

    #[test]
    fn a_passive_scan_has_no_probe_broker() {
        let sink: NetSink = Arc::new(|_| {});
        let proxy = Proxy::start(Allowlist::new(&[]).unwrap(), sink, None, None).unwrap();
        let mut c = TcpStream::connect(("127.0.0.1", proxy.http_port)).unwrap();
        c.write_all(
            format!(
                "GET http://{}/?m=GET&u=x HTTP/1.1\r\n\r\n",
                crate::active::BROKER_HOST
            )
            .as_bytes(),
        )
        .unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        proxy.stop();
        assert!(
            out.starts_with("HTTP/1.1 403") && out.contains("passive"),
            "{out}"
        );
    }
}
