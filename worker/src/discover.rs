//! Automated discovery (passive): find scan candidates in the discovery scopes
//! (`crate::scope`) and record them as drafts.
//!
//! OSINT-style, from what this machine can already see — no new credentials:
//! * `path`: git repositories under a local directory (or the path itself),
//! * `org` / `repo`: GitHub repositories through the local `gh` CLI (metadata plus
//!   one file-tree listing each, cached while a repository is not pushed),
//! * `keyword`: local clone names, GitHub repository search and code search,
//! * `url` / `host`: one GET of the URL (`crate::net`); never a probe or a crawl.
//!
//! Each candidate is scored from signals that make spec-driven threat modeling
//! worthwhile: governance controls, specifications, IaC, CI pipelines, API
//! definitions, auth/payment/webhook code. Drafts wait for a person to start
//! them; discovery never starts a scan.

use crate::input;
use crate::net;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Candidate {
    pub title: String,
    pub inputs: Vec<String>,
    pub source: String, // local | github
    pub score: u32,
    pub signals: BTreeMap<String, Vec<String>>,
    pub reason: String,
    /// The scope that found it (`None` for ad-hoc discovery).
    #[serde(default)]
    pub scope: Option<String>,
    /// A target a person named directly: kept whatever its score.
    #[serde(skip)]
    pub explicit: bool,
}

/// A repository discovery looked at but did not draft, and why.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Skip {
    pub title: String,
    pub input: String,
    pub source: String,
    /// `below-score` | `stale` | `unreadable` | `unreachable` | `budget` | `truncated` | `duplicate`
    pub reason: String,
    pub detail: String,
    pub score: u32,
    pub signals: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub scope: Option<String>,
}

/// What a discovery run saw: the drafts, and everything it passed over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub at: String,
    pub min_score: u32,
    pub max_age_days: u64,
    pub examined: usize,
    /// Re-scored because their fingerprint changed / reused from the last run.
    #[serde(default)]
    pub changed: usize,
    #[serde(default)]
    pub unchanged: usize,
    pub candidates: Vec<Candidate>,
    pub skipped: Vec<Skip>,
    /// The scopes this run covered, as `kind:value`.
    #[serde(default)]
    pub scopes: Vec<String>,
}

impl Report {
    pub fn count(&self, reason: &str) -> usize {
        self.skipped.iter().filter(|s| s.reason == reason).count()
    }
}

/// Bump when RULES change so cached GitHub scores are recomputed.
const RULES_VERSION: u32 = 2;

