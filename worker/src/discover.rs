//! Automated discovery: find scan candidates and record them as drafts.
//!
//! OSINT-style, from what this machine can already see — no new credentials:
//! * local git repositories under the given roots (default: `ghq root`),
//! * GitHub repositories of the authenticated user and their organisations,
//!   through the local `gh` CLI (metadata plus one file-tree listing each).
//!
//! Each candidate is scored from signals that make spec-driven threat modeling
//! worthwhile: governance controls, specifications, IaC, CI pipelines, API
//! definitions, auth/payment/webhook code. Drafts wait for a person to start
//! them; discovery never starts a scan.

use crate::input;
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
}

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

pub fn ghq_root() -> Option<PathBuf> {
    let o = Command::new("ghq").arg("root").output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then(|| PathBuf::from(s))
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cached {
    pushed_at: String,
    score: u32,
    signals: BTreeMap<String, Vec<String>>,
}

/// Remaining REST quota (the rate_limit endpoint itself is free).
fn remaining() -> Option<i64> {
    gh_json(&["api", "rate_limit"]).and_then(|v| v["resources"]["core"]["remaining"].as_i64())
}

pub struct Options {
    pub roots: Vec<PathBuf>,
    pub owners: Vec<String>,
    pub github: bool,
    pub max_age_days: u64,
    pub min_score: u32,
    pub limit: usize,
    /// At most this many file-tree requests per run.
    pub max_api_calls: usize,
}

pub fn discover(opts: &Options, log: &mut dyn FnMut(&str)) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    let mut seen_remote = std::collections::BTreeSet::new();

    for root in &opts.roots {
        let repos = local_repos(root);
        log(&format!(
            "local: {} repositories under {}",
            repos.len(),
            root.display()
        ));
        for repo in repos {
            if last_commit_days(&repo).is_some_and(|d| d > opts.max_age_days) {
                continue;
            }
            // Remember owner/repo so GitHub discovery does not duplicate a local clone.
            if let Ok(rel) = repo.strip_prefix(root) {
                let parts: Vec<_> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
                    .collect();
                if parts.len() >= 2 {
                    seen_remote.insert(format!(
                        "{}/{}",
                        parts[parts.len() - 2],
                        parts[parts.len() - 1]
                    ));
                }
            }
            let (score, signals) = score(&git_files(&repo));
            if score >= opts.min_score {
                found.push(Candidate {
                    title: repo
                        .strip_prefix(root)
                        .unwrap_or(&repo)
                        .display()
                        .to_string(),
                    inputs: vec![repo.display().to_string()],
                    source: "local".into(),
                    score,
                    reason: reason(&signals),
                    signals,
                });
            }
        }
    }

    if opts.github {
        let cache_path = crate::store::home().join("discover-cache.json");
        let mut cache: BTreeMap<String, Cached> = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut fetched = 0usize;
        let mut owners = opts.owners.clone();
        if owners.is_empty() {
            if let Some(u) =
                gh_json(&["api", "user"]).and_then(|v| v["login"].as_str().map(String::from))
            {
                owners.push(u);
            }
            if let Some(orgs) = gh_json(&["api", "user/orgs"]) {
                owners.extend(
                    orgs.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|o| o["login"].as_str().map(String::from)),
                );
            }
        }
        for owner in owners {
            let Some(list) = gh_json(&[
                "repo",
                "list",
                &owner,
                "--limit",
                "200",
                "--no-archived",
                "--source",
                "--json",
                "nameWithOwner,pushedAt,isArchived,description",
            ]) else {
                log(&format!("github: cannot list {owner}"));
                continue;
            };
            let repos = list.as_array().cloned().unwrap_or_default();
            log(&format!("github: {} repositories of {owner}", repos.len()));
            for r in repos {
                let Some(full) = r["nameWithOwner"].as_str() else {
                    continue;
                };
                if seen_remote.contains(&full.to_lowercase()) || !input::is_owner_repo(full) {
                    continue;
                }
                if r["pushedAt"]
                    .as_str()
                    .and_then(days_since)
                    .is_some_and(|d| d > opts.max_age_days)
                {
                    continue;
                }
                // The REST quota is shared with every tool on this account: reuse the
                // last scoring while the repository has not been pushed, and stop
                // fetching trees once the budget or the remaining quota runs low.
                let pushed = r["pushedAt"].as_str().unwrap_or("").to_string();
                let (score, signals) = match cache.get(full).filter(|c| c.pushed_at == pushed) {
                    Some(c) => (c.score, c.signals.clone()),
                    None => {
                        if fetched >= opts.max_api_calls || remaining().is_some_and(|n| n < 1500) {
                            log(&format!(
                                "github: API budget reached; {full} and later repositories wait for the next run"
                            ));
                            break;
                        }
                        fetched += 1;
                        let Some(tree) =
                            gh_json(&["api", &format!("repos/{full}/git/trees/HEAD?recursive=1")])
                        else {
                            continue;
                        };
                        let paths: Vec<String> = tree["tree"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|e| e["type"] == "blob")
                            .filter_map(|e| e["path"].as_str().map(String::from))
                            .collect();
                        let sc = score(&paths);
                        cache.insert(
                            full.to_string(),
                            Cached {
                                pushed_at: pushed,
                                score: sc.0,
                                signals: sc.1.clone(),
                            },
                        );
                        sc
                    }
                };
                if score >= opts.min_score {
                    found.push(Candidate {
                        title: full.to_string(),
                        inputs: vec![full.to_string()],
                        source: "github".into(),
                        score,
                        reason: reason(&signals),
                        signals,
                    });
                }
            }
        }
        if let Ok(j) = serde_json::to_string(&cache) {
            let _ = std::fs::write(&cache_path, j);
        }
    }
    found.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.cmp(&b.title)));
    found.truncate(opts.limit);
    found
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

#[cfg(test)]
mod tests {
    use super::*;

    fn v(p: &[&str]) -> Vec<String> {
        p.iter().map(|s| s.to_string()).collect()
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

    #[test]
    fn parses_days() {
        assert!(days_since("2000-01-01T00:00:00Z").unwrap() > 9000);
    }
}
