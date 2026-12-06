//! Report outputs: SARIF 2.1.0 for code-scanning tools, a Gemara-shaped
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

/// Gemara-shaped EvaluationLog: one evaluation per control, one assessment log
/// per requirement. Control ids are the requirement id up to its last `.`.
pub fn evaluation_log(
    model: &ThreatModel,
    results: &[RequirementResult],
    frameworks: &[crate::frameworks::CriterionResult],
    version: &str,
    now: &str,
) -> Value {
    let mut by_control: BTreeMap<String, Vec<&RequirementResult>> = BTreeMap::new();
    for r in results {
        let control = r
            .requirement
            .rsplit_once('.')
            .map(|(c, _)| c.to_string())
            .unwrap_or_else(|| r.requirement.clone());
        by_control.entry(control).or_default().push(r);
    }
    let evaluations: Vec<Value> = by_control
        .into_iter()
        .map(|(control, reqs)| {
            json!({
                "name": control,
                "control": { "entry-id": control },
                "result": worst(reqs.iter().map(|r| r.result.as_str())),
                "message": format!("{} requirement(s) evaluated", reqs.len()),
                "assessment-logs": reqs.iter().map(|r| json!({
                    "requirement": { "entry-id": r.requirement },
                    "description": r.text,
                    "result": r.result,
                    "message": r.reasons.join("; "),
                    "steps": ["parsentry model-check", "parsentry conformance review"],
                    "end": now,
                })).collect::<Vec<_>>()
            })
        })
        .collect();
    json!({
        "metadata": {
            "id": format!("parsentry-{}", crate::input::sha256(model.system.as_bytes())[..8].to_string()),
            "type": "EvaluationLog",
            "gemara-version": "1.6.0",
            "description": format!("Spec-driven evaluation of {}", model.system),
            "author": { "id": "parsentry", "name": "parsentry", "type": "Software", "version": version },
            "date": now,
        },
        "result": worst(results.iter().map(|r| r.result.as_str())),
        "evaluations": evaluations,
        // Per framework: each criterion takes the worst result of the requirements mapped to it.
        "frameworks": frameworks_json(frameworks),
    })
}

pub fn worst_of<'a>(it: impl Iterator<Item = &'a str>) -> &'static str {
    worst(it)
}

fn frameworks_json(fr: &[crate::frameworks::CriterionResult]) -> Value {
    let mut by: BTreeMap<&str, Vec<&crate::frameworks::CriterionResult>> = BTreeMap::new();
    for r in fr {
        by.entry(r.framework.as_str()).or_default().push(r);
    }
    Value::Array(
        by.into_iter()
            .map(|(f, rs)| {
                json!({
                    "framework": f,
                    "addressed": rs.iter().filter(|r| r.result != "Not Addressed").count(),
                    "criteria": rs.len(),
                    "results": rs.iter().map(|r| json!({ "criterion": r.criterion, "title": r.title, "result": r.result, "requirements": r.requirements })).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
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
