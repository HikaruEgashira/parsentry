//! Deterministic checks: evidence for a requirement that needs no LLM and no model.
//!
//! A hand-written model (`--model`) can attach checks to a requirement's traceability:
//!
//! * `script`   — a shell command; exit 0 passes.
//! * `tftest`   — `<root>/tests/<file>#<run>`, a `terraform test` run. Results come from
//!   `--check-results` (the `terraform test -json` output of CI), else `terraform test` runs here.
//! * `run`      — the latest completed GitHub Actions run of a workflow (through `gh`), which must
//!   have succeeded (within `max_age`, when given), optionally with an unexpired artifact and a JSON
//!   field in an artifact that must hold one of the passing values.
//! * `snapshot` — a fresh, local JSON observation compared with a scalar.
//! * `external` — evidence kept elsewhere; the requirement needs review.
//!
//! Missing snapshot observations require review. Commands inherit the environment.

use crate::model::ThreatModel;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Check {
    /// Unique within the model.
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Kind {
    Script {
        /// Passed to `sh -c`.
        run: String,
        /// Working directory, relative to the model directory (default: the model directory).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        /// e.g. `10m` (default 10m).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout: Option<String>,
    },
    Tftest {
        /// `<root>/tests/<file>#<run>`, the root relative to the model directory.
        test: String,
    },
    Run {
        /// `owner/repo`
        repo: String,
        /// Workflow file name or id.
        workflow: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// An artifact the run must still hold (the evidence), matched by name prefix.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifact: Option<String>,
        /// The run must have finished within this long, e.g. `24h`, `7d`. Absent: no limit.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_age: Option<String>,
        /// A JSON field in a file of an artifact that must hold one of the passing values.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evidence: Option<Evidence>,
        /// `skip`: without `GH_TOKEN` / `GITHUB_TOKEN` the check is Not Run instead of Failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        if_no_token: Option<IfNoToken>,
    },
    Snapshot {
        file: String,
        pointer: String,
        equals: serde_json::Value,
        max_age: String,
    },
    External,
}

/// Evidence a run left in an artifact: `field` of the JSON `file` must be one of `pass`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Evidence {
    /// Artifact name prefix, e.g. `evidence-` for `evidence-<run_id>-<attempt>`.
    pub artifact: String,
    /// A JSON file inside the artifact, relative to its root.
    pub file: String,
    /// A field of that file; `a.b` reaches into objects.
    pub field: String,
    /// The values that pass (strings; numbers and booleans compare by their JSON text).
    pub pass: Vec<String>,
    /// Read the evidence of the newest run of the workflow (on the branch) that holds the artifact,
    /// instead of the latest run's: for a workflow that makes it only when it acts (an apply that
    /// runs only for a change). The latest run must still have succeeded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub newest_holding: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum IfNoToken {
    Skip,
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Script { .. } => "script",
            Kind::Tftest { .. } => "tftest",
            Kind::Run { .. } => "run",
            Kind::Snapshot { .. } => "snapshot",
            Kind::External => "external",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    Passed,
    Failed,
    NeedsReview,
    /// The check could not be attempted and its definition allows that (`if_no_token: skip`).
    NotRun,
}

/// One check's result, as recorded in `verify.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Outcome {
    pub requirement: String,
    pub check: String,
    pub kind: String,
    pub status: Status,
    pub detail: String,
    /// Where the evidence is: a run URL, a results file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    pub at: String,
}

/// Validation of the checks in a model. Returns every problem.
pub fn validate(model: &ThreatModel) -> Vec<String> {
    let mut e = Vec::new();
    let mut seen: BTreeMap<&str, &Check> = BTreeMap::new();
    for t in &model.traceability {
        for c in &t.checks {
            let at = format!("traceability {} check {}", t.requirement, c.id);
            if c.id.trim().is_empty() {
                e.push(format!("traceability {}: a check has no id", t.requirement));
            } else if let Some(prev) = seen.get(c.id.as_str()) {
                // The same check shared by several requirements runs once; a different one is an error.
                if *prev != c {
                    e.push(format!(
                        "duplicate check id {} with a different definition",
                        c.id
                    ));
                }
                continue;
            } else {
                seen.insert(c.id.as_str(), c);
            }
            match &c.kind {
                Kind::Script { run, timeout, .. } => {
                    if run.trim().is_empty() {
                        e.push(format!("{at}: script needs run"));
                    }
                    if let Some(t) = timeout
                        && parse_duration(t).is_none()
                    {
                        e.push(format!("{at}: timeout {t} is not a duration like 10m"));
                    }
                }
                Kind::Tftest { test } => {
                    if split_tftest(test).is_none() {
                        e.push(format!(
                            "{at}: test must be <root>/tests/<file>#<run>, got {test}"
                        ));
                    }
                }
                Kind::Run {
                    repo,
                    workflow,
                    max_age,
                    artifact,
                    evidence,
                    ..
                } => {
                    if repo.split('/').count() != 2 || repo.starts_with('-') {
                        e.push(format!("{at}: repo must be owner/repo"));
                    }
                    if workflow.trim().is_empty() || workflow.starts_with('-') {
                        e.push(format!("{at}: run needs workflow"));
                    }
                    if let Some(m) = max_age
                        && parse_duration(m).is_none()
                    {
                        e.push(format!(
                            "{at}: max_age {m} is not a duration like 24h or 7d"
                        ));
                    }
                    if artifact.as_deref().is_some_and(|a| a.trim().is_empty()) {
                        e.push(format!("{at}: artifact is empty"));
                    }
                    if let Some(ev) = evidence {
                        if ev.artifact.trim().is_empty() {
                            e.push(format!("{at}: evidence needs artifact"));
                        }
                        let f = Path::new(&ev.file);
                        if ev.file.trim().is_empty()
                            || f.is_absolute()
                            || f.components()
                                .any(|c| matches!(c, std::path::Component::ParentDir))
                        {
                            e.push(format!(
                                "{at}: evidence file must be a path inside the artifact"
                            ));
                        }
                        if ev.field.trim().is_empty() {
                            e.push(format!("{at}: evidence needs field"));
                        }
                        if ev.pass.is_empty() {
                            e.push(format!("{at}: evidence needs pass values"));
                        }
                    }
                }
                Kind::Snapshot {
                    file,
                    pointer,
                    equals,
                    max_age,
                } => {
                    if !valid_snapshot(file, pointer, equals, max_age) {
                        e.push(format!("{at}: snapshot needs a local JSON filename, JSON pointer, scalar equals and positive max_age"));
                    }
                }
                Kind::External => {
                    if c.description.trim().is_empty() {
                        e.push(format!(
                            "{at}: an external check needs a description of the evidence"
                        ));
                    }
                }
            }
        }
    }
    e
}