/// Signal name, weight, and a predicate over a lowercase repository path.
type Rule = (&'static str, u32, fn(&str) -> bool);

fn name(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

const RULES: &[Rule] = &[
    ("controls", 30, |p| {
        let n = name(p);
        (n.ends_with(".md") || n.ends_with(".yaml") || n.ends_with(".yml") || n.ends_with(".docx"))
            && [
                "control",
                "統制",
                "soc2",
                "soc-2",
                "iso27001",
                "compliance",
                "policy",
                "gemara",
                "oscal",
            ]
            .iter()
            .any(|w| p.contains(w))
    }),
    ("formal-spec", 25, |p| {
        p.ends_with(".tla") || p.ends_with(".als") || p.ends_with(".qnt")
    }),
    ("specification", 15, |p| {
        (p.ends_with(".md") || p.ends_with(".adoc") || p.ends_with(".rst"))
            && ["design", "architecture", "adr/", "rfc", "spec", "threat"]
                .iter()
                .any(|w| p.contains(w))
    }),
    ("infrastructure", 15, |p| {
        p.ends_with(".tf") || p.contains("k8s/") || p.contains("helm/") || p.ends_with("dockerfile")
    }),
    ("pipeline", 10, |p| {
        p.starts_with(".github/workflows/") || p == ".gitlab-ci.yml"
    }),
    ("interface", 12, |p| {
        let n = name(p);
        n.contains("openapi")
            || n.contains("swagger")
            || n.ends_with(".proto")
            || n.ends_with(".graphql")
    }),
    ("sensitive-code", 3, |p| {
        let n = name(p);
        [
            "auth",
            "login",
            "session",
            "token",
            "oauth",
            "webhook",
            "payment",
            "billing",
            "admin",
            "permission",
            "rbac",
            "crypto",
            "secret",
        ]
        .iter()
        .any(|w| n.contains(w))
            && [
                ".rs", ".go", ".ts", ".js", ".py", ".rb", ".java", ".kt", ".php", ".cs",
            ]
            .iter()
            .any(|e| n.ends_with(e))
    }),
    // Policy as code and agent / sandbox / runtime configuration: what the system
    // enforces, as opposed to what documents promise.
    ("policy-config", 15, |p| {
        let n = name(p);
        n.ends_with(".rego")
            || n.ends_with(".cedar")
            || n.ends_with(".sentinel")
            || ((n.ends_with(".json")
                || n.ends_with(".toml")
                || n.ends_with(".yaml")
                || n.ends_with(".yml")
                || n.ends_with(".hcl"))
                && [
                    "policy",
                    "policies",
                    "managed-settings",
                    "managed_config",
                    "requirements.",
                    "sandbox",
                    "seccomp",
                    "apparmor",
                    "permissions",
                    "allowlist",
                    "denylist",
                ]
                .iter()
                .any(|w| n.contains(w)))
    }),
    ("security-policy", 5, |p| {
        p == "security.md" || p == ".github/security.md"
    }),
];

/// Score a repository from its file list (paths relative to its root).
pub fn score(paths: &[String]) -> (u32, BTreeMap<String, Vec<String>>) {
    let mut signals: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in paths {
        let l = p.to_lowercase();
        if l.contains("node_modules/")
            || l.contains("vendor/")
            || l.contains("/test")
            || l.starts_with("test")
        {
            continue;
        }
        for (sig, _, pred) in RULES {
            if pred(&l) {
                signals.entry(sig.to_string()).or_default().push(p.clone());
            }
        }
    }
    let mut total = 0;
    for (sig, w, _) in RULES {
        if let Some(v) = signals.get(*sig) {
            // Diminishing returns: the first file counts fully, more add up to 2× the weight.
            total += w + (w * (v.len() as u32 - 1).min(4)) / 4;
        }
    }
    // Specs and code together are what the scanner is for: the gap between them.
    let docs = signals.contains_key("controls")
        || signals.contains_key("specification")
        || signals.contains_key("formal-spec");
    let code = signals.contains_key("infrastructure")
        || signals.contains_key("policy-config")
        || signals.contains_key("pipeline")
        || signals.contains_key("sensitive-code");
    if docs && code {
        total += 20;
    }
    for v in signals.values_mut() {
        v.truncate(5);
    }
    (total, signals)
}

fn reason(signals: &BTreeMap<String, Vec<String>>) -> String {
    signals
        .iter()
        .map(|(k, v)| {
            format!(
                "{k}: {}",
                v.iter().take(2).cloned().collect::<Vec<_>>().join(", ")
            )
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Where local clones live, without needing the ghq binary: $GHQ_ROOT, then
/// `git config ghq.root` (what ghq itself reads), then `ghq root`, then ~/ghq.
pub fn ghq_root() -> Option<PathBuf> {
    let expand = |s: &str| match s.strip_prefix("~/") {
        Some(r) => dirs::home_dir().map(|h| h.join(r)),
        None => Some(PathBuf::from(s)),
    };
    let run = |cmd: &str, args: &[&str]| {
        let o = Command::new(cmd)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        (o.status.success() && !s.is_empty()).then_some(s)
    };
    std::env::var("GHQ_ROOT")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| run("git", &["config", "--global", "--get-all", "ghq.root"]))
        .or_else(|| run("ghq", &["root"]))
        .and_then(|s| expand(&s))
        .or_else(|| dirs::home_dir().map(|h| h.join("ghq")))
        .filter(|p| p.is_dir())
}

/// Git repositories under `root`, up to four levels deep (host/owner/repo).
pub fn local_repos(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut it = walkdir::WalkDir::new(root).max_depth(4).into_iter();
    while let Some(Ok(e)) = it.next() {
        if e.file_type().is_dir() && e.path().join(".git").exists() {
            out.push(e.path().to_path_buf());
            it.skip_current_dir();
        } else if e.file_type().is_dir()
            && e.file_name().to_string_lossy().starts_with('.')
            && e.depth() > 0
        {
            it.skip_current_dir();
        }
    }
    out
}

fn git_files(repo: &Path) -> Vec<String> {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["ls-files", "-z"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            o.stdout
                .split(|b| *b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn last_commit_days(repo: &Path) -> Option<u64> {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "-1", "--format=%ct"])
        .output()
        .ok()?;
    let t: u64 = String::from_utf8_lossy(&o.stdout).trim().parse().ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(now.saturating_sub(t) / 86400)
}

fn gh_json(args: &[&str]) -> Option<serde_json::Value> {
    let o = Command::new("gh").args(args).output().ok()?;
    if !o.status.success() {
        return None;
    }
    serde_json::from_slice(&o.stdout).ok()
}

/// What discovery learnt last time, per candidate, so a periodic run re-scores only
/// what changed (`$PARSENTRY_HOME/discover-cache.json`). Each entry is keyed by the
/// candidate and holds the fingerprint its score was computed from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Cache {
    /// GitHub repositories by owner/repo.
    #[serde(default)]
    github: BTreeMap<String, Cached>,
    /// Local checkouts by path.
    #[serde(default)]
    local: BTreeMap<String, LocalCached>,
    /// Network targets by URL.
    #[serde(default)]
    urls: BTreeMap<String, UrlCached>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cached {
    /// Scores from older rules are recomputed.
    #[serde(default)]
    rules: u32,
    pushed_at: String,
    score: u32,
    signals: BTreeMap<String, Vec<String>>,
    /// ETag of `repos/{full}`: a conditional request answers 304 (free) while unchanged.
    #[serde(default)]
    etag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LocalCached {
    /// [`local_key`]: rules version, HEAD commit, and the index's mtime and size.
    key: String,
    score: u32,
    signals: BTreeMap<String, Vec<String>>,
    origin: Option<String>,
    /// Last commit, seconds since the epoch.
    committed: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UrlCached {
    etag: Option<String>,
    last_modified: Option<String>,
    status: u16,
    content_type: String,
    final_url: String,
    what: String,
}

/// A checkout's fingerprint: what its file list (and so its score) depends on.
fn local_key(repo: &Path) -> Option<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--git-dir", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let mut lines = out.lines();
    let git_dir = repo.join(lines.next()?.trim());
    let head = lines.next()?.trim().to_string();
    let index = std::fs::metadata(git_dir.join("index")).ok()?;
    let mtime = index
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{RULES_VERSION}:{head}:{mtime}:{}", index.len()))
}

fn origin_of(r: &Path) -> Option<String> {
    Command::new("git")
        .arg("-C")
        .arg(r)
        .args(["remote", "get-url", "origin"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .trim_end_matches(".git")
                .to_lowercase()
        })
}

fn last_commit(repo: &Path) -> Option<u64> {
    let o = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "-1", "--format=%ct"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// A REST request through gh, conditional on an ETag.
enum Conditional {
    NotModified,
    Ok(serde_json::Value, Option<String>),
    Failed,
}

fn gh_conditional(path: &str, etag: Option<&str>) -> Conditional {
    let mut cmd = Command::new("gh");
    cmd.args(["api", "-i"]);
    if let Some(e) = etag.filter(|e| !e.chars().any(|c| c.is_control())) {
        cmd.args(["-H", &format!("If-None-Match: {e}")]);
    }
    let Ok(o) = cmd.arg(path).output() else {
        return Conditional::Failed;
    };
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let (head, body) = out
        .split_once("\r\n\r\n")
        .or_else(|| out.split_once("\n\n"))
        .unwrap_or((&out, ""));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse::<u16>().ok());
    let etag = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case("etag").then(|| v.trim().to_string())
    });
    match status {
        Some(304) => Conditional::NotModified,
        Some(200) => serde_json::from_str(body)
            .map(|v| Conditional::Ok(v, etag))
            .unwrap_or(Conditional::Failed),
        _ => Conditional::Failed,
    }
}

/// Remaining REST quota (the rate_limit endpoint itself is free).
fn remaining() -> Option<i64> {
    gh_json(&["api", "rate_limit"]).and_then(|v| v["resources"]["core"]["remaining"].as_i64())
}

pub struct Options {
    /// GitHub through `gh` (repositories, organisations, search). Off: local and network only.
    pub github: bool,
    pub max_age_days: u64,
    pub min_score: u32,
    pub limit: usize,
    /// At most this many GitHub file-tree / metadata requests per run.
    pub max_api_calls: usize,
    /// Where the GitHub score cache and the last run's report live (`$PARSENTRY_HOME`).
    pub home: PathBuf,
    /// Write the run's report (discover-last.json). Off for searches, which keep nothing.
    pub record: bool,
}

/// What one discovery run looks at: a stored scope, or an ad-hoc one.
#[derive(Debug, Clone)]
pub struct Target {
    /// The stored scope's id; `None` for ad-hoc targets (`--root`, `--keyword`).
    pub id: Option<String>,
    pub kind: String,
    pub value: String,
}

impl From<&crate::scope::Scope> for Target {
    fn from(s: &crate::scope::Scope) -> Self {
        Target {
            id: Some(s.id.clone()),
            kind: s.kind.clone(),
            value: s.value.clone(),
        }
    }
}

/// `@me`: the signed-in GitHub user and their organisations.
fn me_and_orgs() -> Vec<String> {
    let mut out: Vec<String> = gh_json(&["api", "user"])
        .and_then(|v| v["login"].as_str().map(String::from))
        .into_iter()
        .collect();
    if let Some(orgs) = gh_json(&["api", "user/orgs"]) {
        out.extend(
            orgs.as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o["login"].as_str().map(String::from)),
        );
    }
    out
}

/// Weight of a keyword hit: enough to lift a matching repository over its peers,
/// not enough to make an empty one a candidate.
const KEYWORD_BONUS: u32 = 10;

struct Run<'a> {
    opts: &'a Options,
    log: &'a mut dyn FnMut(&str),
    found: Vec<Candidate>,
    skipped: Vec<Skip>,
    examined: usize,
    /// owner/repo already seen as a local clone (GitHub does not duplicate it).
    seen_remote: std::collections::BTreeSet<String>,
    cache: Cache,
    /// ETags of metadata fetched this run, for repositories scored later in it.
    etags: BTreeMap<String, String>,
    /// Repositories whose trees were prefetched (re-scored) in this run.
    fresh: std::collections::BTreeSet<String>,
    fetched: usize,
    /// Candidates re-scored because their fingerprint changed, and ones reused as they were.
    changed: usize,
    unchanged: usize,
    budget_out: bool,
    /// The scope being discovered (recorded on every candidate and skip).
    scope: Option<String>,
}

impl Run<'_> {
    #[allow(clippy::too_many_arguments)]
    fn skip(
        &mut self,
        title: &str,
        input: &str,
        source: &str,
        reason: &str,
        detail: String,
        score: u32,
        signals: BTreeMap<String, Vec<String>>,
    ) {
        self.skipped.push(Skip {
            title: title.into(),
            input: input.into(),
            source: source.into(),
            reason: reason.into(),
            detail,
            score,
            signals,
            scope: self.scope.clone(),
        });
    }

    /// Record a candidate, or a near miss when it scores too low. Explicit targets (a
    /// single repository, URL or host a person put in scope) are always candidates.
    #[allow(clippy::too_many_arguments)]
    fn offer(
        &mut self,
        title: String,
        input: String,
        source: &str,
        mut score: u32,
        mut signals: BTreeMap<String, Vec<String>>,
        explicit: bool,
        hit: Option<String>,
    ) {
        if let Some(h) = hit {
            score += KEYWORD_BONUS;
            signals.insert("keyword".into(), vec![h]);
        }
        // Found twice (two scopes, or a code hit on a listed repository): keep one.
        if let Some(c) = self.found.iter_mut().find(|c| c.inputs[0] == input) {
            c.explicit |= explicit;
            if score > c.score {
                c.score = score;
                c.reason = reason(&signals);
                c.signals = signals;
            }
            return;
        }
        if !explicit && score < self.opts.min_score {
            let detail = format!(
                "score {score} < {}{}",
                self.opts.min_score,
                missing(&signals)
            );
            self.skip(
                &title,
                &input,
                source,
                "below-score",
                detail,
                score,
                signals,
            );
            return;
        }
        self.found.push(Candidate {
            title,
            inputs: vec![input],
            source: source.into(),
            score,
            reason: reason(&signals),
            signals,
            scope: self.scope.clone(),
            explicit,
        });
    }

    /// A local path: the repositories under it, or the path itself when it holds none.
    /// `filter` keeps repositories whose path relative to `root` matches every term.
    fn local(&mut self, root: &Path, filter: Option<&[String]>) {
        if root.is_file() || (root.is_dir() && filter.is_none() && local_repos(root).is_empty()) {
            self.local_self(root);
            return;
        }
        let mut repos = local_repos(root);
        let rel_of = |r: &Path| -> String {
            match r.strip_prefix(root) {
                Ok(p) if !p.as_os_str().is_empty() => p.display().to_string(),
                _ => r
                    .components()
                    .rev()
                    .take(2)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            }
        };
        if let Some(terms) = filter {
            repos.retain(|r| matches_terms(&rel_of(r), terms));
        }
        let single = repos.len() == 1 && repos[0] == root;
        (self.log)(&format!(
            "local: {} repositories under {}{}",
            repos.len(),
            root.display(),
            filter
                .map(|t| format!(" matching {}", t.join(" ")))
                .unwrap_or_default()
        ));
        // Unchanged checkouts (same HEAD, same index) reuse what was learnt last time.
        let known: Vec<Option<LocalCached>> = repos
            .iter()
            .map(|r| {
                let key = local_key(r)?;
                self.cache
                    .local
                    .get(&r.display().to_string())
                    .filter(|c| c.key == key)
                    .cloned()
            })
            .collect();
        // Several checkouts of one remote (worktrees, fix branches) are one candidate:
        // keep the checkout named after the repository, or the first one.
        let mut primary: BTreeMap<String, PathBuf> = BTreeMap::new();
        let origins: Vec<Option<String>> = repos
            .iter()
            .zip(&known)
            .map(|(r, k)| match k {
                Some(k) => k.origin.clone(),
                None => origin_of(r),
            })
            .collect();
        for (r, u) in repos.iter().zip(&origins) {
            if let Some(u) = u {
                let named = |p: &Path| {
                    u.ends_with(&format!(
                        "/{}",
                        p.file_name()
                            .map(|n| n.to_string_lossy().to_lowercase())
                            .unwrap_or_default()
                    ))
                };
                match primary.get(u) {
                    Some(cur) if named(cur) || !named(r) => {}
                    _ => {
                        primary.insert(u.clone(), r.clone());
                    }
                }
            }
        }
        for ((repo, u), known) in repos.iter().zip(origins).zip(known) {
            self.examined += 1;
            let title = rel_of(repo);
            let input = repo.display().to_string();
            if let Some(u) = u
                && let Some(p) = primary.get(&u)
                && p != repo
            {
                let detail = format!("another checkout of {u}: {}", p.display());
                self.skip(
                    &title,
                    &input,
                    "local",
                    "duplicate",
                    detail,
                    0,
                    BTreeMap::new(),
                );
                continue;
            }
            let committed = match &known {
                Some(k) => k.committed,
                None => last_commit(repo),
            };
            if !single
                && let Some(d) = committed
                    .map(|t| now_secs().saturating_sub(t) / 86400)
                    .filter(|d| *d > self.opts.max_age_days)
            {
                let detail = format!("last commit {d} days ago (> {})", self.opts.max_age_days);
                self.skip(&title, &input, "local", "stale", detail, 0, BTreeMap::new());
                continue;
            }
            // Remember owner/repo so GitHub discovery does not duplicate a local clone.
            let parts: Vec<_> = title.to_lowercase().split('/').map(String::from).collect();
            if parts.len() >= 2 {
                self.seen_remote.insert(format!(
                    "{}/{}",
                    parts[parts.len() - 2],
                    parts[parts.len() - 1]
                ));
            }
            let (score, signals) = match known {
                Some(k) => {
                    self.unchanged += 1;
                    (k.score, k.signals)
                }
                None => {
                    self.changed += 1;
                    let files = git_files(repo);
                    if files.is_empty() {
                        self.skip(
                            &title,
                            &input,
                            "local",
                            "unreadable",
                            "git ls-files listed nothing".into(),
                            0,
                            BTreeMap::new(),
                        );
                        continue;
                    }
                    let sc = score(&files);
                    if let Some(key) = local_key(repo) {
                        self.cache.local.insert(
                            input.clone(),
                            LocalCached {
                                key,
                                score: sc.0,
                                signals: sc.1.clone(),
                                origin: origin_of(repo),
                                committed,
                            },
                        );
                    }
                    sc
                }
            };
            let hit = filter.map(|t| format!("name matches {}", t.join(" ")));
            self.offer(title, input, "local", score, signals, single, hit);
        }
    }

    /// Score one checkout, from the cache while it is unchanged.
    fn local_score(&mut self, repo: &Path) -> (u32, BTreeMap<String, Vec<String>>) {
        let path = repo.display().to_string();
        let key = local_key(repo);
        if let Some(c) = self
            .cache
            .local
            .get(&path)
            .filter(|c| key.as_ref() == Some(&c.key))
        {
            self.unchanged += 1;
            return (c.score, c.signals.clone());
        }
        self.changed += 1;
        let sc = score(&git_files(repo));
        if let Some(key) = key {
            self.cache.local.insert(
                path,
                LocalCached {
                    key,
                    score: sc.0,
                    signals: sc.1.clone(),
                    origin: origin_of(repo),
                    committed: last_commit(repo),
                },
            );
        }
        sc
    }

    /// A file, or a directory that is not under version control: itself, scored from its files.
    fn local_self(&mut self, root: &Path) {
        self.examined += 1;
        let files: Vec<String> = if root.is_file() {
            vec![
                root.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ]
        } else {
            walkdir::WalkDir::new(root)
                .max_depth(8)
                .into_iter()
                .filter_entry(|e| {
                    e.depth() == 0
                        || !e.file_name().to_string_lossy().starts_with('.')
                        || e.file_name() == ".github"
                })
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_file())
                .take(20_000)
                .filter_map(|e| {
                    e.path()
                        .strip_prefix(root)
                        .ok()
                        .map(|p| p.display().to_string())
                })
                .collect()
        };
        let (score, signals) = score(&files);
        let title = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        self.offer(
            title,
            root.display().to_string(),
            "local",
            score,
            signals,
            true,
            None,
        );
    }

    /// A GitHub owner's repositories.
    fn owner(&mut self, owner: &str) {
        let Some(list) = gh_json(&[
            "repo",
            "list",
            owner,
            "--limit",
            "200",
            "--no-archived",
            "--source",
            "--json",
            "nameWithOwner,pushedAt,isArchived,description",
        ]) else {
            (self.log)(&format!("github: cannot list {owner}"));
            return;
        };
        let repos = list.as_array().cloned().unwrap_or_default();
        (self.log)(&format!("github: {} repositories of {owner}", repos.len()));
        for r in repos {
            let Some(full) = r["nameWithOwner"].as_str() else {
                continue;
            };
            let pushed = r["pushedAt"].as_str().unwrap_or("").to_string();
            self.repo(full, Some(pushed), false, None);
            if self.budget_out {
                break;
            }
        }
    }

    /// One GitHub repository, scored from its file tree (cached while it is not pushed).
    fn repo(&mut self, full: &str, pushed: Option<String>, explicit: bool, hit: Option<String>) {
        if !input::is_owner_repo(full) {
            return;
        }
        if self.seen_remote.contains(&full.to_lowercase()) {
            if explicit || hit.is_some() {
                // A local clone was examined; point at it rather than cloning again.
                if let Some(c) = self
                    .found
                    .iter_mut()
                    .find(|c| c.title.to_lowercase().ends_with(&full.to_lowercase()))
                {
                    c.explicit |= explicit;
                    if let Some(h) = hit {
                        c.signals.insert("keyword".into(), vec![h]);
                        c.score += KEYWORD_BONUS;
                    }
                }
            }
            return;
        }
        self.examined += 1;
        // Already cloned under ghq root: score the clone (no API call, nothing to clone later).
        if let Some(p) = ghq_root()
            .map(|r| r.join("github.com").join(full))
            .filter(|p| p.join(".git").exists())
        {
            self.seen_remote.insert(full.to_lowercase());
            let (score, signals) = self.local_score(&p);
            self.offer(
                format!("github.com/{full}"),
                p.display().to_string(),
                "local",
                score,
                signals,
                explicit,
                hit,
            );
            return;
        }
        let pushed = match pushed {
            Some(p) => p,
            None => {
                // Conditional: 304 (free) while the repository is unchanged.
                let prev = self.cache.github.get(full).cloned();
                match gh_conditional(
                    &format!("repos/{full}"),
                    prev.as_ref().and_then(|c| c.etag.as_deref()),
                ) {
                    Conditional::NotModified if prev.is_some() => {
                        prev.map(|c| c.pushed_at).unwrap_or_default()
                    }
                    Conditional::Ok(v, etag) if v["archived"] != true => {
                        self.fetched += 1;
                        let pushed = v["pushed_at"].as_str().unwrap_or("").to_string();
                        if let Some(c) = self.cache.github.get_mut(full) {
                            if c.pushed_at == pushed {
                                c.etag = etag;
                            }
                        } else if let Some(e) = etag {
                            self.etags.insert(full.to_string(), e);
                        }
                        pushed
                    }
                    Conditional::Ok(..) => {
                        self.skip(
                            full,
                            full,
                            "github",
                            "stale",
                            "archived".into(),
                            0,
                            BTreeMap::new(),
                        );
                        return;
                    }
                    _ => {
                        self.skip(
                            full,
                            full,
                            "github",
                            "unreadable",
                            "repository not readable (missing or no access)".into(),
                            0,
                            BTreeMap::new(),
                        );
                        return;
                    }
                }
            }
        };
        if !explicit && let Some(d) = days_since(&pushed).filter(|d| *d > self.opts.max_age_days) {
            let detail = format!("last push {d} days ago (> {})", self.opts.max_age_days);
            self.skip(full, full, "github", "stale", detail, 0, BTreeMap::new());
            return;
        }
        // The REST quota is shared with every tool on this account: reuse the last
        // scoring while the repository has not been pushed, and stop fetching trees
        // once the budget or the remaining quota runs low.
        let (score, signals) = match self
            .cache
            .github
            .get(full)
            .filter(|c| c.pushed_at == pushed && c.rules == RULES_VERSION)
        {
            Some(c) => {
                // Prefetched in this run: changed; otherwise reused from the last run.
                if self.fresh.remove(full) {
                    self.changed += 1;
                } else {
                    self.unchanged += 1;
                }
                (c.score, c.signals.clone())
            }
            None => {
                self.changed += 1;
                if !self.take_budget(full) {
                    return;
                }
                let Some(tree) =
                    gh_json(&["api", &format!("repos/{full}/git/trees/HEAD?recursive=1")])
                else {
                    self.skip(
                        full,
                        full,
                        "github",
                        "unreadable",
                        "file tree not readable (empty repository or no access)".into(),
                        0,
                        BTreeMap::new(),
                    );
                    return;
                };
                let paths: Vec<String> = tree["tree"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|e| e["type"] == "blob")
                    .filter_map(|e| e["path"].as_str().map(String::from))
                    .collect();
                let sc = score(&paths);
                let etag = self.etags.remove(full);
                self.cache.github.insert(
                    full.to_string(),
                    Cached {
                        rules: RULES_VERSION,
                        pushed_at: pushed,
                        score: sc.0,
                        signals: sc.1.clone(),
                        etag,
                    },
                );
                sc
            }
        };
        self.offer(
            full.to_string(),
            full.to_string(),
            "github",
            score,
            signals,
            explicit,
            hit,
        );
    }

    /// Spend one request of the run's API budget, or record that it ran out.
    fn take_budget(&mut self, full: &str) -> bool {
        if self.budget_out
            || self.fetched >= self.opts.max_api_calls
            || remaining().is_some_and(|n| n < 1500)
        {
            if !self.budget_out {
                (self.log)(&format!(
                    "github: API budget reached; {full} and later repositories wait for the next run"
                ));
            }
            self.budget_out = true;
            self.skip(
                full,
                full,
                "github",
                "budget",
                "API budget reached; scored on a later run".into(),
                0,
                BTreeMap::new(),
            );
            return false;
        }
        self.fetched += 1;
        true
    }

    /// A URL: one GET. The response decides what it is (an OpenAPI document, a page).
    fn network(&mut self, url: &str) {
        self.examined += 1;
        let input = format!("url:{url}");
        let title = url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        // Conditional: an unchanged target answers 304 and its last description is reused.
        let prev = self.cache.urls.get(url).cloned();
        let got = net::fetch_if_changed(
            url,
            prev.as_ref().and_then(|c| c.etag.as_deref()),
            prev.as_ref().and_then(|c| c.last_modified.as_deref()),
        );
        let got = match (got, prev) {
            (Ok(f), Some(c)) if f.status == 304 => {
                self.unchanged += 1;
                Ok((
                    net::Fetched {
                        status: c.status,
                        content_type: c.content_type.clone(),
                        final_url: c.final_url.clone(),
                        body: vec![],
                        etag: c.etag.clone(),
                        last_modified: c.last_modified.clone(),
                    },
                    c.what,
                ))
            }
            (Ok(f), _) => {
                self.changed += 1;
                let (_, what) = net::describe(&f);
                if f.status < 400 {
                    self.cache.urls.insert(
                        url.to_string(),
                        UrlCached {
                            etag: f.etag.clone(),
                            last_modified: f.last_modified.clone(),
                            status: f.status,
                            content_type: f.content_type.clone(),
                            final_url: f.final_url.clone(),
                            what: what.clone(),
                        },
                    );
                }
                Ok((f, what))
            }
            (Err(e), _) => Err(e),
        };
        match got {
            Ok((f, what)) if f.status < 400 => {
                let mut signals = BTreeMap::new();
                signals.insert(
                    "network".to_string(),
                    vec![format!("HTTP {} {}", f.status, f.content_type)],
                );
                let mut score = 10;
                if what == "openapi" {
                    signals.insert("interface".into(), vec![f.final_url.clone()]);
                    score += 12;
                }
                if what.starts_with("page: ") {
                    signals
                        .entry("network".into())
                        .or_default()
                        .push(what.clone());
                }
                if f.final_url.starts_with("https://") {
                    score += 3;
                }
                (self.log)(&format!("network: {url} → HTTP {} ({what})", f.status));
                self.offer(title, input, "network", score, signals, true, None);
            }
            Ok((f, _)) => self.skip(
                &title,
                &input,
                "network",
                "unreachable",
                format!("HTTP {}", f.status),
                0,
                BTreeMap::new(),
            ),
            Err(e) => self.skip(
                &title,
                &input,
                "network",
                "unreachable",
                format!("{e:#}"),
                0,
                BTreeMap::new(),
            ),
        }
    }

    /// A loose term, OSINT-style: local clones whose path matches it, then GitHub
    /// repository search and code search. Each hit is scored like any repository.
    fn keyword(&mut self, kw: &str) {
        let terms = terms(kw);
        if terms.is_empty() {
            return;
        }
        if let Some(root) = ghq_root() {
            self.local(&root, Some(&terms));
        }
        if !self.opts.github {
            return;
        }
        let mut hits: Vec<(String, Option<String>, String)> = Vec::new();
        if let Some(list) = gh_json(&[
            "search",
            "repos",
            "--limit",
            "15",
            "--json",
            "fullName,pushedAt,isArchived,description",
            "--",
            kw,
        ]) {
            for r in list.as_array().into_iter().flatten() {
                if r["isArchived"] == true {
                    continue;
                }
                if let Some(full) = r["fullName"].as_str() {
                    let desc = r["description"].as_str().unwrap_or("");
                    hits.push((
                        full.to_string(),
                        r["pushedAt"].as_str().map(String::from),
                        format!(
                            "repository search “{kw}”{}",
                            if desc.is_empty() {
                                String::new()
                            } else {
                                format!(": {}", desc.chars().take(80).collect::<String>())
                            }
                        ),
                    ));
                }
            }
        } else {
            (self.log)("github: repository search unavailable");
        }
        if let Some(list) = gh_json(&[
            "search",
            "code",
            "--limit",
            "15",
            "--json",
            "repository,path",
            "--",
            kw,
        ]) {
            let mut by_repo: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for r in list.as_array().into_iter().flatten() {
                if let (Some(full), Some(path)) = (
                    r["repository"]["nameWithOwner"].as_str(),
                    r["path"].as_str(),
                ) {
                    by_repo.entry(full.into()).or_default().push(path.into());
                }
            }
            for (full, paths) in by_repo {
                if !hits.iter().any(|h| h.0 == full) {
                    hits.push((
                        full,
                        None,
                        format!("code search “{kw}”: {}", paths.join(", ")),
                    ));
                }
            }
        } else {
            (self.log)("github: code search unavailable");
        }
        (self.log)(&format!("github: {} hits for “{kw}”", hits.len()));
        let hits = self.prefetch(hits);
        for (full, pushed, why) in hits {
            self.repo(&full, pushed, false, Some(why));
            if self.budget_out {
                break;
            }
        }
    }
}

