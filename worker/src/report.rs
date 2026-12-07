//! Report outputs: SARIF 2.1.0 for code-scanning tools, a Gemara v1.6.0
//! EvaluationLog for governance tooling, and a Markdown report for people.

use crate::findings::{Finding, RequirementResult};
use crate::model::ThreatModel;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn sarif(findings: &[Finding], version: &str) -> Value {
    let mut rules: BTreeMap<&str, Value> = BTreeMap::new();
    for f in findings {
        rules.entry(f.rule.as_str()).or_insert_with(|| {
            json!({
                "id": f.rule,
                "shortDescription": { "text": rule_description(&f.rule) },
                "properties": { "tags": ["security", f.rule.split('/').next().unwrap_or("spec")] }
            })
        });
    }
    let results: Vec<Value> = findings
        .iter()
        .map(|f| {
            let mut r = json!({
                "ruleId": f.rule,
                "level": f.level,
                "message": { "text": format!("{}\n\n{}", f.title, f.message) },
                "partialFingerprints": { "parsentry/v4": f.id },
                "properties": {
                    "requirements": f.requirements,
                    "threats": f.threats,
                    // Always an array: code-scanning schemas reject a bare string.
                    "cwe": f.cwe,
                }
            });
            let loc = f
                .location
                .as_ref()
                .map(|l| (artifact_uri(&l.artifact), l.line))
                .or_else(|| f.spec.as_ref().map(|s| (s.module.clone(), None)));
            if let Some((uri, line)) = loc {
                let mut region = json!({});
                if let Some(l) = line {
                    region = json!({ "startLine": l.max(1) });
                }
                r["locations"] = json!([{ "physicalLocation": { "artifactLocation": { "uri": uri }, "region": region } }]);
            }
            if !f.trace.is_empty() {
                r["codeFlows"] = json!([{
                    "threadFlows": [{
                        "locations": f.trace.iter().map(|s| json!({
                            "location": { "message": { "text": format!("{}: {}", s.index, s.action) } },
                            "state": s.vars.iter().map(|(k, v)| (k.clone(), json!({ "text": v }))).collect::<serde_json::Map<_, _>>()
                        })).collect::<Vec<_>>()
                    }]
                }]);
            }
            r
        })
        .collect();
    json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": {
                "name": "parsentry",
                "version": version,
                "informationUri": "https://github.com/HikaruEgashira/parsentry",
                "rules": rules.into_values().collect::<Vec<_>>()
            }},
            "results": results
        }]
    })
}

/// Artifact ids are `<input-label>/<path>`; SARIF wants the repository path.
fn artifact_uri(id: &str) -> String {
    id.split_once('/')
        .map(|(_, p)| p.to_string())
        .unwrap_or_else(|| id.to_string())
}

fn rule_description(rule: &str) -> &'static str {
    use crate::findings::rules::*;
    match rule {
        VIOLATED => {
            "The design admits a behaviour that violates a property a requirement relies on"
        }
        VACUOUS => "A sanity model found no violation, so the guarded property may hold vacuously",
        UNEXPECTED_VIOLATION => "A sanity model violated a different property than expected",
        SPEC_ERROR => "The formal specification could not be model-checked",
        UNCHECKED => "A traced property is not checked by any passing model",
        UNTRACED => "A requirement has no behavioural property",
        UNMITIGATED => "A high-severity threat has no property in the specification",
        CONFORMANCE => "The implementation does not meet an assumption of the specification",
        _ => "Parsentry finding",
    }
}

/// What the EvaluationLog records besides the results, so an auditor can reproduce each step.
pub struct LogCtx<'a> {
    pub runs: &'a [crate::findings::ModelRun],
    pub checks: &'a [crate::verify::Outcome],
    /// threat id → (conformance verdict, harness model id).
    pub reviews: &'a BTreeMap<String, (String, Option<String>)>,
    /// Input ControlCatalogs: their ids become mapping references.
    pub catalogs: &'a [crate::gemara::Catalog],
    /// Model-directory path (`threat-model.json`, `spec/X.tla`) → sha256.
    pub model_files: &'a BTreeMap<String, String>,
    /// Artifact id → sha256 of the inputs.
    pub inputs: &'a BTreeMap<String, String>,
    /// The accepted model's key.
    pub model_key: &'a str,
    /// Files a check cited as evidence → sha256.
    pub evidence: &'a BTreeMap<String, String>,
}

