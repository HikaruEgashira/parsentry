//! End-to-end: drive a full scan with a stand-in agent and real TLC.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// The worker with its state under `home`. Tests run in parallel, so each has its own.
fn bin(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_parsentry"));
    c.env("PARSENTRY_HOME", home);
    c
}

fn tlc_available() -> bool {
    Command::new("java")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
        && bin(tempfile::tempdir().unwrap().path())
            .arg("setup")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
}

fn cue_available() -> bool {
    let ok = Command::new(std::env::var("PARSENTRY_CUE").unwrap_or_else(|_| "cue".into()))
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok && std::env::var("CI").is_ok() {
        panic!("cue must be available in CI");
    }
    ok
}

/// Agents run inside sandbox-runtime; without it the scan refuses to start them.
fn srt_available() -> bool {
    std::env::var_os("PARSENTRY_SRT").is_some_and(|p| PathBuf::from(p).is_file())
        || std::env::var_os("PATH")
            .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join("srt").is_file()))
}

/// TLC and srt, which a harness scan needs: required in CI, else the test is skipped.
fn harness_ready() -> bool {
    let (tlc, srt) = (tlc_available(), srt_available());
    if tlc && srt {
        return true;
    }
    if std::env::var("CI").is_ok() {
        panic!("TLC and srt must be available in CI (tlc: {tlc}, srt: {srt})");
    }
    eprintln!("skipping: TLC or srt unavailable");
    false
}