impl Run<'_> {
    /// Search hits are many repositories at once: read their metadata and file trees
    /// in parallel (within the budget) so the scoring that follows finds them cached.
    fn prefetch(
        &mut self,
        mut hits: Vec<(String, Option<String>, String)>,
    ) -> Vec<(String, Option<String>, String)> {
        let ghq = ghq_root();
        let remote = |full: &str| {
            self.seen_remote.contains(&full.to_lowercase())
                || ghq
                    .as_ref()
                    .is_some_and(|r| r.join("github.com").join(full).join(".git").exists())
        };
        // Metadata of code-search hits (pushed_at), conditional on the last ETag.
        let need: Vec<(usize, String, Option<String>)> = hits
            .iter()
            .enumerate()
            .filter(|(_, h)| h.1.is_none() && !remote(&h.0))
            .map(|(i, h)| {
                (
                    i,
                    h.0.clone(),
                    self.cache.github.get(&h.0).and_then(|c| c.etag.clone()),
                )
            })
            .collect();
        let got = par_map(&need, |(_, full, etag)| {
            gh_conditional(&format!("repos/{full}"), etag.as_deref())
        });
        for ((i, full, _), r) in need.into_iter().zip(got) {
            match r {
                Conditional::NotModified => {
                    hits[i].1 = self.cache.github.get(&full).map(|c| c.pushed_at.clone())
                }
                Conditional::Ok(v, etag) => {
                    self.fetched += 1;
                    if v["archived"] == true {
                        continue;
                    }
                    let pushed = v["pushed_at"].as_str().unwrap_or("").to_string();
                    if let Some(e) = etag {
                        self.etags.insert(full.clone(), e);
                    }
                    hits[i].1 = Some(pushed);
                }
                Conditional::Failed => {}
            }
        }
        // File trees of the hits whose cached score is stale, as far as the budget goes.
        let room = self.opts.max_api_calls.saturating_sub(self.fetched);
        let stale: Vec<(String, String)> = hits
            .iter()
            .filter(|h| !remote(&h.0))
            .filter_map(|h| Some((h.0.clone(), h.1.clone()?)))
            .filter(|(full, pushed)| {
                !self
                    .cache
                    .github
                    .get(full)
                    .is_some_and(|c| &c.pushed_at == pushed && c.rules == RULES_VERSION)
            })
            .take(room)
            .collect();
        let trees = par_map(&stale, |(full, _)| {
            gh_json(&["api", &format!("repos/{full}/git/trees/HEAD?recursive=1")])
        });
        for ((full, pushed), tree) in stale.into_iter().zip(trees) {
            self.fetched += 1;
            let Some(tree) = tree else { continue };
            let paths: Vec<String> = tree["tree"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["type"] == "blob")
                .filter_map(|e| e["path"].as_str().map(String::from))
                .collect();
            let (score, signals) = score(&paths);
            let etag = self.etags.remove(&full);
            let full_key = full.clone();
            self.cache.github.insert(
                full,
                Cached {
                    rules: RULES_VERSION,
                    pushed_at: pushed,
                    score,
                    signals,
                    etag,
                },
            );
            self.fresh.insert(full_key);
        }
        hits
    }
}