/// The mapping reference for requirements no input catalog defines: the threat model itself.
pub const MODEL_REFERENCE: &str = "parsentry-model";

/// Gemara v1.6.0 EvaluationLog: one evaluation per control, one assessment log per requirement.
/// A requirement from an input ControlCatalog points to that catalog (`reference-id`), its
/// control and applicability; any other points to the threat model, its control being the
/// requirement id up to its last `.`. Each step names what ran and the digests it ran on.
pub fn evaluation_log(
    model: &ThreatModel,
    results: &[RequirementResult],
    ctx: &LogCtx,
    version: &str,
    now: &str,
) -> Value {
    let place = |req: &str| -> (String, String, Vec<String>) {
        for c in ctx.catalogs {
            if let Some((control, app)) = c.requirements.get(req) {
                let app = if app.is_empty() {
                    vec!["default".to_string()]
                } else {
                    app.clone()
                };
                return (c.id.clone(), control.clone(), app);
            }
        }
        let control = req
            .rsplit_once('.')
            .map(|(c, _)| c.to_string())
            .unwrap_or_else(|| req.to_string());
        (MODEL_REFERENCE.into(), control, vec!["default".into()])
    };
    // (reference, control) → requirements with their applicability.
    type Group<'r> = Vec<(&'r RequirementResult, Vec<String>)>;
    let mut by_control: BTreeMap<(String, String), Group> = BTreeMap::new();
    for r in results {
        let (reference, control, app) = place(&r.requirement);
        by_control
            .entry((reference, control))
            .or_default()
            .push((r, app));
    }
    let evaluations: Vec<Value> = by_control
        .into_iter()
        .map(|((reference, control), reqs)| {
            json!({
                "name": control,
                "control": { "reference-id": reference, "entry-id": control },
                "result": worst(reqs.iter().map(|(r, _)| r.result.as_str())),
                "message": format!("{} requirement(s) evaluated", reqs.len()),
                "assessment-logs": reqs.iter().map(|(r, app)| {
                    let steps = steps(model, &r.requirement, ctx);
                    let mut log = json!({
                        "requirement": { "reference-id": reference, "entry-id": r.requirement },
                        "description": r.text,
                        "result": r.result,
                        "message": r.reasons.join("; "),
                        "applicability": app,
                        "steps": steps,
                    });
                    // Gemara: an assessment that executed records when.
                    if !matches!(r.result.as_str(), "Not Run" | "Unknown" | "Not Applicable") {
                        log["steps-executed"] = json!(log["steps"].as_array().map_or(0, |s| s.len()));
                        log["start"] = json!(now);
                        log["end"] = json!(now);
                    }
                    log
                }).collect::<Vec<_>>()
            })
        })
        .collect();
    let mut refs: Vec<Value> = ctx
        .catalogs
        .iter()
        .map(|c| json!({ "id": c.id, "title": if c.title.is_empty() { c.id.clone() } else { c.title.clone() }, "version": c.version }))
        .collect();
    if results
        .iter()
        .any(|r| place(&r.requirement).0 == MODEL_REFERENCE)
    {
        refs.push(json!({
            "id": MODEL_REFERENCE,
            "title": format!("Threat model of {}", model.system),
            "version": ctx.model_key.get(..12).unwrap_or(ctx.model_key),
            "description": "The threat model parsentry evaluated (model/threat-model.json)",
        }));
    }
    let target = crate::scan::sanitize(&model.system.to_lowercase().replace(' ', "-"));
    json!({
        "metadata": {
            "id": format!("parsentry-{}", crate::input::sha256(model.system.as_bytes())[..8].to_string()),
            "type": "EvaluationLog",
            "gemara-version": crate::gemara::VERSION,
            "description": format!("Spec-driven evaluation of {}", model.system),
            "author": { "id": "parsentry", "name": "parsentry", "type": "Software", "version": version },
            "date": now,
            "mapping-references": refs,
        },
        "target": {
            "id": if target.is_empty() { "system".to_string() } else { target },
            "name": if model.system.is_empty() { "system".to_string() } else { model.system.clone() },
            "type": "Software",
        },
        "result": worst(results.iter().map(|r| r.result.as_str())),
        "evaluations": evaluations,
    })
}