/// `<root>/tests/<file>#<run>` → (root, `tests/<file>`, run).
pub fn split_tftest(spec: &str) -> Option<(String, String, String)> {
    let (path, run) = spec.rsplit_once('#')?;
    let (root, file) = if let Some(f) = path.strip_prefix("tests/") {
        (String::new(), f)
    } else {
        let (r, f) = path.split_once("/tests/")?;
        (r.to_string(), f)
    };
    (!file.is_empty() && !run.is_empty()).then(|| (root, format!("tests/{file}"), run.into()))
}

/// `30s`, `10m`, `24h`, `7d`, `2w`.
pub fn parse_duration(s: &str) -> Option<Duration> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit())?);
    let n: u64 = n.parse().ok()?;
    let secs = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        "w" => 7 * 86400,
        _ => return None,
    };
    Some(Duration::from_secs(n.checked_mul(secs)?))
}

/// Seconds since the epoch of an RFC 3339 UTC time (`2026-12-07T01:02:03Z`, fraction and
/// offset allowed).
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let mut rest = &s[19..];
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "Z" | "z" => 0,
        o if o.len() == 6 && (o.starts_with('+') || o.starts_with('-')) => {
            let v = o[1..3].parse::<i64>().ok()? * 3600 + o[4..6].parse::<i64>().ok()? * 60;
            if o.starts_with('-') { -v } else { v }
        }
        _ => return None,
    };
    // Days from civil (Howard Hinnant).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86400 + h * 3600 + mi * 60 + se - offset)
}

/// Results handed in from CI with `--check-results`.
#[derive(Debug, Default)]
pub struct Results {
    /// `tests/<file>#<run>` → terraform's status (`pass`, `fail`, `error`, `skip`).
    pub tftest: BTreeMap<String, (String, String)>,
    /// check id → `pass` | `fail` (any kind).
    pub by_id: BTreeMap<String, (String, String)>,
    pub given: bool,
}

/// Each file is either `terraform test -json` output (NDJSON) or a JSON object
/// `{ "<check id>": "pass" | "fail" | { "status": …, "detail": … } }`.
pub fn load_results(paths: &[PathBuf]) -> Result<Results> {
    let mut r = Results {
        given: !paths.is_empty(),
        ..Default::default()
    };
    for p in paths {
        let text = std::fs::read_to_string(p)
            .with_context(|| format!("--check-results {}", p.display()))?;
        let src = p.display().to_string();
        if let Ok(serde_json::Value::Object(o)) = serde_json::from_str(&text)
            && o.get("type").is_none()
        {
            for (id, v) in o {
                let (status, detail) = match &v {
                    serde_json::Value::String(s) => (s.clone(), String::new()),
                    v => (
                        v["status"].as_str().unwrap_or("").to_string(),
                        v["detail"].as_str().unwrap_or("").to_string(),
                    ),
                };
                r.by_id
                    .insert(id, (status, format!("{src}{}", sep(&detail))));
            }
            continue;
        }
        let runs = tftest_runs(&text);
        if runs.is_empty() {
            bail!(
                "--check-results {}: neither terraform test -json output nor a JSON object of check results",
                p.display()
            );
        }
        for (k, status) in runs {
            r.tftest.insert(k, (status, src.clone()));
        }
    }
    Ok(r)
}

fn sep(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        format!(": {s}")
    }
}

/// `tests/<file>#<run>` → status, from `terraform test -json` output.
fn tftest_runs(ndjson: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in ndjson.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if v["type"] != "test_run" {
            continue;
        }
        let t = &v["test_run"];
        if t["progress"].as_str().is_some_and(|p| p != "complete") {
            continue;
        }
        if let (Some(path), Some(run), Some(status)) =
            (t["path"].as_str(), t["run"].as_str(), t["status"].as_str())
        {
            out.insert(format!("{path}#{run}"), status.to_string());
        }
    }
    out
}

pub struct Ctx<'a> {
    /// Paths in checks are relative to this (the model directory).
    pub base: &'a Path,
    pub results: &'a Results,
    /// Seconds since the epoch.
    pub now: i64,
    pub at: &'a str,
    /// Whether `gh` has a token in the environment (`GH_TOKEN` or `GITHUB_TOKEN`).
    pub gh_token: bool,
}

/// Whether the environment holds a token for `gh`.
pub fn gh_token_in_env() -> bool {
    ["GH_TOKEN", "GITHUB_TOKEN"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()))
}

/// Run every check of the model.
pub fn run_all(
    model: &ThreatModel,
    ctx: &Ctx,
    cached: &[Outcome],
    mut each: impl FnMut(&Outcome),
) -> Vec<Outcome> {
    let mut out = Vec::new();
    let previous: BTreeMap<_, _> = cached
        .iter()
        .map(|outcome| ((&outcome.requirement, &outcome.check), outcome))
        .collect();
    // A check shared by several requirements (same id and definition) runs once.
    let mut done: BTreeMap<String, (Status, String, Option<String>)> = BTreeMap::new();
    for t in &model.traceability {
        for c in &t.checks {
            if !matches!(c.kind, Kind::Snapshot { .. })
                && let Some(&prior) = previous.get(&(&t.requirement, &c.id))
            {
                out.push(prior.clone());
                continue;
            }
            let (status, detail, evidence) = done
                .entry(c.id.clone())
                .or_insert_with(|| run_one(c, ctx))
                .clone();
            let o = Outcome {
                requirement: t.requirement.clone(),
                check: c.id.clone(),
                kind: c.kind.name().into(),
                status,
                detail,
                evidence,
                at: ctx.at.into(),
            };
            each(&o);
            out.push(o);
        }
    }
    out
}

fn verdict(status: &str) -> Status {
    if status == "pass" {
        Status::Passed
    } else {
        Status::Failed
    }
}

fn valid_snapshot(file: &str, pointer: &str, equals: &serde_json::Value, max_age: &str) -> bool {
    file.len() <= 255
        && file.ends_with(".json")
        && file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        && pointer.starts_with('/')
        && pointer.len() <= 512
        && pointer
            .split('~')
            .skip(1)
            .all(|part| part.starts_with(['0', '1']))
        && !pointer.chars().any(char::is_control)
        && (equals.is_boolean()
            || equals.is_number()
            || equals
                .as_str()
                .is_some_and(|text| !text.trim().is_empty() && text.len() <= 4096))
        && parse_duration(max_age).is_some_and(|age| !age.is_zero())
}