/// Run `f` over `items` on up to 8 threads (gh and git calls wait on the network).
fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let chunk = items.len().div_ceil(8).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = items
            .chunks(chunk)
            .map(|c| {
                let f = &f;
                s.spawn(move || c.iter().map(f).collect::<Vec<R>>())
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    })
}

/// Lowercase search terms of a keyword.
pub fn terms(kw: &str) -> Vec<String> {
    kw.split_whitespace().map(|t| t.to_lowercase()).collect()
}

/// Every term appears in `s` (case-insensitive), ignoring `-`, `_` and `.` so that
/// "pay api" matches `acme/payment-api`.
pub fn matches_terms(s: &str, terms: &[String]) -> bool {
    let norm = |x: &str| x.to_lowercase().replace(['-', '_', '.'], "");
    let hay = norm(s);
    !terms.is_empty() && terms.iter().all(|t| hay.contains(&norm(t)))
}

/// Discover over the given targets. Candidates and skips carry the scope that found them.
pub fn discover(targets: &[Target], opts: &Options, log: &mut dyn FnMut(&str)) -> Report {
    let cache_path = opts.home.join("discover-cache.json");
    let cache = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let mut run = Run {
        opts,
        log,
        found: Vec::new(),
        skipped: Vec::new(),
        examined: 0,
        seen_remote: Default::default(),
        cache,
        etags: BTreeMap::new(),
        fresh: Default::default(),
        fetched: 0,
        changed: 0,
        unchanged: 0,
        budget_out: false,
        scope: None,
    };
    // Local scopes first, so GitHub listings do not duplicate local clones.
    let mut ordered: Vec<&Target> = targets.iter().collect();
    ordered.sort_by_key(|t| match t.kind.as_str() {
        "path" => 0,
        "keyword" => 1,
        "repo" | "org" => 2,
        _ => 3,
    });
    for t in ordered {
        run.scope = t.id.clone();
        (run.log)(&format!("scope {}:{}", t.kind, t.value));
        match t.kind.as_str() {
            "path" => run.local(Path::new(&t.value), None),
            "keyword" => run.keyword(&t.value),
            "repo" if opts.github => run.repo(&t.value, None, true, None),
            "org" if opts.github && t.value == "@me" => {
                for o in me_and_orgs() {
                    run.owner(&o);
                }
            }
            "org" if opts.github => run.owner(&t.value),
            "url" => run.network(&t.value),
            "host" => run.network(&format!("https://{}/", t.value)),
            // Enumerated by an agent after this pass (crate::mcp).
            "mcp" => (run.log)(&format!("mcp:{} — enumerated by an agent next", t.value)),
            _ => (run.log)(&format!("skipped {}:{} (GitHub is off)", t.kind, t.value)),
        }
    }
    if let Ok(j) = serde_json::to_string(&run.cache) {
        let _ = std::fs::write(&cache_path, j);
    }
    let Run {
        mut found,
        mut skipped,
        examined,
        changed,
        unchanged,
        ..
    } = run;
    found.sort_by(|a, b| {
        b.explicit
            .cmp(&a.explicit)
            .then(b.score.cmp(&a.score))
            .then(a.title.cmp(&b.title))
    });
    let keep = opts.limit.max(found.iter().filter(|c| c.explicit).count());
    for c in found.drain(keep.min(found.len())..).collect::<Vec<_>>() {
        skipped.push(Skip {
            title: c.title.clone(),
            input: c.inputs[0].clone(),
            source: c.source.clone(),
            reason: "truncated".into(),
            detail: format!("score {} beyond the top {}", c.score, opts.limit),
            score: c.score,
            signals: c.signals,
            scope: c.scope,
        });
    }
    found.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.cmp(&b.title)));
    skipped.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.cmp(&b.title)));
    let report = Report {
        at: crate::scan::now_rfc3339(),
        min_score: opts.min_score,
        max_age_days: opts.max_age_days,
        examined,
        changed,
        unchanged,
        candidates: found,
        skipped,
        scopes: targets
            .iter()
            .map(|t| format!("{}:{}", t.kind, t.value))
            .collect(),
    };
    if opts.record
        && let Ok(j) = serde_json::to_string(&report)
    {
        let _ = std::fs::write(opts.home.join("discover-last.json"), j);
    }
    report
}