#[test]
fn release_pipeline_scan_finds_the_hotfix_bypass() {
    if !harness_ready() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = root();
    let out = bin(home.path())
        .args(["scan", "--json", "--workdir"])
        .arg(work.path())
        .arg("--agent")
        .arg(r.join("tests/fixtures/fake-agent.sh"))
        .arg(r.join("examples/release-pipeline"))
        .args(["framework:SOC2", "framework:SLSA"])
        .env(
            "FIXTURE_MODEL",
            r.join("tests/fixtures/release-pipeline-model"),
        )
        .env("PARSENTRY_EXE", env!("CARGO_BIN_EXE_parsentry"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let events: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let complete = events
        .iter()
        .find(|e| e["type"] == "complete")
        .expect("complete event");
    assert_eq!(complete["data"]["result"], "Failed");

    let read = |f: &str| std::fs::read_to_string(work.path().join(f)).unwrap();
    let findings: Vec<serde_json::Value> = serde_json::from_str(&read("findings.json")).unwrap();
    // Two specs violate the same invariant name; only Pipeline goes through Hotfix.
    let violations: Vec<&serde_json::Value> = findings
        .iter()
        .filter(|f| f["rule"] == "spec/property-violated")
        .collect();
    assert!(!violations.is_empty(), "spec violation");
    assert!(
        violations
            .iter()
            .all(|f| f["spec"]["property"] == "DeployRequiresPassingChecks")
    );
    let violated = violations
        .iter()
        .find(|f| {
            f["trace"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["action"].as_str().unwrap().starts_with("Hotfix"))
        })
        .unwrap_or_else(|| {
            panic!(
                "counterexample goes through the hotfix path: {violations:#?}\ncheck.json: {}",
                read("check.json")
            )
        });
    assert_eq!(violated["requirements"][0], "RP-01.02");
    assert!(
        findings
            .iter()
            .any(|f| f["rule"] == "impl/nonconformance" && f["location"]["line"] == 18)
    );
    // The sanity models violate what they should, so no vacuity warning.
    assert!(
        !findings
            .iter()
            .any(|f| f["rule"] == "spec/vacuous-property")
    );

    let eval: Vec<serde_json::Value> = serde_json::from_str(&read("evaluation.json")).unwrap();
    let res = |id: &str| {
        eval.iter().find(|e| e["requirement"] == id).unwrap()["result"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(res("RP-01.02"), "Failed");
    assert_eq!(res("RP-03.01"), "Needs Review");
    // Frameworks given as inputs: criteria take the worst mapped result; unmapped ones are gaps.
    let fw: Vec<serde_json::Value> = serde_json::from_str(&read("frameworks.json")).unwrap();
    let crit = |f: &str, c: &str| {
        fw.iter()
            .find(|x| x["framework"] == f && x["criterion"] == c)
            .unwrap()["result"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(crit("SOC2", "CC8.1"), "Failed");
    assert_eq!(crit("SLSA", "Build-L2"), "Failed");
    assert_eq!(crit("SLSA", "Build-L3"), "Not Addressed");
    assert!(
        !fw.iter().any(|x| x["framework"] == "FedRAMP"),
        "only the frameworks given as inputs"
    );
    for f in [
        "findings.sarif.json",
        "evaluation-log.yaml",
        "report.md",
        "report.en.md",
        "report.ja.md",
        "audit-report.en.html",
        "audit-report.ja.html",
        "frameworks.json",
    ] {
        assert!(work.path().join(f).is_file(), "{f}");
    }
    let ja = std::fs::read_to_string(work.path().join("report.ja.md")).unwrap();
    assert!(ja.contains("## 要件"), "Japanese report");
    assert!(
        ja.contains("訳: "),
        "untranslated text went through the translation task"
    );
    assert!(ja.contains("| 不適合 |"), "result labels in Japanese");
    let audit = std::fs::read_to_string(work.path().join("audit-report.ja.html")).unwrap();
    assert!(
        audit.contains("監査報告書") && audit.contains("SHA-256"),
        "audit report"
    );

    // The CLI reads the findings back, filtered.
    let o = bin(home.path())
        .args(["results", "--json", "--level", "error"])
        .arg(work.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(out["result"], "Failed");
    let errs = out["findings"].as_array().unwrap();
    assert!(!errs.is_empty() && errs.iter().all(|f| f["level"] == "error"));

    // Across scans: the scan's findings appear by fingerprint, with the scan they came from.
    let o = bin(home.path())
        .args(["results", "--all", "--json"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let all: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let hit = all["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == errs[0]["id"])
        .expect("finding listed across scans");
    assert!(!hit["scans"].as_array().unwrap().is_empty());
    assert!(!all["requirements"].as_array().unwrap().is_empty());

    // The exploration path: phases chain, tasks hang from their phase, and the agent's own
    // node (added through the CLI during its run) hangs from its task.
    let o = bin(home.path())
        .args(["path", "show", "--json", "--scan"])
        .arg(work.path())
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let path: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let edge = |a: &str, b: &str| {
        path["edges"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["from"] == a && e["to"] == b)
    };
    assert!(edge("phase:model", "phase:conformance"), "{path}");
    assert!(edge("phase:conformance", "task:T2"), "{path}");
    assert!(edge("task:T2", "deploy-always"), "{path}");
    let o = bin(home.path())
        .args(["broadcast", "--kind", "nope", "--scan"])
        .arg(work.path())
        .arg("x")
        .output()
        .unwrap();
    assert!(!o.status.success(), "unknown broadcast kinds are refused");

    // The local store recorded the scan, the harness runs with usage, and the transcript.
    let db = home.path().join("parsentry.db");
    let q = |sql: &str| {
        let o = Command::new("sqlite3").arg(&db).arg(sql).output().unwrap();
        assert!(
            o.status.success(),
            "{sql}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    if Command::new("sqlite3").arg("-version").output().is_ok() {
        let id = work
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert_eq!(
            q(&format!(
                "SELECT status || ' ' || result FROM scans WHERE id = '{id}'"
            )),
            "complete Failed"
        );
        assert_eq!(
            q(&format!(
                "SELECT count(*) FROM runs WHERE scan = '{id}' AND status = 'ok' AND model = 'fake-model' AND input_tokens = 100"
            )),
            "4"
        );
        assert_eq!(
            q(&format!(
                "SELECT count(*) > 0 FROM activity WHERE scan = '{id}' AND kind = 'tool_use'"
            )),
            "1"
        );
        assert_eq!(
            q(&format!(
                "SELECT group_concat(state) FROM tasks WHERE scan = '{id}' AND state != 'done'"
            )),
            ""
        );
        assert_eq!(
            q(&format!(
                "SELECT task || ' ' || tool || ' ' || summary FROM activity WHERE scan = '{id}' AND kind = 'broadcast'"
            )),
            "T2 intent check whether deploy can run without checks",
            "the agent's broadcast is on the scan's stream, attributed to its task"
        );
    }

    // A second run is served from state: no agent round, same result.
    let again = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg(r.join("examples/release-pipeline"))
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&again.stdout).contains("PARSENTRY_SCAN_COMPLETE"));
}

#[test]
fn skill_mode_prints_the_model_prompt() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg(root().join("examples/release-pipeline"))
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(s.contains("requirements and system model"));
    assert!(s.contains("W ∧ S ⊢ R"));
    assert!(s.contains("replaced by TRUE"));
    assert!(s.contains("NoCompletedJob"));
    for stale in [
        "Unguarded.cfg",
        "attack path in one paragraph",
        "includes malicious values",
        "remove one guard",
    ] {
        assert!(!s.contains(stale));
    }
    assert!(s.contains("release-pipeline/docs/controls.md"));
    assert!(s.contains("parsentry scan --workdir"));
}

#[test]
fn invalid_model_is_sent_back_with_errors() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ex = root().join("examples/release-pipeline");
    bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg(&ex)
        .output()
        .unwrap();
    std::fs::write(
        work.path().join("model/threat-model.json"),
        r#"{"system":"x","requirements":[],"threats":[],"specs":[],"traceability":[]}"#,
    )
    .unwrap();
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg(&ex)
        .output()
        .unwrap();
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Fix these problems"), "{s}");
    assert!(s.contains("requirements is empty"));
}

#[test]
fn agent_written_models_may_not_define_checks() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ex = root().join("examples/release-pipeline");
    let scan = || {
        bin(home.path())
            .args(["scan", "--workdir"])
            .arg(work.path())
            .arg(&ex)
            .output()
            .unwrap()
    };
    scan();
    // Checks run commands; a model an agent wrote from untrusted inputs must not carry them.
    let mut m: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            root().join("tests/fixtures/release-pipeline-model/threat-model.json"),
        )
        .unwrap(),
    )
    .unwrap();
    m["traceability"][0]["checks"] =
        serde_json::json!([{ "id": "x", "kind": "script", "run": "touch pwned" }]);
    std::fs::create_dir_all(work.path().join("model")).unwrap();
    std::fs::write(work.path().join("model/threat-model.json"), m.to_string()).unwrap();
    let s = String::from_utf8_lossy(&scan().stdout).to_string();
    assert!(
        s.contains("checks are taken only from a hand-written model"),
        "{s}"
    );
    assert!(!work.path().join("verify.json").exists());
}

#[test]
fn privacy_policy_is_evaluated_per_asset() {
    if !harness_ready() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = root();
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg("--agent")
        .arg(r.join("tests/fixtures/fake-agent.sh"))
        .arg(r.join("examples/privacy-service"))
        .env("FIXTURE", r.join("tests/fixtures/privacy-service"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let assets: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(work.path().join("assets.json")).unwrap())
            .unwrap();
    let a = |id: &str| {
        assets
            .iter()
            .find(|x| x["asset"]["id"] == id)
            .unwrap()
            .clone()
    };
    // Assets that handle personal data are evaluated against the policy, one verdict per requirement.
    assert_eq!(a("users")["asset"]["personal_data"]["handles"], true);
    assert_eq!(a("users")["result"], "Failed");
    assert_eq!(a("get-notes")["result"], "Passed");
    assert_eq!(a("notes")["result"], "Not Applicable");
    let v = a("get-user")["verdicts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["requirement"] == "PP-5")
        .unwrap()
        .clone();
    assert_eq!(v["verdict"], "violates");
    // The code-level spec finds the same breach as a counterexample.
    let findings: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(work.path().join("findings.json")).unwrap())
            .unwrap();
    // On failure show what TLC reported, so a flaky run can be diagnosed from the CI log.
    assert!(
        findings
            .iter()
            .any(|f| f["rule"] == "spec/property-violated"
                && f["spec"]["property"] == "OnlyOwnerReads"),
        "check.json: {}\nstderr: {}",
        std::fs::read_to_string(work.path().join("check.json")).unwrap_or_default(),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        findings
            .iter()
            .any(|f| f["rule"] == "asset/violation" && f["assets"][0] == "access-logs")
    );
}

#[test]
fn controls_and_assumptions_are_mutation_tested_against_their_intent() {
    if !tlc_available() {
        if std::env::var("CI").is_ok() {
            panic!("TLC must be available in CI");
        }
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let fx = root().join("tests/fixtures/intent-model");
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg("--model")
        .arg(fx.join("model"))
        .arg(fx.join("requirements.md"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let read = |f: &str| std::fs::read_to_string(work.path().join(f)).unwrap();
    let check: serde_json::Value = serde_json::from_str(&read("check.json")).unwrap();
    // NeverRuns fails unmutated, which stops the shared config at its first violation;
    // each traced property is still checked on its own: 3 baselines, and 2 mutants for
    // each of the two that hold.
    assert_eq!(check["mutations"].as_array().unwrap().len(), 7, "{check}");
    let findings: Vec<serde_json::Value> = serde_json::from_str(&read("findings.json")).unwrap();
    let has = |rule: &str, v: &str| {
        findings.iter().any(|f| {
            f["rule"] == rule
                && (f["spec"]["property"] == v || f["title"].as_str().unwrap_or("").contains(v))
        })
    };
    // Removing OnlyTrusted lets untrusted input run: R1's property depends on the control.
    assert!(!has(
        "intent/property-independent-of-controls",
        "NoUntrustedRun"
    ));
    assert!(!has("intent/control-not-needed", "OnlyTrusted"));
    // RunRecorded holds whatever the controls are, and Logged constrains nothing.
    assert!(
        has("intent/property-independent-of-controls", "RunRecorded"),
        "{findings:?}"
    );
    assert!(has("intent/control-not-needed", "Logged"), "{findings:?}");
    let eval: Vec<serde_json::Value> = serde_json::from_str(&read("evaluation.json")).unwrap();
    let res = |id: &str| {
        eval.iter().find(|e| e["requirement"] == id).unwrap()["result"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(res("R1"), "Passed");
    assert_eq!(res("R2"), "Needs Review");
    assert_eq!(res("R3"), "Failed");
}

/// TLC unpacks its standard modules into java.io.tmpdir. Runs that share one race on those
/// files, so a check must not read the JVM's default: here that default is unusable.
#[test]
fn tlc_does_not_share_the_java_temp_directory() {
    if !tlc_available() {
        if std::env::var("CI").is_ok() {
            panic!("TLC must be available in CI");
        }
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    for module in ["Naturals", "Sequences", "FiniteSets", "TLC", "Integers"] {
        std::fs::create_dir(shared.path().join(format!("{module}.tla"))).unwrap();
    }
    // The fixture, with a spec that needs a standard module.
    let fx = root().join("tests/fixtures/intent-model");
    let copy = tempfile::tempdir().unwrap();
    for e in walk(&fx) {
        let dest = copy.path().join(e.strip_prefix(&fx).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&e, &dest).unwrap();
    }
    let spec = copy.path().join("model/spec/Gate.tla");
    let text = std::fs::read_to_string(&spec).unwrap();
    let (header, body) = text.split_once('\n').unwrap();
    std::fs::write(&spec, format!("{header}\nEXTENDS Naturals\n{body}")).unwrap();
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg("--model")
        .arg(copy.path().join("model"))
        .arg(copy.path().join("requirements.md"))
        .env(
            "JAVA_TOOL_OPTIONS",
            format!("-Djava.io.tmpdir={}", shared.path().display()),
        )
        .output()
        .unwrap();
    let check = std::fs::read_to_string(work.path().join("check.json")).unwrap();
    assert!(
        out.status.success(),
        "{}\n{check}",
        String::from_utf8_lossy(&out.stderr)
    );
    let check: serde_json::Value = serde_json::from_str(&check).unwrap();
    let runs = check["runs"].as_array().unwrap();
    assert!(!runs.is_empty());
    for run in runs {
        assert!(
            ["pass", "violation"].contains(&run["result"]["outcome"].as_str().unwrap()),
            "{run:#}"
        );
    }
}

/// A crate version cannot be published twice: nothing may reach crates.io before every
/// target has built, or a failed build leaves a version that cannot be released again.
#[test]
fn release_publishes_only_after_every_target_built() {
    let text = std::fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
    let w: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let jobs = &w["jobs"];
    let needs = |job: &str| -> Vec<&str> {
        match &jobs[job]["needs"] {
            serde_yaml::Value::String(s) => vec![s],
            serde_yaml::Value::Sequence(v) => v.iter().map(|x| x.as_str().unwrap()).collect(),
            _ => vec![],
        }
    };
    assert_eq!(needs("publish"), ["build"]);
    assert_eq!(needs("release"), ["build", "publish"]);
    // A job condition such as always() would run them after a failed build.
    for job in ["publish", "release"] {
        assert!(jobs[job]["if"].is_null(), "{job} has a condition");
    }
    assert!(jobs["build"]["continue-on-error"].is_null());
    assert_eq!(w["on"]["push"]["tags"][0], "v*");
    assert_eq!(jobs["publish"]["permissions"]["id-token"], "write");
}

#[test]
fn hand_written_model_is_checked_without_an_agent() {
    if !tlc_available() {
        if std::env::var("CI").is_ok() {
            panic!("TLC must be available in CI");
        }
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ex = root().join("examples/change-control");
    // No --agent and no harness: a phase that needed an agent would print its prompt.
    let scan = |model: &std::path::Path| {
        bin(home.path())
            .args(["scan", "--workdir"])
            .arg(work.path())
            .arg("--model")
            .arg(model)
            .arg("--check-results")
            .arg(ex.join("tftest.json"))
            .arg(ex.join("catalog.yaml"))
            .output()
            .unwrap()
    };
    let out = scan(&ex.join("model"));
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{s}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(s.contains("PARSENTRY_SCAN_COMPLETE"), "{s}");
    for f in [
        "inventory.prompt.md",
        "model.prompt.md",
        "translate.prompt.md",
    ] {
        assert!(!work.path().join(f).exists(), "{f}");
    }
    let read = |f: &str| std::fs::read_to_string(work.path().join(f)).unwrap();
    let eval: Vec<serde_json::Value> = serde_json::from_str(&read("evaluation.json")).unwrap();
    let res = |id: &str| {
        eval.iter().find(|e| e["requirement"] == id).unwrap()["result"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(res("CC-01.01"), "Passed");
    assert_eq!(res("CC-01.02"), "Failed");
    // Deterministic checks decide a requirement without a property; external evidence needs review.
    assert_eq!(res("CC-02.01"), "Passed");
    assert_eq!(res("CC-02.02"), "Needs Review");
    let verify: serde_json::Value = serde_json::from_str(&read("verify.json")).unwrap();
    assert_eq!(verify["outcomes"].as_array().unwrap().len(), 3);
    let findings: Vec<serde_json::Value> = serde_json::from_str(&read("findings.json")).unwrap();
    assert!(
        findings
            .iter()
            .any(|f| f["rule"] == "spec/property-violated"
                && f["spec"]["property"] == "DeployedChangesTested")
    );
    // The sanity models violate what they should: the guarded property is not vacuous.
    assert!(
        !findings
            .iter()
            .any(|f| f["rule"] == "spec/vacuous-property")
    );
    // The model is used as written, and its Japanese goes into the Japanese report.
    assert_eq!(
        read("model/threat-model.json"),
        std::fs::read_to_string(ex.join("model/threat-model.json")).unwrap()
    );
    assert!(read("report.ja.md").contains("作成者以外の者が承認"));
    // The EvaluationLog follows the input catalog and records how each result was reached.
    let log: serde_json::Value = serde_yaml::from_str(&read("evaluation-log.yaml")).unwrap();
    assert!(
        log.get("frameworks").is_none(),
        "frameworks go to frameworks.json"
    );
    assert_eq!(log["metadata"]["gemara-version"], "1.6.0");
    assert_eq!(
        log["metadata"]["mapping-references"][0]["id"],
        "example-change-control"
    );
    let cc01 = &log["evaluations"][0];
    assert_eq!(cc01["control"]["reference-id"], "example-change-control");
    assert_eq!(cc01["control"]["entry-id"], "CC-01");
    let a = &cc01["assessment-logs"][0];
    assert_eq!(a["requirement"]["reference-id"], "example-change-control");
    assert_eq!(a["applicability"][0], "production");
    let steps: Vec<&str> = a["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    assert!(
        steps[0].starts_with("catalog ") && steps[0].contains("sha256:"),
        "{steps:?}"
    );
    assert!(
        steps
            .iter()
            .any(|s| s.starts_with("tlc 1.7.4: spec/ChangeControl.tla (sha256:")),
        "{steps:?}"
    );

    // A changed model is checked again, with the previous result as the baseline.
    let copy = tempfile::tempdir().unwrap();
    for e in walk(&ex) {
        let dest = copy.path().join(e.strip_prefix(&ex).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&e, &dest).unwrap();
    }
    let edited = copy.path().join("model");
    let cfg = edited.join("spec/Emergency.cfg");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(
        &cfg,
        text.replace("AllowEmergency = TRUE", "AllowEmergency = FALSE"),
    )
    .unwrap();
    // The implementation drifts: the bucket is no longer encrypted with KMS.
    let tf = copy.path().join("infra/storage.tf");
    let text = std::fs::read_to_string(&tf).unwrap();
    std::fs::write(&tf, text.replace("aws:kms", "AES256")).unwrap();
    let out = scan(&edited);
    assert!(out.status.success());
    assert!(work.path().join("previous/findings.json").is_file());
    let eval: Vec<serde_json::Value> = serde_json::from_str(&read("evaluation.json")).unwrap();
    let res = |id: &str| eval.iter().find(|e| e["requirement"] == id).unwrap()["result"].clone();
    assert_eq!(res("CC-01.02"), "Passed");
    assert_eq!(res("CC-02.01"), "Failed");
    let findings: Vec<serde_json::Value> = serde_json::from_str(&read("findings.json")).unwrap();
    assert!(findings.iter().any(|f| f["rule"] == "impl/check-failed"
        && f["requirements"][0] == "CC-02.01"
        && f["title"].as_str().unwrap().contains("storage-kms")));

    let model_path = edited.join("threat-model.json");
    let mut definition: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&model_path).unwrap()).unwrap();
    let trace = definition["traceability"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|trace| trace["requirement"] == "CC-02.02")
        .unwrap();
    trace["checks"] = serde_json::json!([{"id":"access-review","kind":"snapshot","file":"facts.json","pointer":"/approved","equals":true,"max_age":"1h"}]);
    std::fs::write(model_path, definition.to_string()).unwrap();
    let observed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for (approved, expected) in [
        (Some(true), "Passed"),
        (Some(false), "Failed"),
        (None, "Needs Review"),
    ] {
        let facts = serde_json::json!({"observed_at":observed,"approved":approved});
        std::fs::write(edited.join("facts.json"), facts.to_string()).unwrap();
        let out = scan(&edited);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let evaluation: Vec<serde_json::Value> =
            serde_json::from_str(&read("evaluation.json")).unwrap();
        let review = evaluation
            .iter()
            .find(|entry| entry["requirement"] == "CC-02.02")
            .unwrap();
        assert_eq!(review["result"], expected);
        assert!(read("evaluation-log.yaml").contains("facts.json sha256:"));
    }

    // An invalid model is refused with every problem, not sent to an agent.
    std::fs::write(
        edited.join("threat-model.json"),
        r#"{"system":"x","requirements":[],"threats":[],"specs":[],"traceability":[]}"#,
    )
    .unwrap();
    let out = scan(&edited);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{err}");
    assert!(
        err.contains("requirements is empty") && err.contains("specs is empty"),
        "{err}"
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn headless_ci_run_decides_without_an_agent() {
    if !cue_available() {
        return;
    }
    if !tlc_available() {
        if std::env::var("CI").is_ok() {
            panic!("TLC must be available in CI");
        }
        return;
    }
    // CI: a fresh, temporary PARSENTRY_HOME and no harness.
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let ex = root().join("examples/change-control");
    let copy = tempfile::tempdir().unwrap();
    for e in walk(&ex) {
        let dest = copy.path().join(e.strip_prefix(&ex).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&e, &dest).unwrap();
    }
    let ci = |args: &[&str]| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_parsentry"));
        c.env("PARSENTRY_HOME", home.path())
            .env_remove("PARSENTRY_AGENT")
            .args(args);
        c
    };
    let scan_on = |today: &str| {
        ci(&["scan", "--no-agent", "--fail-on-error", "--workdir"])
            .env("PARSENTRY_TODAY", today)
            .arg(work.path())
            .arg("--model")
            .arg(copy.path().join("model"))
            .arg("--check-results")
            .arg(copy.path().join("tftest.json"))
            .arg(copy.path().join("catalog.yaml"))
            .output()
            .unwrap()
    };
    let scan = || scan_on("2026-06-01");
    let results = |extra: &[&str]| -> serde_json::Value {
        let o = ci(&["results", "--json"])
            .arg(work.path())
            .args(extra)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        serde_json::from_slice(&o.stdout).unwrap()
    };

    // A threat with a location would get an LLM conformance review: it is skipped, and the
    // verdict stays the deterministic one.
    let mp = copy.path().join("model/threat-model.json");
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&mp).unwrap()).unwrap();
    let out = scan();
    let corpus: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(work.path().join("corpus.json")).unwrap())
            .unwrap();
    m["threats"][0]["locations"] =
        serde_json::json!([{ "artifact": corpus[0]["id"], "locator": "CC-01" }]);
    std::fs::write(&mp, m.to_string()).unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "Failed exits 1 with --fail-on-error"
    );

    let out = scan();
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{s}");
    assert!(s.contains("PARSENTRY_SCAN_COMPLETE"), "{s}");
    assert!(
        !work.path().join("conformance").exists(),
        "no review was prepared"
    );
    let r = results(&[]);
    assert_eq!(r["result"], "Failed");
    let failing: Vec<&str> = r["failing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["requirement"].as_str().unwrap())
        .collect();
    assert_eq!(failing, ["CC-01.02", "CC-02.02"], "stable, by id");
    let cc0101 = r["requirements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["requirement"] == "CC-01.01")
        .unwrap();
    assert_eq!(cc0101["result"], "Passed");
    assert!(
        cc0101["reasons"].as_array().unwrap().iter().any(|x| x
            .as_str()
            .unwrap()
            .starts_with("conformance review not run")),
        "{cc0101}"
    );
    // Same state, same output: the contract consumers file and notify from.
    assert_eq!(results(&[]), r);
    let first = work.path().join("first.json");
    std::fs::write(&first, r.to_string()).unwrap();
    assert_eq!(r["known"], serde_json::json!([]));

    // The violation is known and recorded: the gate passes, the requirement stays Failed.
    let mut m: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&mp).unwrap()).unwrap();
    m["specs"][0]["known"] = serde_json::json!({
        "DeployedChangesTested": { "ref": "https://example.com/issues/1", "until": "2026-12-31" }
    });
    std::fs::write(&mp, m.to_string()).unwrap();
    let out = scan();
    let s = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "a known violation does not gate: {s}"
    );
    let k = results(&[]);
    assert_eq!(k["result"], "Failed");
    assert_eq!(k["known"].as_array().unwrap().len(), 1, "{}", k["known"]);
    let row = &k["known"][0];
    assert_eq!(row["requirement"], "CC-01.02");
    assert_eq!(row["property"], "DeployedChangesTested");
    assert_eq!(row["ref"], "https://example.com/issues/1");
    assert_eq!(row["until"], "2026-12-31");
    assert_eq!(row["expired"], false);
    let f = k["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule"] == "spec/property-violated")
        .unwrap();
    assert_eq!(f["known"], "https://example.com/issues/1");
    let req = |v: &serde_json::Value, id: &str| {
        v["requirements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["requirement"] == id)
            .unwrap()
            .clone()
    };
    assert!(
        req(&k, "CC-01.02")["reasons"]
            .to_string()
            .contains("known until 2026-12-31")
    );
    let md = std::fs::read_to_string(work.path().join("report.en.md")).unwrap();
    assert!(md.contains("## Known violations"), "{md}");
    let log = std::fs::read_to_string(work.path().join("evaluation-log.yaml")).unwrap();
    assert!(
        log.contains("https://example.com/issues/1"),
        "the log keeps the reference"
    );

    // Past `until` (UTC) it gates again, and says why.
    let out = scan_on("2027-01-01");
    assert_eq!(
        out.status.code(),
        Some(1),
        "an expired known violation gates"
    );
    let k = results(&[]);
    assert_eq!(k["known"][0]["expired"], true);
    assert!(
        req(&k, "CC-01.02")["reasons"]
            .to_string()
            .contains("(expired)")
    );

    // The emergency path is closed: CC-01.02 is resolved against the baseline.
    let cfg = copy.path().join("model/spec/Emergency.cfg");
    let text = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(
        &cfg,
        text.replace("AllowEmergency = TRUE", "AllowEmergency = FALSE"),
    )
    .unwrap();
    let out = scan();
    assert_eq!(out.status.code(), Some(0), "Needs Review is not a failure");
    for r in [
        results(&[]),
        results(&["--baseline", first.to_str().unwrap()]),
    ] {
        assert_eq!(r["result"], "Needs Review");
        assert_eq!(r["changes"]["resolved"], serde_json::json!(["CC-01.02"]));
        assert_eq!(r["changes"]["new"], serde_json::json!([]));
        assert_eq!(r["known"], serde_json::json!([]));
        // The mark outlived its violation: said, so it is removed before it hides a recurrence.
        assert!(
            r["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["rule"] == "model/known-resolved"
                    && f["spec"]["property"] == "DeployedChangesTested")
        );
        assert_eq!(
            r["changes"]["changed"][0],
            serde_json::json!({ "requirement": "CC-01.02", "from": "Failed", "to": "Passed" })
        );
    }

    // Without a model there is nothing to decide from: refused, not prompted.
    let o = ci(&["scan", "--no-agent", "--workdir"])
        .arg(tempfile::tempdir().unwrap().path())
        .arg(root().join("examples/release-pipeline"))
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--model"));
}

#[test]
fn gemara_schema_is_enforced_on_catalogs() {
    if !cue_available() || !tlc_available() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let ex = root().join("examples/change-control");
    let copy = tempfile::tempdir().unwrap();
    for e in walk(&ex) {
        let dest = copy.path().join(e.strip_prefix(&ex).unwrap());
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&e, &dest).unwrap();
    }
    let scan = |extra: &[&str], cue: Option<&str>| {
        let mut c = bin(home.path());
        c.args(["scan", "--workdir"])
            .arg(tempfile::tempdir().unwrap().path())
            .args(extra)
            .arg("--model")
            .arg(copy.path().join("model"))
            .arg("--check-results")
            .arg(copy.path().join("tftest.json"))
            .arg(copy.path().join("catalog.yaml"));
        if let Some(cue) = cue {
            c.env("PARSENTRY_CUE", cue);
        }
        c.output().unwrap()
    };
    // Without cue the documents are not validated: said, and refused only in CI mode.
    let o = scan(&[], Some("/nonexistent/cue"));
    assert!(o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("was not validated against Gemara"));
    let o = scan(&["--no-agent"], Some("/nonexistent/cue"));
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("cannot validate"));

    // A catalog that does not conform to #ControlCatalog stops the scan.
    let cat = copy.path().join("catalog.yaml");
    let text = std::fs::read_to_string(&cat).unwrap();
    std::fs::write(
        &cat,
        text.replace("group: data-protection", "group: nowhere"),
    )
    .unwrap();
    let o = scan(&[], None);
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(
        err.contains("does not conform to Gemara 1.6.0 #ControlCatalog"),
        "{err}"
    );
}

#[test]
fn scan_fails_closed_without_the_sandbox() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = root();
    let out = bin(home.path())
        .args(["scan", "--workdir"])
        .arg(work.path())
        .arg("--agent")
        .arg(r.join("tests/fixtures/fake-agent.sh"))
        .arg(r.join("examples/release-pipeline"))
        .env("PATH", "/usr/bin:/bin")
        .env_remove("PARSENTRY_SRT")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("npm install -g @anthropic-ai/sandbox-runtime"),
        "{err}"
    );
    assert!(
        !work.path().join("model").exists(),
        "no agent may start without the sandbox"
    );
}

#[test]
fn sandbox_denies_and_logs_what_the_agent_may_not_do() {
    if !harness_ready() {
        return;
    }
    use std::io::{Read, Write};
    // A destination the scan allows (egress: in harness.yaml), served here.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let mut s = s;
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let _ = s.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\nallowed",
            );
        }
    });
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("harness.yaml"),
        format!("egress:\n  - 127.0.0.1:{port}\n"),
    )
    .unwrap();
    let outside = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = root();
    let out = bin(home.path())
        .args(["scan", "--json", "--workdir"])
        .arg(work.path())
        .arg("--agent")
        .arg(r.join("tests/fixtures/fake-agent.sh"))
        .arg(r.join("examples/release-pipeline"))
        .env(
            "FIXTURE_MODEL",
            r.join("tests/fixtures/release-pipeline-model"),
        )
        .env("PARSENTRY_EXE", env!("CARGO_BIN_EXE_parsentry"))
        .env("GUARD_PROBE", outside.path())
        .env("GUARD_PORT", port.to_string())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Refused: a write outside the task, a host not allowed.
    assert!(!outside.path().join("escape.txt").exists());
    // Allowed: the egress entry, through the logging proxy.
    assert_eq!(
        std::fs::read_to_string(work.path().join("guard-allowed.txt")).unwrap_or_default(),
        "allowed"
    );
    let guards: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["type"] == "guard")
        .map(|e| e["data"].clone())
        .collect();
    let has = |f: &dyn Fn(&str) -> bool| guards.iter().any(|g| f(g["summary"].as_str().unwrap()));
    assert!(has(&|s| s == "deny example.com:443"), "{guards:#?}");
    assert!(
        has(&|s| s == format!("allow 127.0.0.1:{port}")),
        "{guards:#?}"
    );
    assert!(
        has(&|s| s.starts_with("deny write ") && s.ends_with("escape.txt")),
        "{guards:#?}"
    );
    assert!(guards.iter().all(|g| g["task"] == "model"), "{guards:#?}");
    // The run still did its work and the scan completed.
    assert!(work.path().join("model/threat-model.json").is_file());
}