fn snapshot(
    ctx: &Ctx,
    file: &str,
    pointer: &str,
    equals: &serde_json::Value,
    max_age: &str,
) -> (Status, String, Option<String>) {
    use std::io::Read;
    const LIMIT: u64 = 1024 * 1024;
    if !valid_snapshot(file, pointer, equals, max_age) {
        return (
            Status::NeedsReview,
            "invalid snapshot definition".into(),
            None,
        );
    }
    let path = ctx.base.join(file);
    let mut bytes = Vec::new();
    if !path
        .symlink_metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() <= LIMIT)
        || std::fs::File::open(path)
            .and_then(|input| input.take(LIMIT + 1).read_to_end(&mut bytes))
            .is_err()
        || bytes.len() as u64 > LIMIT
    {
        return (
            Status::NeedsReview,
            "snapshot unavailable or oversized".into(),
            Some(file.into()),
        );
    }
    let source = format!("{file} sha256:{}", crate::input::sha256(&bytes));
    let review = |reason: &str| {
        (
            Status::NeedsReview,
            format!("{pointer}: {reason}"),
            Some(source.clone()),
        )
    };
    let Ok(data) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return review("invalid JSON");
    };
    let Some(observed) = data.get("observed_at").and_then(|value| value.as_u64()) else {
        return review("missing or invalid observed_at");
    };
    let age = u64::try_from(ctx.now)
        .ok()
        .and_then(|now| now.checked_sub(observed));
    if age.is_none_or(|seconds| seconds > parse_duration(max_age).unwrap().as_secs()) {
        return review("stale or future observation");
    }
    let Some(actual) = data.pointer(pointer).filter(|value| !value.is_null()) else {
        return review("missing observation");
    };
    if actual.is_boolean() != equals.is_boolean()
        || actual.is_number() != equals.is_number()
        || actual.is_string() != equals.is_string()
    {
        return review("invalid observation type");
    }
    let (status, result) = if actual == equals {
        (Status::Passed, "matched")
    } else {
        (Status::Failed, "contradicted")
    };
    (
        status,
        format!("{pointer}: {result} at {observed}"),
        Some(source),
    )
}

fn run_one(c: &Check, ctx: &Ctx) -> (Status, String, Option<String>) {
    if !matches!(c.kind, Kind::External | Kind::Snapshot { .. })
        && let Some((s, src)) = ctx.results.by_id.get(&c.id)
    {
        return (
            verdict(s),
            format!("{s} (reported in {src})"),
            Some(src.clone()),
        );
    }
    match &c.kind {
        Kind::Snapshot {
            file,
            pointer,
            equals,
            max_age,
        } => snapshot(ctx, file, pointer, equals, max_age),
        Kind::External => (
            Status::NeedsReview,
            format!("External evidence: {}", c.description),
            None,
        ),
        Kind::Script { run, cwd, timeout } => {
            let dir = ctx.base.join(cwd.as_deref().unwrap_or("."));
            let limit = timeout
                .as_deref()
                .and_then(parse_duration)
                .unwrap_or(Duration::from_secs(600));
            let mut cmd = Command::new("sh");
            cmd.arg("-c").arg(run).current_dir(&dir);
            cmd.env("PARSENTRY_CHECK", &c.id);
            match run_with_timeout(cmd, limit) {
                Ok((Some(0), out)) => (Status::Passed, tail(&out, "exit 0"), None),
                Ok((Some(code), out)) => {
                    (Status::Failed, tail(&out, &format!("exit {code}")), None)
                }
                Ok((None, _)) => (
                    Status::Failed,
                    format!("timed out after {}s", limit.as_secs()),
                    None,
                ),
                Err(e) => (Status::Failed, format!("could not run: {e:#}"), None),
            }
        }
        Kind::Tftest { test } => {
            let Some((root, file, run)) = split_tftest(test) else {
                return (Status::Failed, format!("bad test {test}"), None);
            };
            let key = format!("{file}#{run}");
            if ctx.results.given {
                return match ctx.results.tftest.get(&key) {
                    Some((s, src)) => (
                        verdict(s),
                        format!("terraform test {key}: {s}"),
                        Some(src.clone()),
                    ),
                    None => (
                        Status::Failed,
                        format!("no result for {key} in --check-results"),
                        None,
                    ),
                };
            }
            let dir = ctx.base.join(if root.is_empty() { "." } else { &root });
            let mut cmd = Command::new("terraform");
            cmd.arg(format!("-chdir={}", dir.display()))
                .args(["test", "-json", "-no-color"])
                .arg(format!("-filter={file}"));
            match run_with_timeout(cmd, Duration::from_secs(1800)) {
                Ok((_, out)) => match tftest_runs(&out).get(&key) {
                    Some(s) => (verdict(s), format!("terraform test {key}: {s}"), None),
                    None => (
                        Status::Failed,
                        tail(&out, &format!("terraform test reported no run {key}")),
                        None,
                    ),
                },
                Err(e) => (
                    Status::Failed,
                    format!("terraform test could not run: {e:#}"),
                    None,
                ),
            }
        }
        Kind::Run {
            if_no_token: Some(IfNoToken::Skip),
            ..
        } if !ctx.gh_token => (
            Status::NotRun,
            "no GH_TOKEN or GITHUB_TOKEN; skipped (if_no_token: skip)".into(),
            None,
        ),
        Kind::Run {
            repo,
            workflow,
            branch,
            artifact,
            max_age,
            evidence,
            ..
        } => gh_run(
            repo,
            workflow,
            branch.as_deref(),
            artifact.as_deref(),
            max_age.as_deref(),
            evidence.as_ref(),
            ctx,
        ),
    }
}

fn gh() -> Command {
    // Tests point this at a stand-in; `gh` reads its credentials from the environment.
    Command::new(std::env::var("PARSENTRY_GH").unwrap_or_else(|_| "gh".into()))
}