/// What a repository lacks to become a candidate, as a hint.
fn missing(signals: &BTreeMap<String, Vec<String>>) -> String {
    let docs = ["controls", "specification", "formal-spec"]
        .iter()
        .any(|k| signals.contains_key(*k));
    let code = [
        "infrastructure",
        "policy-config",
        "pipeline",
        "sensitive-code",
    ]
    .iter()
    .any(|k| signals.contains_key(*k));
    match (docs, code) {
        (false, false) => {
            " — no controls/specs and no IaC, policy, CI or sensitive code found".into()
        }
        (true, false) => {
            " — has documents but no IaC, policy config, CI or sensitive code to check them against"
                .into()
        }
        (false, true) => {
            " — has code/config but no controls or specifications to check it against".into()
        }
        _ => String::new(),
    }
}

/// Score one repository and explain it (for `parsentry discover --explain`).
pub fn explain(repo: &Path, opts: &Options) -> String {
    let files = git_files(repo);
    let (score, signals) = score(&files);
    let mut s = format!("{}\n  files: {}\n", repo.display(), files.len());
    if let Some(d) = last_commit_days(repo) {
        s += &format!(
            "  last commit: {d} days ago{}\n",
            if d > opts.max_age_days {
                format!(" — stale (> {})", opts.max_age_days)
            } else {
                String::new()
            }
        );
    }
    for (sig, w, _) in RULES {
        match signals.get(*sig) {
            Some(v) => s += &format!("  + {sig:<16} weight {w:<3} {}\n", v.join(", ")),
            None => s += &format!("  · {sig:<16} weight {w:<3} —\n"),
        }
    }
    s += &format!(
        "  score {score} (min {}){}\n",
        opts.min_score,
        if score >= opts.min_score {
            " → candidate".to_string()
        } else {
            missing(&signals)
        }
    );
    s
}

