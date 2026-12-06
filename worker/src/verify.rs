//! Deterministic checks: evidence for a requirement that needs no LLM and no model.
//!
//! A hand-written model (`--model`) can attach checks to a requirement's traceability:
//!
//! * `script`   — a shell command; exit 0 passes.
//! * `tftest`   — `<root>/tests/<file>#<run>`, a `terraform test` run. Results come from
//!   `--check-results` (the `terraform test -json` output of CI), else `terraform test` runs here.
//! * `run`      — the latest completed GitHub Actions run of a workflow (through `gh`), which must
//!   have succeeded within `max_age`, optionally with an unexpired artifact.
//! * `external` — evidence kept elsewhere; the requirement needs review.
//!
//! Anything short of a pass — a failure, a stale or missing run, missing evidence, a tool that
//! cannot run — fails the check. Parsentry holds no credentials: commands inherit the environment.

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
        /// An artifact the run must still hold (the evidence).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artifact: Option<String>,
        /// The run must have finished within this long, e.g. `24h`, `7d`.
        max_age: String,
    },
    External,
}

impl Kind {
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Script { .. } => "script",
            Kind::Tftest { .. } => "tftest",
            Kind::Run { .. } => "run",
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
    let mut seen = std::collections::BTreeSet::new();
    for t in &model.traceability {
        for c in &t.checks {
            let at = format!("traceability {} check {}", t.requirement, c.id);
            if c.id.trim().is_empty() {
                e.push(format!("traceability {}: a check has no id", t.requirement));
            } else if !seen.insert(c.id.as_str()) {
                e.push(format!("duplicate check id {}", c.id));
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
                    ..
                } => {
                    if repo.split('/').count() != 2 || repo.starts_with('-') {
                        e.push(format!("{at}: repo must be owner/repo"));
                    }
                    if workflow.trim().is_empty() || workflow.starts_with('-') {
                        e.push(format!("{at}: run needs workflow"));
                    }
                    if parse_duration(max_age).is_none() {
                        e.push(format!(
                            "{at}: max_age {max_age} is not a duration like 24h or 7d"
                        ));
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
    Some(Duration::from_secs(n * secs))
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
}

/// Run every check of the model.
pub fn run_all(model: &ThreatModel, ctx: &Ctx, mut each: impl FnMut(&Outcome)) -> Vec<Outcome> {
    let mut out = Vec::new();
    for t in &model.traceability {
        for c in &t.checks {
            let (status, detail, evidence) = run_one(c, ctx);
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

fn run_one(c: &Check, ctx: &Ctx) -> (Status, String, Option<String>) {
    if !matches!(c.kind, Kind::External)
        && let Some((s, src)) = ctx.results.by_id.get(&c.id)
    {
        return (
            verdict(s),
            format!("{s} (reported in {src})"),
            Some(src.clone()),
        );
    }
    match &c.kind {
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
            repo,
            workflow,
            branch,
            artifact,
            max_age,
        } => gh_run(
            repo,
            workflow,
            branch.as_deref(),
            artifact.as_deref(),
            max_age,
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
    max_age: &str,
    ctx: &Ctx,
) -> (Status, String, Option<String>) {
    let fail = |d: String, ev: Option<String>| (Status::Failed, d, ev);
    let mut cmd = gh();
    cmd.args(["run", "list", "-R", repo, "--workflow", workflow])
        .args(["--status", "completed", "--limit", "1"])
        .args(["--json", "conclusion,updatedAt,url,databaseId"]);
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
    let limit = parse_duration(max_age).unwrap_or_default().as_secs() as i64;
    let age = ctx.now - t;
    if age > limit {
        return fail(
            format!(
                "the latest successful run is {}h old, older than max_age {max_age}",
                age / 3600
            ),
            url,
        );
    }
    if let Some(name) = artifact {
        let id = r["databaseId"].as_i64().unwrap_or(0);
        let mut cmd = gh();
        cmd.args(["api", &format!("repos/{repo}/actions/runs/{id}/artifacts")]);
        let arts: serde_json::Value = match run_with_timeout(cmd, Duration::from_secs(60)) {
            Ok((Some(0), out)) => serde_json::from_str(out.trim()).unwrap_or_default(),
            Ok((_, out)) => return fail(tail(&out, "gh api artifacts failed"), url),
            Err(e) => return fail(format!("gh could not run: {e:#}"), url),
        };
        let ok = arts["artifacts"].as_array().is_some_and(|a| {
            a.iter()
                .any(|x| x["name"] == name && x["expired"] != serde_json::Value::Bool(true))
        });
        if !ok {
            return fail(format!("the run holds no unexpired artifact {name}"), url);
        }
    }
    (
        Status::Passed,
        format!("the latest run succeeded {}h ago", age.max(0) / 3600),
        url,
    )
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
            },
            |_| {},
        )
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
                    max_age: "soon".into(),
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

    #[test]
    fn runs_must_be_fresh_successful_and_hold_evidence() {
        let d = tempfile::tempdir().unwrap();
        // A stand-in for gh: the run list and the artifacts come from files.
        let gh = d.path().join("gh");
        std::fs::write(
            &gh,
            format!(
                "#!/bin/sh\ncase \"$1\" in run) cat {0}/runs.json ;; api) cat {0}/artifacts.json ;; esac\n",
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
                format!(r#"[{{"conclusion":"{conclusion}","updatedAt":"{at}","url":"https://example.test/run/1","databaseId":1}}]"#),
            )
            .unwrap()
        };
        std::fs::write(
            d.path().join("artifacts.json"),
            r#"{"artifacts":[{"name":"evidence","expired":false}]}"#,
        )
        .unwrap();
        let rc = |artifact: Option<&str>| {
            check(
                "r",
                Kind::Run {
                    repo: "o/r".into(),
                    workflow: "w.yml".into(),
                    branch: Some("main".into()),
                    artifact: artifact.map(String::from),
                    max_age: "24h".into(),
                },
            )
        };
        let now = parse_rfc3339("2026-12-07T12:00:00Z").unwrap();
        let go = |c: Check| {
            // SAFETY of the env var: only this test sets PARSENTRY_GH.
            unsafe { std::env::set_var("PARSENTRY_GH", &gh) };
            run(&model(vec![c]), d.path(), &Results::default(), now).remove(0)
        };
        runs("success", "2026-12-07T06:00:00Z");
        let o = go(rc(Some("evidence")));
        assert_eq!(o.status, Status::Passed, "{}", o.detail);
        assert_eq!(o.evidence.as_deref(), Some("https://example.test/run/1"));
        assert_eq!(go(rc(Some("other"))).status, Status::Failed);
        runs("success", "2026-12-05T06:00:00Z");
        assert!(go(rc(None)).detail.contains("older than max_age"));
        runs("failure", "2026-12-07T06:00:00Z");
        assert!(go(rc(None)).detail.contains("concluded failure"));
        std::fs::write(d.path().join("runs.json"), "[]").unwrap();
        assert!(go(rc(None)).detail.contains("no completed run"));
        unsafe { std::env::remove_var("PARSENTRY_GH") };
    }
}