fn gh_run(
    repo: &str,
    workflow: &str,
    branch: Option<&str>,
    artifact: Option<&str>,
    max_age: Option<&str>,
    evidence: Option<&Evidence>,
    ctx: &Ctx,
) -> (Status, String, Option<String>) {
    let fail = |d: String, ev: Option<String>| (Status::Failed, d, ev);
    let mut cmd = gh();
    cmd.args(["run", "list", "-R", repo, "--workflow", workflow])
        .args(["--status", "completed", "--limit", "1"])
        .args(["--json", "conclusion,updatedAt,startedAt,url,databaseId"]);
    if let Some(b) = branch {
        cmd.args(["--branch", b]);
    }
    let out = match run_with_timeout(cmd, Duration::from_secs(60)) {
        Ok((Some(0), out)) => out,
        Ok((_, out)) => return fail(tail(&out, "gh run list failed"), None),
        Err(e) => return fail(format!("gh could not run: {e:#}"), None),
    };
    let runs: Vec<serde_json::Value> = serde_json::from_str(out.trim()).unwrap_or_default();
    let Some(r) = runs.first() else {
        return fail(format!("no completed run of {workflow} in {repo}"), None);
    };
    let url = r["url"].as_str().map(String::from);
    let conclusion = r["conclusion"].as_str().unwrap_or("");
    if conclusion != "success" {
        return fail(format!("the latest run concluded {conclusion}"), url);
    }
    let Some(t) = r["updatedAt"].as_str().and_then(parse_rfc3339) else {
        return fail("the latest run has no time".into(), url);
    };
    let age = ctx.now - t;
    if let Some(max_age) = max_age {
        let limit = parse_duration(max_age).unwrap_or_default().as_secs() as i64;
        if age > limit {
            return fail(
                format!(
                    "the latest successful run is {}h old, older than max_age {max_age}",
                    age / 3600
                ),
                url,
            );
        }
    }
    let id = r["databaseId"].as_i64().unwrap_or(0);
    // (name, created) of the run's unexpired artifacts, newest first.
    let mut arts: Vec<(String, i64)> = Vec::new();
    if artifact.is_some() || evidence.is_some_and(|e| !e.newest_holding) {
        let mut cmd = gh();
        cmd.args(["api", "--paginate"]).arg(format!(
            "repos/{repo}/actions/runs/{id}/artifacts?per_page=100"
        ));
        let out = match run_with_timeout(cmd, Duration::from_secs(120)) {
            Ok((Some(0), out)) => out,
            Ok((_, out)) => return fail(tail(&out, "gh api artifacts failed"), url),
            Err(e) => return fail(format!("gh could not run: {e:#}"), url),
        };
        // `--paginate` prints one JSON object per page, back to back.
        for page in serde_json::Deserializer::from_str(&out).into_iter::<serde_json::Value>() {
            let Ok(page) = page else { break };
            for x in page["artifacts"].as_array().into_iter().flatten() {
                if x["expired"] == serde_json::Value::Bool(true) {
                    continue;
                }
                if let Some(n) = x["name"].as_str() {
                    let at = x["created_at"].as_str().and_then(parse_rfc3339);
                    arts.push((n.to_string(), at.unwrap_or(i64::MIN)));
                }
            }
        }
        arts.sort_by_key(|a| std::cmp::Reverse(a.1));
    }
    // Names are matched by prefix: `evidence-` finds `evidence-<run_id>-<attempt>`.
    let find = |prefix: &str, since: i64| {
        arts.iter()
            .find(|(n, at)| n.starts_with(prefix) && *at >= since)
            .map(|(n, _)| n.clone())
    };
    if let Some(name) = artifact
        && find(name, i64::MIN).is_none()
    {
        return fail(format!("the run holds no unexpired artifact {name}"), url);
    }
    let mut detail = format!("the latest run succeeded {}h ago", age.max(0) / 3600);
    if let Some(ev) = evidence
        && ev.newest_holding
    {
        let (eid, name, eurl) = match newest_holding(repo, workflow, branch, &ev.artifact) {
            Ok(Some(found)) => found,
            Ok(None) => {
                return fail(
                    format!(
                        "no run of {workflow} holds an unexpired evidence artifact {}",
                        ev.artifact
                    ),
                    url,
                );
            }
            Err(e) => return fail(format!("{e:#}"), url),
        };
        let at = eurl.clone().unwrap_or_else(|| format!("run {eid}"));
        return match read_evidence(repo, eid, &name, ev) {
            Ok(v) if ev.pass.contains(&v) => {
                detail.push_str(&format!(
                    "; evidence {}:{} of {at} = {v}",
                    ev.file, ev.field
                ));
                (Status::Passed, detail, eurl.or(url))
            }
            Ok(v) => fail(
                format!(
                    "evidence {name}/{} {} of {at} is {v}, not one of {}",
                    ev.file,
                    ev.field,
                    ev.pass.join(", ")
                ),
                eurl.or(url),
            ),
            Err(e) => fail(format!("evidence {name}/{}: {e:#}", ev.file), eurl.or(url)),
        };
    }
    if let Some(ev) = evidence {
        // Only the judged attempt's evidence counts: an artifact of an earlier attempt of the
        // same run was made before this attempt started.
        let since = r["startedAt"]
            .as_str()
            .and_then(parse_rfc3339)
            .unwrap_or(i64::MIN);
        let Some(name) = find(&ev.artifact, since) else {
            return fail(
                format!(
                    "the latest attempt holds no unexpired evidence artifact {}",
                    ev.artifact
                ),
                url,
            );
        };
        match read_evidence(repo, id, &name, ev) {
            Ok(v) if ev.pass.contains(&v) => {
                detail.push_str(&format!("; evidence {}:{} = {v}", ev.file, ev.field));
            }
            Ok(v) => {
                return fail(
                    format!(
                        "evidence {name}/{} {} is {v}, not one of {}",
                        ev.file,
                        ev.field,
                        ev.pass.join(", ")
                    ),
                    url,
                );
            }
            Err(e) => return fail(format!("evidence {name}/{}: {e:#}", ev.file), url),
        }
    }
    (Status::Passed, detail, url)
}

/// The newest unexpired artifact named `prefix…` of a run of `workflow` (on `branch`): the run id,
/// the artifact's name and the run's URL. The repository's artifacts come newest first; at most
/// five pages of them are read, and each candidate run is looked up once.
fn newest_holding(
    repo: &str,
    workflow: &str,
    branch: Option<&str>,
    prefix: &str,
) -> Result<Option<(i64, String, Option<String>)>> {
    let api = |path: String| -> Result<serde_json::Value> {
        let mut cmd = gh();
        cmd.arg("api").arg(&path);
        match run_with_timeout(cmd, Duration::from_secs(60))? {
            (Some(0), out) => {
                serde_json::from_str(out.trim()).with_context(|| format!("gh api {path}"))
            }
            (_, out) => bail!("{}", tail(&out, &format!("gh api {path} failed"))),
        }
    };
    // GitHub lists a repository's artifacts by id, which does not follow their creation time: gather
    // the candidates of the first pages, then take them newest first by `created_at`.
    let mut found: Vec<(i64, i64, String)> = Vec::new();
    for page in 1..=5 {
        let list = api(format!(
            "repos/{repo}/actions/artifacts?per_page=100&page={page}"
        ))?;
        let arts = list["artifacts"].as_array().cloned().unwrap_or_default();
        for a in &arts {
            let Some(name) = a["name"].as_str() else {
                continue;
            };
            if a["expired"] == serde_json::Value::Bool(true) || !name.starts_with(prefix) {
                continue;
            }
            let run = &a["workflow_run"];
            if let Some(b) = branch
                && run["head_branch"].as_str() != Some(b)
            {
                continue;
            }
            let Some(id) = run["id"].as_i64() else {
                continue;
            };
            let at = a["created_at"]
                .as_str()
                .and_then(parse_rfc3339)
                .unwrap_or(i64::MIN);
            found.push((at, id, name.to_string()));
        }
        if arts.len() < 100 {
            break;
        }
    }
    found.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut seen: BTreeMap<i64, bool> = BTreeMap::new();
    for (_, id, name) in found {
        if seen.contains_key(&id) {
            continue;
        }
        let r = api(format!("repos/{repo}/actions/runs/{id}"))?;
        let ours = r["path"]
            .as_str()
            .is_some_and(|p| p.rsplit('/').next() == Some(workflow))
            || r["workflow_id"].as_i64().map(|w| w.to_string()).as_deref() == Some(workflow);
        seen.insert(id, ours);
        if ours {
            let url = r["html_url"].as_str().map(String::from);
            return Ok(Some((id, name, url)));
        }
    }
    Ok(None)
}