/// Days since an RFC 3339 UTC timestamp (YYYY-MM-DDTHH:MM:SSZ).
fn days_since(ts: &str) -> Option<u64> {
    let (y, m, d) = (
        ts.get(0..4)?.parse::<i64>().ok()?,
        ts.get(5..7)?.parse::<i64>().ok()?,
        ts.get(8..10)?.parse::<i64>().ok()?,
    );
    // Days from civil (Howard Hinnant).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs() as i64
        / 86400;
    Some((now - days).max(0) as u64)
}

/// Record candidates as drafts. Existing drafts keep their status (a dismissed
/// candidate stays dismissed); inputs that already have a scan are skipped.
pub fn save(store: &Store, found: &[Candidate]) -> Result<(usize, usize)> {
    let mut new = 0;
    let mut updated = 0;
    for c in found {
        let id = input::sha256(c.inputs.join("\n").as_bytes())[..12].to_string();
        match store.upsert_draft(&id, c)? {
            true => new += 1,
            false => updated += 1,
        }
    }
    Ok((new, updated))
}

/// Inputs of the GitHub drafts a local checkout supersedes: a local candidate
/// titled `github.com/owner/repo` replaces the `owner/repo` github draft.
pub fn superseded_github_inputs(found: &[Candidate]) -> Vec<Vec<String>> {
    found
        .iter()
        .filter(|c| c.source == "local")
        .filter_map(|c| c.title.strip_prefix("github.com/"))
        .filter(|full| full.split('/').count() == 2)
        .map(|full| vec![full.to_string()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_local_checkout_withdraws_the_old_github_draft() {
        let cand = |title: &str, input: &str, source: &str| Candidate {
            title: title.into(),
            inputs: vec![input.into()],
            source: source.into(),
            score: 50,
            signals: BTreeMap::new(),
            reason: String::new(),
            scope: None,
            explicit: false,
        };
        let d = tempfile::tempdir().unwrap();
        let store = Store::open(&d.path().join("p.db")).unwrap();
        let old = cand("acme/pay", "acme/pay", "github");
        let other = cand("acme/other", "acme/other", "github");
        save(&store, &[old, other]).unwrap();
        let local = cand("github.com/acme/pay", "/src/github.com/acme/pay", "local");
        let dupes = superseded_github_inputs(std::slice::from_ref(&local));
        assert_eq!(dupes, vec![v(&["acme/pay"])]);
        assert_eq!(store.withdraw_drafts(&dupes).unwrap(), 1);
        // Already withdrawn: a second run changes nothing.
        assert_eq!(store.withdraw_drafts(&dupes).unwrap(), 0);
        assert!(superseded_github_inputs(&[cand("upload", "/tmp/upload", "local")]).is_empty());
    }

    #[test]
    fn specs_plus_code_outrank_code_alone() {
        let (governed, s) = score(&v(&[
            "docs/controls.md",
            "spec/Pipeline.tla",
            ".github/workflows/deploy.yml",
            "infra/main.tf",
            "src/auth.rs",
        ]));
        let (plain, _) = score(&v(&["src/main.rs", "src/lib.rs", "README.md"]));
        assert!(governed > 80, "{governed}");
        assert_eq!(plain, 0);
        assert!(
            s.contains_key("controls")
                && s.contains_key("formal-spec")
                && s.contains_key("sensitive-code")
        );
    }

    #[test]
    fn policy_config_with_a_threat_model_is_a_candidate() {
        // e.g. an agent sandbox policy repository: settings files plus a threat model
        let (sc, s) = score(&v(&[
            "threat-model.md",
            "claude/managed-settings.attacker.json",
            "codex/requirements.attacker.toml",
            "requirements.txt",
        ]));
        assert!(sc >= 40, "{sc}");
        assert_eq!(
            s["policy-config"].len(),
            2,
            "requirements.txt is not policy"
        );
    }

    #[test]
    fn ignores_vendored_and_test_files() {
        let (sc, _) = score(&v(&["node_modules/x/auth.js", "tests/auth.rs"]));
        assert_eq!(sc, 0);
    }

    #[test]
    fn finds_local_repos() {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("github.com/acme/app");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("nested/.git")).unwrap();
        assert_eq!(local_repos(d.path()), vec![repo]);
    }

    fn git_repo(dir: &Path, files: &[&str]) {
        std::fs::create_dir_all(dir).unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(dir)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q"]);
        for f in files {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        git(&["add", "-A"]);
        git(&[
            "-c",
            "user.email=t@example.com",
            "-c",
            "user.name=t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "init",
        ]);
    }

    fn opts() -> Options {
        Options {
            record: true,
            home: std::env::temp_dir(),
            github: false,
            max_age_days: 180,
            min_score: 40,
            limit: 50,
            max_api_calls: 0,
        }
    }

    fn target(kind: &str, value: &str) -> Target {
        Target {
            id: Some(crate::scope::id(kind, value)),
            kind: kind.into(),
            value: value.into(),
        }
    }

    #[test]
    fn path_scopes_find_repositories_and_keep_explicit_ones() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("src");
        let governed = root.join("github.com/acme/payment-api");
        git_repo(
            &governed,
            &[
                "docs/controls.md",
                "spec/Pay.tla",
                ".github/workflows/ci.yml",
                "src/auth.rs",
            ],
        );
        let plain = root.join("github.com/acme/notes");
        git_repo(&plain, &["README.md"]);

        let t = target("path", &root.display().to_string());
        let r = discover(
            std::slice::from_ref(&t),
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert_eq!(r.candidates.len(), 1, "{:?}", r.candidates);
        assert_eq!(r.candidates[0].title, "github.com/acme/payment-api");
        assert_eq!(r.candidates[0].scope, t.id);
        assert_eq!(r.count("below-score"), 1);
        assert_eq!(r.scopes, vec![format!("path:{}", root.display())]);

        // A second run re-scores nothing: both checkouts are unchanged.
        assert_eq!((r.changed, r.unchanged), (2, 0));
        let r2 = discover(
            std::slice::from_ref(&t),
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert_eq!((r2.changed, r2.unchanged), (0, 2));
        assert_eq!(r2.candidates, r.candidates);
        // A commit changes one fingerprint.
        std::fs::write(governed.join("infra.tf"), "x").unwrap();
        Command::new("git")
            .arg("-C")
            .arg(&governed)
            .args(["add", "-A"])
            .output()
            .unwrap();
        let r3 = discover(
            std::slice::from_ref(&t),
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert_eq!((r3.changed, r3.unchanged), (1, 1));
        assert!(r3.candidates[0].signals.contains_key("infrastructure"));

        // Named directly, a repository is a candidate whatever it scores.
        let r = discover(
            &[target("path", &plain.display().to_string())],
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert_eq!(r.candidates.len(), 1);
        assert_eq!(r.candidates[0].inputs, vec![plain.display().to_string()]);

        // A folder without git (an upload): itself, scored from its files.
        let up = d.path().join("upload");
        std::fs::create_dir_all(up.join("infra")).unwrap();
        std::fs::write(up.join("infra/main.tf"), "x").unwrap();
        let r = discover(
            &[target("path", &up.display().to_string())],
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert_eq!(r.candidates[0].title, "upload");
        assert!(r.candidates[0].signals.contains_key("infrastructure"));
    }

    #[test]
    fn keywords_match_loosely() {
        let t = terms("Pay API");
        assert!(matches_terms("github.com/acme/payment-api", &t));
        assert!(matches_terms("acme/pay_api", &t));
        assert!(!matches_terms("acme/payments", &t));
        assert!(!matches_terms("anything", &[]));
    }

    #[test]
    fn unreachable_urls_are_passed_over_with_the_reason() {
        let d = tempfile::tempdir().unwrap();
        // Port 9 (discard) on loopback: refused at once, nothing leaves the machine.
        let r = discover(
            &[target("url", "http://127.0.0.1:9/")],
            &Options {
                home: d.path().into(),
                ..opts()
            },
            &mut |_| {},
        );
        assert!(r.candidates.is_empty());
        assert_eq!(r.skipped[0].reason, "unreachable");
        assert_eq!(r.skipped[0].input, "url:http://127.0.0.1:9/");
    }

    #[test]
    fn parses_days() {
        assert!(days_since("2000-01-01T00:00:00Z").unwrap() > 9000);
    }
}