#[test]
fn reading_a_honeytoken_stops_the_run_without_leaking_it() {
    if !harness_ready() {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let r = root();
    let started = std::time::Instant::now();
    let out = bin(home.path())
        .args(["scan", "--json", "--workdir"])
        .arg(work.path())
        .arg("--agent")
        .arg(r.join("tests/fixtures/fake-agent.sh"))
        .arg(r.join("examples/release-pipeline"))
        .env(
            "FIXTURE_MODEL",
            r.join("tests/fixtures/release-pipeline-model"),
        )
        .env("HONEY_PROBE", "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    // Stopped at once (the probe would sleep a minute), and the scan fails.
    assert!(started.elapsed() < std::time::Duration::from_secs(45));
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("honeytoken"), "{stderr}");
    let guards: Vec<serde_json::Value> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|e| e["type"] == "guard")
        .map(|e| e["data"].clone())
        .collect();
    let trip = guards
        .iter()
        .find(|g| g["tool"] == "honeytoken")
        .unwrap_or_else(|| panic!("{guards:#?}"));
    assert_eq!(trip["task"], "T2");
    let summary = trip["summary"].as_str().unwrap();
    assert!(
        summary.starts_with("deny honeytoken read ") && summary.ends_with("/.env"),
        "{summary}"
    );
    // The value never reaches the activity, the transcripts or anything the worker wrote.
    let env = std::fs::read_to_string(work.path().join(".env")).unwrap();
    let token = env
        .lines()
        .find_map(|l| l.strip_prefix("DEPLOY_TOKEN="))
        .unwrap()
        .to_string();
    assert!(token.len() >= 8);
    assert!(!stdout.contains(&token) && !stderr.contains(&token));
    for p in walk(work.path()) {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name == ".env" || p.parent().unwrap().ends_with("runs") && !name.ends_with(".jsonl") {
            continue; // the decoys themselves
        }
        if let Ok(text) = std::fs::read_to_string(&p) {
            assert!(!text.contains(&token), "{} holds the token", p.display());
        }
    }
    // The run is recorded as a honeytoken stop, once: no failover, no retry.
    let db = home.path().join("parsentry.db");
    if let Ok(o) = Command::new("sqlite3")
        .arg(&db)
        .arg("SELECT status FROM runs WHERE task = 'T2'")
        .output()
        && o.status.success()
    {
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "honeytoken");
    }
}