/// Download one artifact of a run and read `field` from its JSON `file`, as text.
fn read_evidence(repo: &str, id: i64, name: &str, ev: &Evidence) -> Result<String> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = tempfile_dir()?.join(format!(
        "evidence-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let mut cmd = gh();
    cmd.args([
        "run",
        "download",
        &id.to_string(),
        "-R",
        repo,
        "-n",
        name,
        "-D",
    ])
    .arg(&dir);
    let res = (|| {
        match run_with_timeout(cmd, Duration::from_secs(300))? {
            (Some(0), _) => {}
            (_, out) => bail!("{}", tail(&out, "gh run download failed")),
        }
        let text = std::fs::read_to_string(dir.join(&ev.file))
            .with_context(|| format!("no file {}", ev.file))?;
        let json: serde_json::Value =
            serde_json::from_str(&text).with_context(|| format!("{} is not JSON", ev.file))?;
        let v = json_path(&json, &ev.field).with_context(|| format!("no field {}", ev.field))?;
        Ok(match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    })();
    let _ = std::fs::remove_dir_all(&dir);
    res
}

/// Follows a dotted path; a segment indexes an array when the value there is one (`failing.0.result`).
fn json_path<'a>(json: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    path.split('.').try_fold(json, |v, k| match v {
        serde_json::Value::Array(a) => a.get(k.parse::<usize>().ok()?),
        _ => v.get(k),
    })
}