/// What was done for one requirement, one line per step, with the digests to reproduce it.
fn steps(model: &ThreatModel, req: &str, ctx: &LogCtx) -> Vec<String> {
    let digest = |p: &str| {
        ctx.model_files
            .get(p)
            .map(|d| format!(" (sha256:{d})"))
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    if let Some(c) = ctx
        .catalogs
        .iter()
        .find(|c| c.requirements.contains_key(req) && !c.sha256.is_empty())
    {
        out.push(format!("catalog {} (sha256:{})", c.artifact, c.sha256));
    } else if let Some(src) = model.requirement(req).and_then(|q| q.source.as_ref())
        && let Some(d) = ctx.inputs.get(&src.artifact)
    {
        out.push(format!("input {} (sha256:{d})", src.artifact));
    }
    let trace = model.traceability.iter().find(|t| t.requirement == req);
    let props: Vec<&str> = trace
        .map(|t| t.properties.iter().map(String::as_str).collect())
        .unwrap_or_default();
    if !props.is_empty() {
        out.push(format!(
            "threat model model/threat-model.json{}",
            digest("threat-model.json")
        ));
    }
    for r in ctx.runs.iter().filter(|r| {
        r.checks.iter().any(|c| props.contains(&c.as_str()))
            || r.property.as_deref().is_some_and(|p| props.contains(&p))
    }) {
        let outcome = serde_json::to_value(&r.result.outcome)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let expect = match r.expect {
            crate::model::Expect::Pass => "pass",
            crate::model::Expect::Violation => "violation",
        };
        out.push(format!(
            "tlc {}: {}{} with {}{}, expect {expect}: {outcome}",
            crate::tlc::TLA2TOOLS_VERSION,
            r.module,
            digest(&r.module),
            r.config,
            digest(&r.config),
        ));
    }
    for o in ctx.checks.iter().filter(|o| o.requirement == req) {
        let status = serde_json::to_value(o.status)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let ev = match &o.evidence {
            Some(e) => match ctx.evidence.get(e) {
                Some(d) => format!(", evidence {e} (sha256:{d})"),
                None => format!(", evidence {e}"),
            },
            None => String::new(),
        };
        out.push(format!("check {} ({}): {status}{ev}", o.check, o.kind));
    }
    for t in model
        .threats
        .iter()
        .filter(|t| t.requirements.iter().any(|r| r == req))
    {
        if let Some((verdict, by)) = ctx.reviews.get(&t.id) {
            out.push(format!(
                "conformance review of {} by {}: {verdict}",
                t.id,
                by.as_deref().unwrap_or("an unrecorded model")
            ));
        }
    }
    if out.is_empty() {
        out.push(format!(
            "traceability: {}",
            trace
                .map(|t| t.reason.trim())
                .filter(|r| !r.is_empty())
                .unwrap_or("no evidence recorded")
        ));
    }
    out
}

pub fn worst_of<'a>(it: impl Iterator<Item = &'a str>) -> &'static str {
    worst(it)
}

/// Gemara orders results Failed > Needs Review > Not Run > Passed.
fn worst<'a>(it: impl Iterator<Item = &'a str>) -> &'static str {
    let mut w = 0;
    for r in it {
        w = w.max(match r {
            "Failed" => 3,
            "Needs Review" => 2,
            "Not Run" => 1,
            _ => 0,
        });
    }
    ["Passed", "Not Run", "Needs Review", "Failed"][w]
}