/// Run a command with a time limit; stdout and stderr together.
fn run_with_timeout(mut cmd: Command, limit: Duration) -> Result<(Option<i32>, String)> {
    let dir = tempfile_dir()?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let out_path = dir.join(format!(
        "check-{}-{}.log",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let f = std::fs::File::create(&out_path)?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(f.try_clone()?)
        .stderr(f)
        .spawn()
        .with_context(|| format!("{:?}", cmd.get_program()))?;
    let start = Instant::now();
    let code = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s.code().unwrap_or(-1));
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let out = std::fs::read(&out_path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let _ = std::fs::remove_file(&out_path);
    Ok((code, out))
}

fn tempfile_dir() -> Result<PathBuf> {
    let d = std::env::temp_dir().join("parsentry-checks");
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

/// The last lines of a command's output, after a headline.
fn tail(out: &str, head: &str) -> String {
    let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
    let last = &lines[lines.len().saturating_sub(10)..];
    if last.is_empty() {
        head.to_string()
    } else {
        format!("{head}\n{}", last.join("\n"))
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn json_path_reaches_into_arrays() {
        let j: serde_json::Value =
            serde_json::from_str(r#"{"a":{"b":"x"},"failing":[{"result":"Failed"}]}"#).unwrap();
        assert_eq!(json_path(&j, "a.b").unwrap(), "x");
        assert_eq!(json_path(&j, "failing.0.result").unwrap(), "Failed");
        assert!(json_path(&j, "failing.1.result").is_none());
        assert!(json_path(&j, "failing.x").is_none());
    }

    use super::*;
    use crate::model::{Requirement, Trace};

    fn model(checks: Vec<Check>) -> ThreatModel {
        ThreatModel {
            requirements: vec![Requirement {
                id: "R1".into(),
                text: "t".into(),
                ..Default::default()
            }],
            traceability: vec![Trace {
                requirement: "R1".into(),
                checks,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn check(id: &str, kind: Kind) -> Check {
        Check {
            id: id.into(),
            description: String::new(),
            kind,
        }
    }

    fn script(id: &str, run: &str) -> Check {
        check(
            id,
            Kind::Script {
                run: run.into(),
                cwd: None,
                timeout: None,
            },
        )
    }

    fn run(m: &ThreatModel, base: &Path, results: &Results, now: i64) -> Vec<Outcome> {
        run_all(
            m,
            &Ctx {
                base,
                results,
                now,
                at: "2026-12-07T00:00:00Z",
                gh_token: true,
            },
            &[],
            |_| {},
        )
    }

    #[test]
    fn snapshot_refreshes_without_replaying_commands_or_accepting_ci_overrides() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("facts.json");
        let check: Check = serde_json::from_str(r#"{"id":"approval","kind":"snapshot","file":"facts.json","pointer":"/gates/approved","equals":true,"max_age":"1m"}"#).unwrap();
        let model = model(vec![check, script("once", "mkdir once")]);
        assert!(validate(&model).is_empty());
        let mut results = Results::default();
        results
            .by_id
            .insert("approval".into(), ("pass".into(), "ci".into()));
        let mut ctx = Ctx {
            base: dir.path(),
            now: 160,
            at: "now",
            results: &results,
            gh_token: false,
        };
        let mut cached = run_all(&model, &ctx, &[], |_| {});
        assert_eq!(cached[0].status, Status::NeedsReview);
        for (data, expected) in [
            (
                r#"{"observed_at":100,"gates":{"approved":true}}"#,
                Status::Passed,
            ),
            (
                r#"{"observed_at":100,"gates":{"approved":false}}"#,
                Status::Failed,
            ),
            (
                r#"{"observed_at":100,"gates":{"approved":null}}"#,
                Status::NeedsReview,
            ),
            (
                r#"{"observed_at":100,"gates":{"approved":"true"}}"#,
                Status::NeedsReview,
            ),
            (r#"{"observed_at":100}"#, Status::NeedsReview),
            (
                r#"{"observed_at":161,"gates":{"approved":true}}"#,
                Status::NeedsReview,
            ),
            (r#"{"gates":{"approved":true}}"#, Status::NeedsReview),
            ("{", Status::NeedsReview),
        ] {
            std::fs::write(&file, data).unwrap();
            cached = run_all(&model, &ctx, &cached, |_| {});
            assert_eq!(cached[0].status, expected);
            assert_eq!(
                cached[0].evidence,
                Some(format!(
                    "facts.json sha256:{}",
                    crate::input::sha256(data.as_bytes())
                ))
            );
            assert_eq!(cached[1].status, Status::Passed);
        }
        std::fs::write(&file, r#"{"observed_at":100,"gates":{"approved":true}}"#).unwrap();
        cached = run_all(&model, &ctx, &cached, |_| {});
        assert_eq!(cached[0].status, Status::Passed);
        ctx.now += 1;
        assert_eq!(
            run_all(&model, &ctx, &cached, |_| {})[0].status,
            Status::NeedsReview
        );
    }

    #[test]
    fn snapshot_limits_and_scalar_types() {
        use serde_json::json;
        for invalid in ["../a.json", "/a.json", "a/b.json", "cmd;true.json"] {
            assert!(!valid_snapshot(invalid, "/value", &json!(1), "1h"));
        }
        for age in ["0s", "18446744073709551615w", "forever"] {
            assert!(!valid_snapshot("a.json", "/value", &json!(1), age));
        }
        for value in [json!(null), json!([]), json!({}), json!("")] {
            assert!(!valid_snapshot("a.json", "/value", &value, "1h"));
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        let results = Results::default();
        let ctx = Ctx {
            base: dir.path(),
            now: 42,
            at: "now",
            results: &results,
            gh_token: false,
        };
        std::fs::write(
            &file,
            r#"{"observed_at":42,"values":[0,"$(touch injected)"]}"#,
        )
        .unwrap();
        for (pointer, expected) in [
            ("/values/0", json!(0)),
            ("/values/1", json!("$(touch injected)")),
        ] {
            assert_eq!(
                snapshot(&ctx, "a.json", pointer, &expected, "1h").0,
                Status::Passed
            );
        }
        assert!(!dir.path().join("injected").exists());
        std::fs::write(file, vec![b' '; 1024 * 1024 + 1]).unwrap();
        assert_eq!(
            snapshot(&ctx, "a.json", "/value", &json!(0), "1h").0,
            Status::NeedsReview
        );
    }

    #[test]
    fn parses_the_check_kinds() {
        let t: Trace = serde_json::from_str(
            r#"{"requirement":"R1","checks":[
              {"id":"a","kind":"script","run":"true"},
              {"id":"b","kind":"tftest","test":"infra/tests/s.tftest.hcl#enc"},
              {"id":"c","kind":"run","repo":"o/r","workflow":"w.yml","max_age":"7d"},
              {"id":"d","kind":"external","description":"kept by the team"}]}"#,
        )
        .unwrap();
        assert_eq!(
            t.checks.iter().map(|c| c.kind.name()).collect::<Vec<_>>(),
            ["script", "tftest", "run", "external"]
        );
        assert!(validate(&model(t.checks)).is_empty());
    }

    #[test]
    fn validation_reports_bad_checks() {
        let e = validate(&model(vec![
            script("a", ""),
            script("a", "true"),
            check("t", Kind::Tftest { test: "x#y".into() }),
            check(
                "r",
                Kind::Run {
                    repo: "x".into(),
                    workflow: "w".into(),
                    branch: None,
                    artifact: None,
                    max_age: Some("soon".into()),
                    evidence: Some(Evidence {
                        artifact: "e-".into(),
                        file: "../x.json".into(),
                        field: "".into(),
                        pass: vec![],
                        newest_holding: false,
                    }),
                    if_no_token: None,
                },
            ),
            check("e", Kind::External),
        ]))
        .join("\n");
        for n in [
            "script needs run",
            "duplicate check id a",
            "<root>/tests/<file>#<run>",
            "owner/repo",
            "max_age soon",
            "description of the evidence",
            "evidence file must be a path inside the artifact",
            "evidence needs field",
            "evidence needs pass values",
        ] {
            assert!(e.contains(n), "missing {n} in\n{e}");
        }
    }

    #[test]
    fn tftest_spec_and_times() {
        assert_eq!(
            split_tftest("infra/aws/tests/s.tftest.hcl#enc"),
            Some((
                "infra/aws".into(),
                "tests/s.tftest.hcl".into(),
                "enc".into()
            ))
        );
        assert_eq!(
            split_tftest("tests/s.tftest.hcl#enc").unwrap().0,
            String::new()
        );
        assert_eq!(parse_duration("7d"), Some(Duration::from_secs(604800)));
        assert_eq!(parse_duration("7"), None);
        assert_eq!(parse_rfc3339("1970-01-02T00:00:00Z"), Some(86400));
        assert_eq!(
            parse_rfc3339("2026-12-07T09:00:00.5+09:00"),
            parse_rfc3339("2026-12-07T00:00:00Z")
        );
        let now = crate::scan::now_rfc3339();
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((parse_rfc3339(&now).unwrap() - secs).abs() < 5);
    }

    #[test]
    fn scripts_pass_on_exit_zero_and_external_needs_review() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("storage.tf"), "encrypted = true\n").unwrap();
        let mut ext = check("e", Kind::External);
        ext.description = "the access review record".into();
        let m = model(vec![
            script("ok", "grep -q 'encrypted = true' storage.tf"),
            script("bad", "echo nope; exit 3"),
            ext,
        ]);
        let o = run(&m, d.path(), &Results::default(), 0);
        assert_eq!(o[0].status, Status::Passed);
        assert_eq!(o[1].status, Status::Failed);
        assert!(o[1].detail.starts_with("exit 3") && o[1].detail.contains("nope"));
        assert_eq!(o[2].status, Status::NeedsReview);
    }

    #[test]
    fn results_from_ci_decide_tftest_and_any_check() {
        let d = tempfile::tempdir().unwrap();
        let tf = d.path().join("tftest.json");
        std::fs::write(
            &tf,
            [
                r#"{"@level":"info","type":"version","terraform":"1.9.0"}"#,
                r#"{"type":"test_run","test_run":{"path":"tests/s.tftest.hcl","run":"enc","progress":"complete","status":"pass"}}"#,
                r#"{"type":"test_run","test_run":{"path":"tests/s.tftest.hcl","run":"tls","progress":"complete","status":"fail"}}"#,
            ]
            .join("\n"),
        )
        .unwrap();
        let ids = d.path().join("ids.json");
        std::fs::write(&ids, r#"{"s":"fail"}"#).unwrap();
        let r = load_results(&[tf, ids]).unwrap();
        let t = |id: &str, test: &str| check(id, Kind::Tftest { test: test.into() });
        let m = model(vec![
            t("a", "infra/tests/s.tftest.hcl#enc"),
            t("b", "infra/tests/s.tftest.hcl#tls"),
            t("c", "infra/tests/s.tftest.hcl#missing"),
            script("s", "true"),
        ]);
        let o = run(&m, d.path(), &r, 0);
        let st: Vec<Status> = o.iter().map(|o| o.status).collect();
        assert_eq!(
            st,
            [
                Status::Passed,
                Status::Failed,
                Status::Failed,
                Status::Failed
            ]
        );
        assert!(o[2].detail.contains("no result"));
        let bad = d.path().join("bad.json");
        std::fs::write(&bad, "not json").unwrap();
        assert!(load_results(&[bad]).is_err());
    }

    fn shared(id: &str, run: &str) -> ThreatModel {
        let mut m = model(vec![script(id, run)]);
        m.requirements.push(Requirement {
            id: "R2".into(),
            text: "t".into(),
            ..Default::default()
        });
        m.traceability.push(Trace {
            requirement: "R2".into(),
            checks: vec![script(id, run)],
            ..Default::default()
        });
        m
    }

    #[test]
    fn a_check_shared_by_requirements_runs_once() {
        let d = tempfile::tempdir().unwrap();
        let m = shared("s", "echo x >> count");
        assert!(validate(&m).is_empty(), "{:?}", validate(&m));
        let o = run(&m, d.path(), &Results::default(), 0);
        assert_eq!(
            o.iter()
                .map(|o| (o.requirement.as_str(), o.status))
                .collect::<Vec<_>>(),
            [("R1", Status::Passed), ("R2", Status::Passed)]
        );
        assert_eq!(
            std::fs::read_to_string(d.path().join("count")).unwrap(),
            "x\n"
        );
        let mut m = shared("s", "true");
        m.traceability[1].checks = vec![script("s", "false")];
        assert!(validate(&m)[0].contains("duplicate check id s with a different definition"));
    }

    #[test]
    fn run_checks_parse_without_max_age_and_with_evidence() {
        let t: Trace = serde_json::from_str(
            r#"{"requirement":"R1","checks":[{"id":"c","kind":"run","repo":"o/r","workflow":"drift.yml",
              "if_no_token":"skip",
              "evidence":{"artifact":"evidence-","file":"result.json","field":"status","pass":["clean"]}}]}"#,
        )
        .unwrap();
        assert!(validate(&model(t.checks.clone())).is_empty());
        let Kind::Run {
            max_age,
            evidence,
            if_no_token,
            ..
        } = &t.checks[0].kind
        else {
            panic!()
        };
        assert!(max_age.is_none() && evidence.is_some());
        assert_eq!(*if_no_token, Some(IfNoToken::Skip));
    }

    /// The tests that point PARSENTRY_GH at a stand-in run one at a time.
    static GH_STAND_IN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn runs_must_be_fresh_successful_and_hold_evidence() {
        let _gh = GH_STAND_IN.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        // A stand-in for gh: the run list, the artifacts and their contents come from files.
        let gh = d.path().join("gh");
        std::fs::write(
            &gh,
            format!(
                "#!/bin/sh\ncase \"$1 $2\" in\n\
                 'run list') cat {0}/runs.json ;;\n\
                 'run download') for a; do dir=$a; done; echo \"$*\" > {0}/downloaded; cp {0}/result.json \"$dir/\" ;;\n\
                 api*) cat {0}/artifacts.json ;;\nesac\n",
                d.path().display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let runs = |conclusion: &str, at: &str| {
            std::fs::write(
                d.path().join("runs.json"),
                format!(r#"[{{"conclusion":"{conclusion}","updatedAt":"{at}","startedAt":"2026-12-07T05:00:00Z","url":"https://example.test/run/1","databaseId":1}}]"#),
            )
            .unwrap()
        };
        std::fs::write(
            d.path().join("artifacts.json"),
            // Two pages; evidence-1-1 is from an earlier attempt, evidence-1-2 from the latest.
            concat!(
                r#"{"artifacts":[{"name":"evidence-1-1","expired":false,"created_at":"2026-12-06T00:00:00Z"},{"name":"old","expired":true}]}"#,
                "\n",
                r#"{"artifacts":[{"name":"evidence-1-2","expired":false,"created_at":"2026-12-07T05:30:00Z"}]}"#,
            ),
        )
        .unwrap();
        let result = |v: &str| {
            std::fs::write(
                d.path().join("result.json"),
                format!(r#"{{"summary":{{"status":"{v}"}}}}"#),
            )
            .unwrap()
        };
        let rc = |artifact: Option<&str>, max_age: Option<&str>, ev: Option<&str>| {
            check(
                "r",
                Kind::Run {
                    repo: "o/r".into(),
                    workflow: "drift.yml".into(),
                    branch: Some("main".into()),
                    artifact: artifact.map(String::from),
                    max_age: max_age.map(String::from),
                    evidence: ev.map(|a| Evidence {
                        artifact: a.into(),
                        file: "result.json".into(),
                        field: "summary.status".into(),
                        pass: vec!["clean".into(), "ok".into()],
                        newest_holding: false,
                    }),
                    if_no_token: None,
                },
            )
        };
        let now = parse_rfc3339("2026-12-07T12:00:00Z").unwrap();
        let go = |c: Check| {
            // SAFETY of the env var: only this test sets PARSENTRY_GH.
            unsafe { std::env::set_var("PARSENTRY_GH", &gh) };
            run(&model(vec![c]), d.path(), &Results::default(), now).remove(0)
        };
        let day = Some("24h");
        runs("success", "2026-12-07T06:00:00Z");
        // An exact name and a prefix both find the artifact; an expired one does not count.
        for a in ["evidence-1-1", "evidence-"] {
            let o = go(rc(Some(a), day, None));
            assert_eq!(o.status, Status::Passed, "{}", o.detail);
            assert_eq!(o.evidence.as_deref(), Some("https://example.test/run/1"));
        }
        assert_eq!(go(rc(Some("other"), day, None)).status, Status::Failed);
        assert_eq!(go(rc(Some("old"), day, None)).status, Status::Failed);
        // Evidence: the field must hold a passing value, even when the run succeeded.
        result("clean");
        let o = go(rc(None, day, Some("evidence-")));
        assert_eq!(o.status, Status::Passed, "{}", o.detail);
        assert!(o.detail.contains("summary.status = clean"));
        let got = std::fs::read_to_string(d.path().join("downloaded")).unwrap();
        assert!(got.contains("-n evidence-1-2 "), "{got}");
        let o = go(rc(None, day, Some("evidence-1-1")));
        assert!(o.detail.contains("latest attempt holds no"), "{}", o.detail);
        result("drifted");
        let o = go(rc(None, day, Some("evidence-")));
        assert_eq!(o.status, Status::Failed);
        assert!(
            o.detail.contains("is drifted, not one of clean, ok"),
            "{}",
            o.detail
        );
        let o = go(rc(None, day, Some("missing-")));
        assert!(
            o.detail.contains("no unexpired evidence artifact"),
            "{}",
            o.detail
        );
        std::fs::write(d.path().join("result.json"), r#"{"other":1}"#).unwrap();
        assert!(
            go(rc(None, day, Some("evidence-")))
                .detail
                .contains("no field")
        );
        // Without max_age any age passes; with it a stale run fails.
        runs("success", "2025-01-01T00:00:00Z");
        assert_eq!(go(rc(None, None, None)).status, Status::Passed);
        assert!(
            go(rc(None, day, None))
                .detail
                .contains("older than max_age")
        );
        runs("failure", "2026-12-07T06:00:00Z");
        assert!(
            go(rc(None, None, None))
                .detail
                .contains("concluded failure")
        );
        std::fs::write(d.path().join("runs.json"), "[]").unwrap();
        assert!(go(rc(None, None, None)).detail.contains("no completed run"));
        unsafe { std::env::remove_var("PARSENTRY_GH") };
    }

    #[test]
    fn newest_holding_reads_the_newest_run_that_made_the_evidence() {
        let _gh = GH_STAND_IN.lock().unwrap_or_else(|e| e.into_inner());
        let d = tempfile::tempdir().unwrap();
        // The latest run (9) made no evidence; run 8 is of another workflow, run 7 of another
        // branch; run 6 holds the newest apply evidence of the workflow on main.
        let gh = d.path().join("gh");
        std::fs::write(
            &gh,
            format!(
                "#!/bin/sh\necho \"$*\" >> {0}/calls\ncase \"$1 $2\" in\n\
                 'run list') cat {0}/runs.json ;;\n\
                 'run download') for a; do dir=$a; done; echo \"$*\" > {0}/downloaded; cp {0}/apply-evidence.json \"$dir/\" ;;\n\
                 'api repos/o/r/actions/artifacts?per_page=100&page=1') cat {0}/artifacts.json ;;\n\
                 'api repos/o/r/actions/runs/8') echo '{{\"path\":\".github/workflows/other.yml\",\"workflow_id\":2,\"html_url\":\"https://example.test/run/8\"}}' ;;\n\
                 'api repos/o/r/actions/runs/6') echo '{{\"path\":\".github/workflows/terraform.yml\",\"workflow_id\":1,\"html_url\":\"https://example.test/run/6\"}}' ;;\n\
                 *) echo unexpected \"$*\" >&2; exit 1 ;;\nesac\n",
                d.path().display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let runs = |conclusion: &str| {
            std::fs::write(
                d.path().join("runs.json"),
                format!(r#"[{{"conclusion":"{conclusion}","updatedAt":"2026-12-07T06:00:00Z","startedAt":"2026-12-07T05:00:00Z","url":"https://example.test/run/9","databaseId":9}}]"#),
            )
            .unwrap()
        };
        std::fs::write(
            d.path().join("artifacts.json"),
            concat!(
                r#"{"artifacts":["#,
                // Listed by id, not by time: run 5's artifact comes first but is older than run 6's.
                r#"{"name":"apply-evidence-5","expired":false,"created_at":"2026-12-07T01:00:00Z","workflow_run":{"id":5,"head_branch":"main"}},"#,
                r#"{"name":"check-results-9","expired":false,"created_at":"2026-12-07T05:30:00Z","workflow_run":{"id":9,"head_branch":"main"}},"#,
                r#"{"name":"apply-evidence-8","expired":false,"created_at":"2026-12-07T05:20:00Z","workflow_run":{"id":8,"head_branch":"main"}},"#,
                r#"{"name":"apply-evidence-7","expired":false,"created_at":"2026-12-07T05:10:00Z","workflow_run":{"id":7,"head_branch":"topic"}},"#,
                r#"{"name":"apply-evidence-6","expired":false,"created_at":"2026-12-07T04:00:00Z","workflow_run":{"id":6,"head_branch":"main"}}"#,
                r#"]}"#
            ),
        )
        .unwrap();
        let evidence = |status: &str| {
            std::fs::write(
                d.path().join("apply-evidence.json"),
                format!(r#"{{"schema_version":2,"status":"{status}"}}"#),
            )
            .unwrap()
        };
        let c = check(
            "r",
            Kind::Run {
                repo: "o/r".into(),
                workflow: "terraform.yml".into(),
                branch: Some("main".into()),
                artifact: None,
                max_age: None,
                evidence: Some(Evidence {
                    artifact: "apply-evidence-".into(),
                    file: "apply-evidence.json".into(),
                    field: "status".into(),
                    pass: vec!["applied".into(), "nothing_to_apply".into()],
                    newest_holding: true,
                }),
                if_no_token: None,
            },
        );
        let now = parse_rfc3339("2026-12-07T12:00:00Z").unwrap();
        let go = || {
            // SAFETY of the env var: GH_STAND_IN serialises the tests that set PARSENTRY_GH.
            let _ = std::fs::remove_file(d.path().join("calls"));
            unsafe { std::env::set_var("PARSENTRY_GH", &gh) };
            let o = run(&model(vec![c.clone()]), d.path(), &Results::default(), now).remove(0);
            unsafe { std::env::remove_var("PARSENTRY_GH") };
            o
        };
        runs("success");
        evidence("applied");
        let o = go();
        assert_eq!(o.status, Status::Passed, "{}", o.detail);
        assert!(
            o.detail.contains("of https://example.test/run/6 = applied"),
            "{}",
            o.detail
        );
        assert_eq!(o.evidence.as_deref(), Some("https://example.test/run/6"));
        let got = std::fs::read_to_string(d.path().join("downloaded")).unwrap();
        assert!(
            got.starts_with("run download 6 ") && got.contains("-n apply-evidence-6 "),
            "{got}"
        );
        // Run 5 is never looked up: the newest holding run is enough.
        let calls = std::fs::read_to_string(d.path().join("calls")).unwrap();
        assert!(!calls.contains("runs/5"), "{calls}");
        evidence("stopped");
        let o = go();
        assert_eq!(o.status, Status::Failed);
        assert!(
            o.detail
                .contains("is stopped, not one of applied, nothing_to_apply"),
            "{}",
            o.detail
        );
        // The latest run must still have succeeded.
        evidence("applied");
        runs("failure");
        assert!(go().detail.contains("concluded failure"));
        // No run of the workflow holds it.
        runs("success");
        std::fs::write(d.path().join("artifacts.json"), r#"{"artifacts":[]}"#).unwrap();
        assert!(go().detail.contains("no run of terraform.yml holds"));
    }

    #[test]
    fn a_run_check_without_a_token_is_skipped_only_when_allowed() {
        let d = tempfile::tempdir().unwrap();
        let rc = |skip: bool| {
            check(
                "r",
                Kind::Run {
                    repo: "o/r".into(),
                    workflow: "drift.yml".into(),
                    branch: None,
                    artifact: None,
                    max_age: None,
                    evidence: None,
                    if_no_token: skip.then_some(IfNoToken::Skip),
                },
            )
        };
        let results = Results::default();
        let ctx = Ctx {
            base: d.path(),
            results: &results,
            now: 0,
            at: "2026-12-07T00:00:00Z",
            gh_token: false,
        };
        let o = run_all(&model(vec![rc(true)]), &ctx, &[], |_| {});
        assert_eq!(o[0].status, Status::NotRun);
        assert!(o[0].detail.contains("no GH_TOKEN"));
        // A result handed in by CI still decides the check.
        let r = Results {
            by_id: [("r".to_string(), ("pass".to_string(), "ci.json".to_string()))].into(),
            ..Default::default()
        };
        let ctx = Ctx { results: &r, ..ctx };
        assert_eq!(
            run_all(&model(vec![rc(true)]), &ctx, &[], |_| {})[0].status,
            Status::Passed
        );
    }
}