#[allow(clippy::too_many_arguments)]
pub fn markdown(
    model: &ThreatModel,
    results: &[RequirementResult],
    findings: &[Finding],
    previous: Option<&[Finding]>,
    frameworks: &[crate::frameworks::CriterionResult],
    assets: Option<&[crate::inventory::AssetResult]>,
    lang: &str,
    tr: &crate::translate::Tr,
) -> String {
    let (jm, jf, jr);
    let (model, findings, results) = if lang == "ja" {
        jm = crate::translate::japanese_model(model, tr);
        jf = findings.iter().map(japanese_finding).collect::<Vec<_>>();
        jr = results
            .iter()
            .map(|r| {
                let mut r = r.clone();
                if let Some(t) = r.text_ja.clone() {
                    r.text = t;
                }
                if !r.reasons_ja.is_empty() {
                    r.reasons = r.reasons_ja.clone();
                }
                r
            })
            .collect::<Vec<_>>();
        (&jm, jf.as_slice(), jr.as_slice())
    } else {
        (model, findings, results)
    };
    let mut s = markdown_en(model, results, findings, previous);
    if let Some(assets) = assets {
        s += "\n## Assets\n\n| Asset | Kind | Personal data | Result | Violations |\n|---|---|---|---|---|\n";
        for a in assets {
            let pd = if a.asset.personal_data.handles {
                a.asset.personal_data.categories.join(", ")
            } else {
                "—".into()
            };
            let bad: Vec<&str> = a
                .verdicts
                .iter()
                .filter(|v| v.verdict == "violates")
                .map(|v| v.requirement.as_str())
                .collect();
            s += &format!(
                "| {} | {} | {} | {} | {} |\n",
                cell(&a.asset.name),
                a.asset.kind,
                cell(&pd),
                a.result,
                bad.join(", ")
            );
        }
    }
    if !frameworks.is_empty() {
        s += "\n## Frameworks\n\n| Framework | Addressed | Passed | Failed | Needs Review | Not Addressed criteria |\n|---|---|---|---|---|---|\n";
        let mut by: BTreeMap<&str, Vec<&crate::frameworks::CriterionResult>> = BTreeMap::new();
        for r in frameworks {
            by.entry(r.framework.as_str()).or_default().push(r);
        }
        for (f, rs) in by {
            let n = |x: &str| rs.iter().filter(|r| r.result == x).count();
            let gaps: Vec<&str> = rs
                .iter()
                .filter(|r| r.result == "Not Addressed")
                .map(|r| r.criterion.as_str())
                .collect();
            s += &format!(
                "| {f} | {}/{} | {} | {} | {} | {} |\n",
                rs.len() - gaps.len(),
                rs.len(),
                n("Passed"),
                n("Failed"),
                n("Needs Review"),
                gaps.join(", ")
            );
        }
    }
    if lang == "ja" { localize_ja(&s) } else { s }
}

fn japanese_finding(f: &Finding) -> Finding {
    let mut f = f.clone();
    if let Some(j) = &f.ja {
        if let Some(x) = &j.title {
            f.title = x.clone();
        }
        if let Some(x) = &j.message {
            f.message = x.clone();
        }
    }
    f
}

/// Report headings and fixed phrases in Japanese; agent-written text comes from
/// the artifacts' `ja` fields.
fn localize_ja(s: &str) -> String {
    const T: &[(&str, &str)] = &[
        ("# Parsentry report: ", "# Parsentry レポート: "),
        ("**Evaluation: Passed**", "**評価: 適合**"),
        ("**Evaluation: Failed**", "**評価: 不適合**"),
        ("**Evaluation: Needs Review**", "**評価: 要確認**"),
        ("**Evaluation: Not Run**", "**評価: 未実行**"),
        ("**Evaluation: ", "**評価: "),
        (" Passed, ", " 適合、"),
        (" Failed, ", " 不適合、"),
        (" Needs Review, ", " 要確認、"),
        (" Not Run\n", " 未実行\n"),
        ("| Passed |", "| 適合 |"),
        ("| Failed |", "| 不適合 |"),
        ("| Needs Review |", "| 要確認 |"),
        ("| Not Run |", "| 未実行 |"),
        ("| Not Addressed |", "| 対象外 |"),
        (" requirements: ", " 件の要件: "),
        (
            "## Requirements\n\n| Requirement | Result | Why |",
            "## 要件\n\n| 要件 | 結果 | 理由 |",
        ),
        ("## Findings\n\n", "## 検出事項\n\n"),
        ("No findings.", "検出事項はありません。"),
        (" · requirements: ", " · 要件: "),
        (" · threats: ", " · 脅威: "),
        ("Location: ", "場所: "),
        (
            "<summary>Counterexample</summary>",
            "<summary>反例</summary>",
        ),
        (
            "## Threats\n\n| Threat | Severity | STRIDE | Properties |",
            "## 脅威\n\n| 脅威 | 深刻度 | STRIDE | 性質 |",
        ),
        ("## Changes since the previous run", "## 前回からの変化"),
        (
            "## Assets\n\n| Asset | Kind | Personal data | Result | Violations |",
            "## 資産\n\n| 資産 | 種類 | 個人情報 | 結果 | 不適合の要件 |",
        ),
        (
            "## Frameworks\n\n| Framework | Addressed | Passed | Failed | Needs Review | Not Addressed criteria |",
            "## フレームワーク\n\n| フレームワーク | 対応済み | 適合 | 不適合 | 要確認 | 未対応の基準 |",
        ),
        ("- new: ", "- 新規: "),
        ("- resolved: ", "- 解消: "),
        ("- unchanged: ", "- 変化なし: "),
        ("  - new: ", "  - 新規: "),
        ("  - resolved: ", "  - 解消: "),
    ];
    let mut out = s.to_string();
    for (en, ja) in T {
        out = out.replace(en, ja);
    }
    out
}

fn markdown_en(
    model: &ThreatModel,
    results: &[RequirementResult],
    findings: &[Finding],
    previous: Option<&[Finding]>,
) -> String {
    let mut s = format!(
        "# Parsentry report: {}\n\n{}\n\n",
        model.system, model.summary
    );
    let count = |r: &str| results.iter().filter(|x| x.result == r).count();
    s += &format!(
        "**Evaluation: {}** — {} requirements: {} Passed, {} Failed, {} Needs Review, {} Not Run\n\n",
        worst(results.iter().map(|r| r.result.as_str())),
        results.len(),
        count("Passed"),
        count("Failed"),
        count("Needs Review"),
        count("Not Run")
    );
    s += "## Requirements\n\n| Requirement | Result | Why |\n|---|---|---|\n";
    for r in results {
        s += &format!(
            "| {} — {} | {} | {} |\n",
            r.requirement,
            cell(&r.text),
            r.result,
            cell(&r.reasons.join("; "))
        );
    }
    let known = crate::findings::known_list(findings);
    if !known.is_empty() {
        // Listed every run, so a passing gate does not hide what is still known to be broken.
        s += "\n## Known violations\n\n| Requirement | Property | Model | Ref | Until | Expired |\n|---|---|---|---|---|---|\n";
        let t = |v: &serde_json::Value| v.as_str().map(cell).unwrap_or_else(|| "—".into());
        for k in &known {
            s += &format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                t(&k["requirement"]),
                t(&k["property"]),
                t(&k["config"]),
                t(&k["ref"]),
                t(&k["until"]),
                if k["expired"] == true { "yes" } else { "no" }
            );
        }
    }
    s += "\n## Findings\n\n";
    if findings.is_empty() {
        s += "No findings.\n";
    }
    let order = |l: &str| match l {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    let mut sorted: Vec<&Finding> = findings.iter().collect();
    sorted.sort_by_key(|f| (order(&f.level), f.rule.clone(), f.id.clone()));
    for f in sorted {
        s += &format!("### [{}] {}\n\n`{}` · `{}`", f.level, f.title, f.rule, f.id);
        if !f.requirements.is_empty() {
            s += &format!(" · requirements: {}", f.requirements.join(", "));
        }
        if !f.threats.is_empty() {
            s += &format!(" · threats: {}", f.threats.join(", "));
        }
        s += &format!("\n\n{}\n\n", f.message);
        if let Some(l) = &f.location {
            s += &format!(
                "Location: `{}{}`\n\n",
                l.artifact,
                l.line.map(|l| format!(":{l}")).unwrap_or_default()
            );
        }
        if !f.trace.is_empty() {
            s += "<details><summary>Counterexample</summary>\n\n```\n";
            for st in &f.trace {
                s += &format!("{}: {}\n", st.index, st.action);
                for (k, v) in &st.vars {
                    s += &format!("    {k} = {v}\n");
                }
            }
            s += "```\n\n</details>\n\n";
        }
    }
    s += "## Threats\n\n| Threat | Severity | STRIDE | Properties |\n|---|---|---|---|\n";
    for t in &model.threats {
        s += &format!(
            "| {} — {} | {} | {} | {} |\n",
            t.id,
            cell(&t.title),
            t.severity,
            t.stride.join(", "),
            t.properties.join(", ")
        );
    }
    if let Some(prev) = previous {
        let cur: std::collections::BTreeSet<_> = findings.iter().map(|f| &f.id).collect();
        let old: std::collections::BTreeSet<_> = prev.iter().map(|f| &f.id).collect();
        s += &format!(
            "\n## Changes since the previous run\n\n- new: {}\n- resolved: {}\n- unchanged: {}\n",
            cur.difference(&old).count(),
            old.difference(&cur).count(),
            cur.intersection(&old).count()
        );
        for f in findings.iter().filter(|f| !old.contains(&f.id)) {
            s += &format!("  - new: {}\n", f.title);
        }
        for f in prev.iter().filter(|f| !cur.contains(&f.id)) {
            s += &format!("  - resolved: {}\n", f.title);
        }
    }
    s
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluation_log_without_a_catalog_points_to_the_model() {
        let model = ThreatModel {
            system: "Example pipeline".into(),
            requirements: vec![crate::model::Requirement {
                id: "RP-01.02".into(),
                text: "t".into(),
                ..Default::default()
            }],
            traceability: vec![crate::model::Trace {
                requirement: "RP-01.02".into(),
                reason: "a configuration value".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let results = vec![RequirementResult {
            requirement: "RP-01.02".into(),
            text: "t".into(),
            result: "Needs Review".into(),
            reasons: vec!["a configuration value".into()],
            findings: vec![],
            text_ja: None,
            reasons_ja: vec![],
        }];
        let empty = BTreeMap::new();
        let reviews = BTreeMap::new();
        let log = evaluation_log(
            &model,
            &results,
            &LogCtx {
                runs: &[],
                checks: &[],
                reviews: &reviews,
                catalogs: &[],
                model_files: &empty,
                inputs: &empty,
                model_key: "0123456789abcdef",
                evidence: &empty,
            },
            "4.3.0",
            "2026-12-07T00:00:00Z",
        );
        assert!(log.get("frameworks").is_none());
        assert_eq!(log["target"]["id"], "example-pipeline");
        assert_eq!(
            log["metadata"]["mapping-references"][0]["id"],
            MODEL_REFERENCE
        );
        assert_eq!(
            log["metadata"]["mapping-references"][0]["version"],
            "0123456789ab"
        );
        let e = &log["evaluations"][0];
        assert_eq!(e["control"]["entry-id"], "RP-01");
        let a = &e["assessment-logs"][0];
        assert_eq!(a["requirement"]["reference-id"], MODEL_REFERENCE);
        assert_eq!(a["steps"][0], "traceability: a configuration value");
        assert_eq!(a["start"], "2026-12-07T00:00:00Z");
    }

    #[test]
    fn worst_result() {
        assert_eq!(
            worst(["Passed", "Needs Review"].into_iter()),
            "Needs Review"
        );
        assert_eq!(worst(["Failed", "Needs Review"].into_iter()), "Failed");
        assert_eq!(worst(std::iter::empty()), "Passed");
    }

    #[test]
    fn sarif_cwe_is_array() {
        let f = Finding {
            known: None,
            id: "x".into(),
            rule: "impl/nonconformance".into(),
            level: "warning".into(),
            title: "t".into(),
            message: "m".into(),
            requirements: vec![],
            threats: vec![],
            spec: None,
            trace: vec![],
            location: Some(crate::findings::Location {
                artifact: "repo/src/a.rs".into(),
                line: Some(3),
            }),
            cwe: vec!["CWE-284".into()],
            assets: vec![],
            ja: None,
        };
        let v = sarif(&[f], "4.0.0");
        let r = &v["runs"][0]["results"][0];
        assert!(r["properties"]["cwe"].is_array());
        assert_eq!(
            r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "src/a.rs"
        );
    }
}
