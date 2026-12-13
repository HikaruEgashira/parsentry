//! Turning model-check results and conformance reviews into findings, and
//! findings into a per-requirement evaluation.

use crate::model::{Expect, ThreatModel};
use crate::tlc::{CheckResult, Outcome, State};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    /// Stable fingerprint: identical risks keep their id across runs.
    pub id: String,
    pub rule: String,
    /// `error` | `warning` | `note`
    pub level: String,
    pub title: String,
    pub message: String,
    #[serde(default)]
    pub requirements: Vec<String>,
    #[serde(default)]
    pub threats: Vec<String>,
    #[serde(default)]
    pub spec: Option<SpecRef>,
    #[serde(default)]
    pub trace: Vec<State>,
    #[serde(default)]
    pub location: Option<Location>,
    #[serde(default)]
    pub cwe: Vec<String>,
    /// Inventory assets the finding is about.
    #[serde(default)]
    pub assets: Vec<String>,
    /// Japanese rendering of the title and message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<crate::model::Ja>,
    /// Set when the model marks this violation as known (see model::Spec::known).
    #[serde(flatten, default, skip_serializing_if = "Option::is_none")]
    pub known: Option<Known>,
}

/// A violation the model records as known: `known` is its reference, `known_until` the date
/// after which it gates again, `known_expired` whether that date has passed (UTC).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Known {
    #[serde(rename = "known")]
    pub reference: String,
    #[serde(
        rename = "known_until",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub until: Option<String>,
    #[serde(
        rename = "known_expired",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub expired: bool,
}

impl Finding {
    /// An error that `--fail-on-error` stops on: any error but a known, unexpired violation.
    pub fn blocks(&self) -> bool {
        self.level == "error" && !self.known.as_ref().is_some_and(|k| !k.expired)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpecRef {
    pub module: String,
    pub config: String,
    pub property: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Location {
    pub artifact: String,
    #[serde(default)]
    pub line: Option<u32>,
}

/// One model run, as recorded by the check phase.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRun {
    pub module: String,
    /// `design` | `implementation` (see model::Spec::level).
    #[serde(default)]
    pub level: String,
    pub config: String,
    pub expect: Expect,
    pub property: Option<String>,
    /// Names the config checks (INVARIANT / PROPERTY).
    pub checks: Vec<String>,
    /// The PROPERTY subset of `checks`; TLC does not name a violated temporal property.
    #[serde(default)]
    pub temporal: Vec<String>,
    pub result: CheckResult,
}

pub mod rules {
    pub const VIOLATED: &str = "spec/property-violated";
    pub const VACUOUS: &str = "spec/vacuous-property";
    pub const UNEXPECTED_VIOLATION: &str = "spec/sanity-model-wrong-violation";
    pub const SPEC_ERROR: &str = "spec/model-error";
    pub const UNCHECKED: &str = "trace/property-not-checked";
    pub const UNTRACED: &str = "trace/requirement-without-property";
    pub const UNMITIGATED: &str = "model/threat-without-property";
    pub const CONFORMANCE: &str = "impl/nonconformance";
    pub const ASSET_VIOLATION: &str = "asset/violation";
    pub const ASSET_UNKNOWN: &str = "asset/unverified";
    pub const CHECK_FAILED: &str = "impl/check-failed";
    pub const KNOWN_RESOLVED: &str = "model/known-resolved";
    pub const INTENT_VACUOUS: &str = "intent/property-independent-of-controls";
    pub const INTENT_UNJUSTIFIED: &str = "intent/control-not-needed";
}

fn fp(parts: &[&str]) -> String {
    crate::input::sha256(parts.join("\u{1f}").as_bytes())[..16].to_string()
}

/// Derive findings from the model and its check runs.
/// `today` (UTC, `YYYY-MM-DD`) decides whether a known mark's `until` has passed.
pub fn from_checks(model: &ThreatModel, runs: &[ModelRun], today: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    let prop_reqs = property_index(model);
    let prop_threats: BTreeMap<&str, Vec<String>> = {
        let mut m: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for t in &model.threats {
            for p in &t.properties {
                m.entry(p.as_str()).or_default().push(t.id.clone());
            }
        }
        m
    };
    let spec = |r: &ModelRun, p: Option<String>| {
        Some(SpecRef {
            module: r.module.clone(),
            config: r.config.clone(),
            property: p,
        })
    };

    for r in runs {
        match (&r.expect, &r.result.outcome) {
            (Expect::Pass, Outcome::Violation) => {
                let prop = r.result.violated.clone().or_else(|| {
                    // A temporal violation names no property; if only one is checked it is that one.
                    (r.result.violation_kind.as_deref() == Some("temporal")
                        && r.temporal.len() == 1)
                        .then(|| r.temporal[0].clone())
                });
                let name = prop.clone().unwrap_or_else(|| "a temporal property".into());
                let reqs = prop
                    .as_deref()
                    .and_then(|p| prop_reqs.get(p))
                    .cloned()
                    .unwrap_or_default();
                let threats = prop
                    .as_deref()
                    .and_then(|p| prop_threats.get(p))
                    .cloned()
                    .unwrap_or_default();
                let req_text: Vec<String> = reqs
                    .iter()
                    .filter_map(|id| {
                        model
                            .requirement(id)
                            .map(|q| format!("{id}: {}", q.text.trim_end_matches(['.', '。'])))
                    })
                    .collect();
                out.push(Finding {
                    ja: Some(crate::model::Ja {
                        title: Some(if r.level == "implementation" {
                            format!("{name} がコードで成り立たない ({})", r.config)
                        } else {
                            format!("{name} が設計で成り立たない ({})", r.config)
                        }),
                        message: Some(format!(
                            "TLC は {} の {} ステップの振る舞いで {name} が破れることを見つけました。{}",
                            r.module,
                            r.result.trace.len(),
                            if req_text.is_empty() { String::new() } else { format!("そのため次を満たせません: {}。", req_text.join("; ")) }
                        )),
                        ..Default::default()
                    }),
                    id: fp(&[rules::VIOLATED, &r.module, &r.config, &name]),
                    rule: rules::VIOLATED.into(),
                    level: "error".into(),
                    title: if r.level == "implementation" {
                        format!("{name} does not hold in the code ({})", r.config)
                    } else {
                        format!("{name} does not hold in the design ({})", r.config)
                    },
                    message: format!(
                        "TLC found a {}-step behaviour of {} that violates {name}.{}{}",
                        r.result.trace.len(),
                        r.module,
                        if req_text.is_empty() {
                            String::new()
                        } else {
                            format!(" It therefore cannot satisfy: {}.", req_text.join("; "))
                        },
                        steps_summary(&r.result.trace),
                    ),
                    requirements: reqs,
                    threats,
                    known: model
                        .specs
                        .iter()
                        .find(|s| s.module == r.module)
                        .and_then(|s| s.known_for(prop.as_deref()))
                        .map(|m| Known {
                            reference: m.reference().to_string(),
                            until: m.until().map(str::to_string),
                            expired: m.until().is_some_and(|u| u < today),
                        }),
                    spec: spec(r, prop),
                    trace: r.result.trace.clone(),
                    location: None,
                    cwe: vec![],
                    assets: vec![],
                });
            }
            (Expect::Violation, Outcome::Pass) => {
                let p = r.property.clone().unwrap_or_default();
                out.push(Finding {
                    known: None,
                    ja: Some(crate::model::Ja {
                        title: Some(format!("健全性モデル {} で {p} の違反が見つからない", r.config)),
                        message: Some(format!("{} は {p} を破るはずのモデルですが、TLC は全状態を探索しても違反を見つけませんでした。ガードありで証明した性質が空虚に成り立っている可能性があります。", r.config)),
                        ..Default::default()
                    }),
                    id: fp(&[rules::VACUOUS, &r.module, &r.config, &p]),
                    rule: rules::VACUOUS.into(),
                    level: "warning".into(),
                    title: format!("Sanity model {} found no violation of {p}", r.config),
                    message: format!(
                        "{} is expected to violate {p} (proving the guarded path is reachable and the guard matters), but TLC explored the full state space without a violation. Properties proven with the guard on may hold vacuously.",
                        r.config
                    ),
                    requirements: prop_reqs.get(p.as_str()).cloned().unwrap_or_default(),
                    threats: prop_threats.get(p.as_str()).cloned().unwrap_or_default(),
                    spec: spec(r, Some(p)),
                    trace: vec![],
                    location: None,
                    cwe: vec![],
                    assets: vec![],
                });
            }
            (Expect::Violation, Outcome::Violation)
                if r.result.violated.is_some() && r.result.violated != r.property =>
            {
                let got = r.result.violated.clone().unwrap_or_default();
                out.push(Finding {
                    known: None,
                    ja: Some(crate::model::Ja {
                        title: Some(format!("健全性モデル {} が {} ではなく {got} を破った", r.config, r.property.clone().unwrap_or_default())),
                        message: Some("TLC は最初の違反で止まるため、期待した性質が破れうることは示されていません。".into()),
                        ..Default::default()
                    }),
                    id: fp(&[rules::UNEXPECTED_VIOLATION, &r.module, &r.config, &got]),
                    rule: rules::UNEXPECTED_VIOLATION.into(),
                    level: "warning".into(),
                    title: format!("Sanity model {} violated {got}, not {}", r.config, r.property.clone().unwrap_or_default()),
                    message: "TLC stops at the first violation; the expected property was not shown to be violable.".into(),
                    requirements: vec![],
                    threats: vec![],
                    spec: spec(r, Some(got)),
                    trace: r.result.trace.clone(),
                    location: None,
                    cwe: vec![],
                    assets: vec![],
                });
            }
            (_, Outcome::Error) | (_, Outcome::Unavailable) => {
                let level = if r.result.outcome == Outcome::Error {
                    "error"
                } else {
                    "note"
                };
                out.push(Finding {
                    known: None,
                    ja: Some(crate::model::Ja {
                        title: Some(format!("{} を {} で検査できない", r.module, r.config)),
                        ..Default::default()
                    }),
                    id: fp(&[rules::SPEC_ERROR, &r.module, &r.config]),
                    rule: rules::SPEC_ERROR.into(),
                    level: level.into(),
                    title: format!("{} could not be checked with {}", r.module, r.config),
                    message: r.result.errors.join("\n"),
                    requirements: vec![],
                    threats: vec![],
                    spec: spec(r, None),
                    trace: vec![],
                    location: None,
                    cwe: vec![],
                    assets: vec![],
                });
            }
            _ => {}
        }
    }

    // Known marks whose violation no longer occurs: remove the mark, or it hides a regression.
    for sp in &model.specs {
        let marks: Vec<(Option<&String>, &crate::model::KnownMark)> = match &sp.known {
            None => continue,
            Some(crate::model::KnownSpec::All(m)) => vec![(None, m)],
            Some(crate::model::KnownSpec::Properties(m)) => {
                m.iter().map(|(p, m)| (Some(p), m)).collect()
            }
        };
        let pass: Vec<&ModelRun> = runs
            .iter()
            .filter(|r| r.module == sp.module && r.expect == Expect::Pass)
            .collect();
        for (p, m) in marks {
            // Resolved only when every passing model that checks it ran to completion clean:
            // TLC stops at the first violation, so another property's counterexample proves nothing.
            let mine: Vec<&&ModelRun> = pass
                .iter()
                .filter(|r| p.is_none_or(|p| r.checks.contains(p)))
                .collect();
            if mine.is_empty() || !mine.iter().all(|r| r.result.outcome == Outcome::Pass) {
                continue;
            }
            let what = p.cloned().unwrap_or_else(|| sp.module.clone());
            out.push(Finding {
                known: None,
                ja: Some(crate::model::Ja {
                    title: Some(format!("既知の違反 {what} はもう起きない")),
                    message: Some(format!(
                        "{} の known ({}) を外してください。残すと、同じ違反が再発しても gate が止まりません。",
                        sp.module,
                        m.reference()
                    )),
                    ..Default::default()
                }),
                id: fp(&[rules::KNOWN_RESOLVED, &sp.module, &what]),
                rule: rules::KNOWN_RESOLVED.into(),
                level: "warning".into(),
                title: format!("Known violation {what} no longer occurs"),
                message: format!(
                    "Every expect=pass model of {} now holds{}. Remove its known mark ({}); left in place, a recurrence would not stop the gate.",
                    sp.module,
                    p.map(|p| format!(" for {p}")).unwrap_or_default(),
                    m.reference()
                ),
                requirements: vec![],
                threats: vec![],
                spec: Some(SpecRef {
                    module: sp.module.clone(),
                    config: String::new(),
                    property: p.cloned(),
                }),
                trace: vec![],
                location: None,
                cwe: vec![],
                assets: vec![],
            });
        }
    }

    // Traceability gaps.
    let checked: BTreeSet<&str> = runs
        .iter()
        .filter(|r| r.expect == Expect::Pass)
        .flat_map(|r| r.checks.iter().map(String::as_str))
        .collect();
    for t in &model.traceability {
        if t.properties.is_empty() && t.checks.is_empty() {
            out.push(Finding {
                known: None,
                ja: Some(crate::model::Ja {
                    title: Some(format!("{} を裏付ける振る舞いの性質がない", t.requirement)),
                    message: Some(format!(
                        "理由: {}。この要件にはモデル外の証跡が必要です。",
                        t.reason.trim_end_matches(['.', '。'])
                    )),
                    ..Default::default()
                }),
                id: fp(&[rules::UNTRACED, &t.requirement]),
                rule: rules::UNTRACED.into(),
                level: "note".into(),
                title: format!("{} is not backed by a behavioural property", t.requirement),
                message: format!(
                    "Reason given: {}. The requirement needs evidence outside the model.",
                    t.reason.trim_end_matches(['.', '。'])
                ),
                requirements: vec![t.requirement.clone()],
                threats: vec![],
                spec: None,
                trace: vec![],
                location: None,
                cwe: vec![],
                assets: vec![],
            });
        }
        for p in &t.properties {
            if !checked.contains(p.as_str()) {
                out.push(Finding {
                    known: None,
                    ja: Some(crate::model::Ja {
                        title: Some(format!("{p} ({} 用) を検査する expect=pass のモデルがない", t.requirement)),
                        message: Some("合格すべき設定の INVARIANT か PROPERTY に性質を加えてください。加えないと要件は未検査のままです。".into()),
                        ..Default::default()
                    }),
                    id: fp(&[rules::UNCHECKED, &t.requirement, p]),
                    rule: rules::UNCHECKED.into(),
                    level: "warning".into(),
                    title: format!("{p} (for {}) is not checked by any expect=pass model", t.requirement),
                    message: "Add the property to an INVARIANT or PROPERTY line of a passing configuration; otherwise the requirement is untested.".into(),
                    requirements: vec![t.requirement.clone()],
                    threats: vec![],
                    spec: None,
                    trace: vec![],
                    location: None,
                    cwe: vec![],
                    assets: vec![],
                });
            }
        }
    }
    for t in &model.threats {
        if t.properties.is_empty() && matches!(t.severity.as_str(), "high" | "critical") {
            out.push(Finding {
                known: None,
                ja: Some(crate::model::Ja {
                    title: Some(format!("重大度の高い脅威 {} に仕様上の性質がない", t.id)),
                    message: t.ja.as_ref().map(|j| {
                        format!(
                            "{}: {}",
                            j.title.clone().unwrap_or_else(|| t.title.clone()),
                            j.description
                                .clone()
                                .unwrap_or_else(|| t.description.clone())
                        )
                    }),
                    ..Default::default()
                }),
                id: fp(&[rules::UNMITIGATED, &t.id]),
                rule: rules::UNMITIGATED.into(),
                level: "warning".into(),
                title: format!("High-severity threat {} has no spec property", t.id),
                message: format!("{}: {}", t.title, t.description),
                requirements: t.requirements.clone(),
                threats: vec![t.id.clone()],
                spec: None,
                trace: vec![],
                location: None,
                cwe: t.cwe.clone(),
                assets: vec![],
            });
        }
    }
    out
}

/// An error per deterministic check that did not pass.
pub fn from_verify(outcomes: &[crate::verify::Outcome]) -> Vec<Finding> {
    outcomes
        .iter()
        .filter(|o| o.status == crate::verify::Status::Failed)
        .map(|o| Finding {
            known: None,
            id: fp(&[rules::CHECK_FAILED, &o.requirement, &o.check]),
            rule: rules::CHECK_FAILED.into(),
            level: "error".into(),
            title: format!(
                "Check {} ({}) failed for {}",
                o.check, o.kind, o.requirement
            ),
            message: o.detail.clone(),
            requirements: vec![o.requirement.clone()],
            threats: vec![],
            spec: None,
            trace: vec![],
            location: o.evidence.clone().map(|a| Location {
                artifact: a,
                line: None,
            }),
            cwe: vec![],
            assets: vec![],
            ja: Some(crate::model::Ja {
                title: Some(format!(
                    "検査 {} ({}) が {} で不合格",
                    o.check, o.kind, o.requirement
                )),
                message: Some(o.detail.clone()),
                ..Default::default()
            }),
        })
        .collect()
}

fn steps_summary(trace: &[State]) -> String {
    if trace.is_empty() {
        return String::new();
    }
    let steps: Vec<String> = trace
        .iter()
        .map(|s| {
            s.action
                .split(" line ")
                .next()
                .unwrap_or(&s.action)
                .to_string()
        })
        .collect();
    format!(" Steps: {}.", steps.join(" → "))
}

/// property name -> requirements that rely on it.
fn property_index(model: &ThreatModel) -> BTreeMap<&str, Vec<String>> {
    let mut m: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for t in &model.traceability {
        for p in &t.properties {
            m.entry(p.as_str()).or_default().push(t.requirement.clone());
        }
    }
    m
}

/// Asset results, and a finding per violated (error) or unverifiable (note)
/// asset × requirement. Violations fail the requirement in the evaluation.
pub fn assets(
    model: &ThreatModel,
    inv: &crate::inventory::Inventory,
    reviews: &[crate::inventory::AssetReview],
    all: &mut Vec<Finding>,
) -> Vec<crate::inventory::AssetResult> {
    let verdicts: Vec<&crate::inventory::Verdict> =
        reviews.iter().flat_map(|r| r.verdicts.iter()).collect();
    for v in &verdicts {
        let (rule, level) = match v.verdict.as_str() {
            "violates" => (rules::ASSET_VIOLATION, "error"),
            "complies" => continue,
            _ => (rules::ASSET_UNKNOWN, "note"),
        };
        let name = inv
            .assets
            .iter()
            .find(|a| a.id == v.asset)
            .map(|a| a.name.as_str())
            .unwrap_or(&v.asset);
        let req = model
            .requirement(&v.requirement)
            .map(|r| r.text.trim_end_matches(['.', '。']).to_string())
            .unwrap_or_default();
        all.push(Finding {
            known: None,
            ja: None,
            id: fp(&[rule, &v.asset, &v.requirement]),
            rule: rule.into(),
            level: level.into(),
            title: format!("{name} — {}: {req}", v.requirement),
            message: v.evidence.clone(),
            requirements: vec![v.requirement.clone()],
            threats: vec![],
            spec: None,
            trace: vec![],
            location: v.artifact.clone().map(|a| Location {
                artifact: a,
                line: v.line,
            }),
            cwe: vec![],
            assets: vec![v.asset.clone()],
        });
    }
    inv.assets
        .iter()
        .map(|a| {
            let mine: Vec<crate::inventory::Verdict> = verdicts
                .iter()
                .filter(|v| v.asset == a.id)
                .map(|v| (*v).clone())
                .collect();
            let threats: Vec<&str> = model
                .threats
                .iter()
                .filter(|t| t.assets.contains(&a.id))
                .map(|t| t.id.as_str())
                .collect();
            crate::inventory::AssetResult {
                result: crate::inventory::result_of(&mine).into(),
                findings: all
                    .iter()
                    .filter(|f| {
                        f.assets.contains(&a.id)
                            || f.threats.iter().any(|t| threats.contains(&t.as_str()))
                    })
                    .map(|f| f.id.clone())
                    .collect(),
                verdicts: mine,
                asset: a.clone(),
            }
        })
        .collect()
}

/// What the agent writes for a conformance review of one threat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    /// `conforms` | `deviates` | `unknown`
    pub verdict: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<ReviewFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewFinding {
    pub title: String,
    pub message: String,
    #[serde(default = "warning")]
    pub level: String,
    pub artifact: String,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub cwe: Vec<String>,
    #[serde(default)]
    pub ja: Option<crate::model::Ja>,
}

fn warning() -> String {
    "warning".into()
}

pub fn from_review(model: &ThreatModel, threat_id: &str, review: &Review) -> Vec<Finding> {
    let t = model.threats.iter().find(|t| t.id == threat_id);
    if !matches!(review.verdict.as_str(), "conforms" | "deviates")
        || (review.verdict == "deviates" && review.findings.is_empty())
    {
        return vec![Finding {
            known: None,
            id: fp(&[rules::CONFORMANCE, threat_id, "unknown"]),
            rule: rules::CONFORMANCE.into(),
            level: "warning".into(),
            title: format!("Insufficient control evidence for {threat_id}"),
            message: review.summary.clone(),
            requirements: t.map(|t| t.requirements.clone()).unwrap_or_default(),
            threats: vec![threat_id.to_string()],
            spec: None,
            trace: vec![],
            location: None,
            cwe: vec![],
            assets: vec![],
            ja: None,
        }];
    }
    review
        .findings
        .iter()
        .map(|f| {
            let level = if matches!(f.level.as_str(), "error" | "warning" | "note") {
                f.level.clone()
            } else {
                "warning".into()
            };
            Finding {
                known: None,
                id: fp(&[rules::CONFORMANCE, threat_id, &f.artifact, &f.title]),
                rule: rules::CONFORMANCE.into(),
                level,
                title: f.title.clone(),
                message: f.message.clone(),
                requirements: t.map(|t| t.requirements.clone()).unwrap_or_default(),
                threats: vec![threat_id.to_string()],
                spec: None,
                trace: vec![],
                location: Some(Location {
                    artifact: f.artifact.clone(),
                    line: f.line,
                }),
                cwe: f.cwe.clone(),
                assets: vec![],
                ja: f.ja.clone(),
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequirementResult {
    pub requirement: String,
    pub text: String,
    /// Gemara result vocabulary: `Passed` | `Failed` | `Needs Review` | `Not Run`
    pub result: String,
    pub reasons: Vec<String>,
    pub findings: Vec<String>,
    /// Japanese requirement text and reasons (filled before the report).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_ja: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasons_ja: Vec<String>,
}

/// `known: <ref>`, `known until <date>: <ref>`, or `known until <date> (expired): <ref>`.
pub fn known_note(k: &Known) -> String {
    match (&k.until, k.expired) {
        (None, _) => format!("known: {}", k.reference),
        (Some(u), false) => format!("known until {u}: {}", k.reference),
        (Some(u), true) => format!("known until {u} (expired): {}", k.reference),
    }
}

/// The known violations, one row per finding × requirement, for the report and results --json.
pub fn known_list(findings: &[Finding]) -> Vec<serde_json::Value> {
    let mut rows = Vec::new();
    for f in findings {
        let Some(k) = &f.known else { continue };
        let reqs: Vec<Option<&String>> = if f.requirements.is_empty() {
            vec![None]
        } else {
            f.requirements.iter().map(Some).collect()
        };
        for r in reqs {
            rows.push(serde_json::json!({
                "requirement": r,
                "property": f.spec.as_ref().and_then(|s| s.property.clone()),
                "module": f.spec.as_ref().map(|s| s.module.clone()),
                "config": f.spec.as_ref().map(|s| s.config.clone()),
                "ref": k.reference,
                "until": k.until,
                "expired": k.expired,
                "finding": f.id,
            }));
        }
    }
    rows.sort_by(|a, b| {
        (
            a["requirement"].as_str(),
            a["property"].as_str(),
            a["config"].as_str(),
            a["finding"].as_str(),
        )
            .cmp(&(
                b["requirement"].as_str(),
                b["property"].as_str(),
                b["config"].as_str(),
                b["finding"].as_str(),
            ))
    });
    rows
}

/// Evaluate each requirement: Failed if any error-level finding names it (a violated
/// property, a failed deterministic check, a non-conformance), Needs Review if evidence is
/// missing, external, or warnings remain, Passed otherwise. A requirement backed only by
/// deterministic checks passes when every check passed.
pub fn evaluate(
    model: &ThreatModel,
    runs: &[ModelRun],
    findings: &[Finding],
    checks: &[crate::verify::Outcome],
) -> Vec<RequirementResult> {
    use crate::verify::Status;
    let tlc_ok = runs
        .iter()
        .all(|r| r.result.outcome != Outcome::Unavailable);
    model
        .requirements
        .iter()
        .map(|q| {
            let mine: Vec<&Finding> = findings
                .iter()
                .filter(|f| f.requirements.contains(&q.id))
                .collect();
            let trace = model.traceability.iter().find(|t| t.requirement == q.id);
            let props = trace.map(|t| t.properties.as_slice()).unwrap_or_default();
            let defined = trace.map(|t| t.checks.as_slice()).unwrap_or_default();
            let done: Vec<&crate::verify::Outcome> =
                checks.iter().filter(|o| o.requirement == q.id).collect();
            let mut not_run: Vec<String> = defined
                .iter()
                .filter(|c| !done.iter().any(|o| o.check == c.id))
                .map(|c| c.id.clone())
                .collect();
            // A check its definition let skip (`if_no_token: skip`) is Not Run, with its reason.
            not_run.extend(
                done.iter()
                    .filter(|o| o.status == Status::NotRun)
                    .map(|o| format!("{} ({})", o.check, o.detail)),
            );
            let review: Vec<String> = done
                .iter()
                .filter(|o| o.status == Status::NeedsReview)
                .map(|o| o.detail.clone())
                .collect();
            let passed: Vec<&str> = done
                .iter()
                .filter(|o| o.status == Status::Passed)
                .map(|o| o.check.as_str())
                .collect();
            let mut reasons = Vec::new();
            let result = if mine.iter().any(|f| f.level == "error") {
                reasons.extend(mine.iter().filter(|f| f.level == "error").map(
                    |f| match &f.known {
                        None => f.title.clone(),
                        Some(k) => format!("{} ({})", f.title, known_note(k)),
                    },
                ));
                "Failed"
            } else if !not_run.is_empty() {
                reasons.push(format!("checks not run: {}", not_run.join(", ")));
                "Not Run"
            } else if !props.is_empty() && !tlc_ok {
                reasons.push("TLC was unavailable; properties were not model-checked".into());
                "Not Run"
            } else if props.is_empty() && defined.is_empty() {
                reasons.push(
                    trace
                        .map(|t| t.reason.clone())
                        .unwrap_or_else(|| "no traceability".into()),
                );
                "Needs Review"
            } else if !review.is_empty() || mine.iter().any(|f| f.level == "warning") {
                reasons.extend(review);
                reasons.extend(
                    mine.iter()
                        .filter(|f| f.level == "warning")
                        .map(|f| f.title.clone()),
                );
                "Needs Review"
            } else {
                if !props.is_empty() {
                    reasons.push(format!(
                        "{} {} in every reachable state",
                        props.join(", "),
                        if props.len() == 1 { "holds" } else { "hold" }
                    ));
                }
                if !passed.is_empty() {
                    reasons.push(format!("checks passed: {}", passed.join(", ")));
                }
                "Passed"
            };
            RequirementResult {
                requirement: q.id.clone(),
                text: q.text.clone(),
                result: result.into(),
                reasons,
                findings: mine.iter().map(|f| f.id.clone()).collect(),
                text_ja: None,
                reasons_ja: vec![],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    fn model() -> ThreatModel {
        ThreatModel {
            system: "pipeline".into(),
            requirements: vec![
                Requirement {
                    id: "R1".into(),
                    text: "only reviewed changes deploy".into(),
                    ..Default::default()
                },
                Requirement {
                    id: "R2".into(),
                    text: "encryption at rest".into(),
                    ..Default::default()
                },
            ],
            threats: vec![Threat {
                id: "T1".into(),
                title: "bypass".into(),
                severity: "high".into(),
                properties: vec!["NoBypass".into()],
                requirements: vec!["R1".into()],
                ..Default::default()
            }],
            traceability: vec![
                Trace {
                    requirement: "R1".into(),
                    properties: vec!["NoBypass".into()],
                    reason: String::new(),
                    checks: vec![],
                },
                Trace {
                    requirement: "R2".into(),
                    properties: vec![],
                    reason: "static config".into(),
                    checks: vec![],
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn unknown_control_evidence_cannot_pass() {
        let model = model();
        let review = Review {
            verdict: "unknown".into(),
            summary: "Policy not supplied".into(),
            findings: vec![],
        };
        let findings = from_review(&model, "T1", &review);
        assert_eq!(
            evaluate(&model, &[], &findings, &[])[0].result,
            "Needs Review"
        );
    }

    fn run(expect: Expect, outcome: Outcome, violated: Option<&str>) -> ModelRun {
        ModelRun {
            module: "spec/P.tla".into(),
            level: "design".into(),
            config: "spec/P.cfg".into(),
            expect,
            property: Some("NoBypass".into()),
            checks: vec!["NoBypass".into()],
            temporal: vec![],
            result: CheckResult {
                outcome,
                violated: violated.map(String::from),
                violation_kind: Some("invariant".into()),
                trace: vec![],
                loops_to: None,
                errors: vec![],
                distinct_states: None,
                seconds: 0.0,
            },
        }
    }

    #[test]
    fn violation_fails_requirement() {
        let m = model();
        let runs = vec![run(Expect::Pass, Outcome::Violation, Some("NoBypass"))];
        let f = from_checks(&m, &runs, "2026-01-01");
        let v = f.iter().find(|f| f.rule == rules::VIOLATED).unwrap();
        assert_eq!(v.requirements, vec!["R1"]);
        assert_eq!(v.threats, vec!["T1"]);
        let e = evaluate(&m, &runs, &f, &[]);
        assert_eq!(e[0].result, "Failed");
        assert_eq!(e[1].result, "Needs Review");
    }

    #[test]
    fn passing_model_passes_and_vacuity_is_flagged() {
        let m = model();
        let runs = vec![
            run(Expect::Pass, Outcome::Pass, None),
            run(Expect::Violation, Outcome::Pass, None),
        ];
        let f = from_checks(&m, &runs, "2026-01-01");
        assert!(f.iter().any(|f| f.rule == rules::VACUOUS));
        assert_eq!(evaluate(&m, &runs, &f, &[])[0].result, "Needs Review");
        let runs = vec![
            run(Expect::Pass, Outcome::Pass, None),
            run(Expect::Violation, Outcome::Violation, Some("NoBypass")),
        ];
        let f = from_checks(&m, &runs, "2026-01-01");
        assert_eq!(evaluate(&m, &runs, &f, &[])[0].result, "Passed");
    }

    #[test]
    fn deterministic_checks_decide_requirements_without_properties() {
        use crate::verify::{Check, Kind, Outcome as O, Status};
        let mut m = model();
        m.traceability[1].checks = vec![
            Check {
                id: "kms".into(),
                description: String::new(),
                kind: Kind::Script {
                    run: "true".into(),
                    cwd: None,
                    timeout: None,
                },
            },
            Check {
                id: "audit".into(),
                description: "kept by the auditors".into(),
                kind: Kind::External,
            },
        ];
        let o = |check: &str, status: Status| O {
            requirement: "R2".into(),
            check: check.into(),
            kind: "script".into(),
            status,
            detail: format!("{check} detail"),
            evidence: None,
            at: String::new(),
        };
        let runs = vec![run(Expect::Pass, Outcome::Pass, None)];
        let eval = |outcomes: &[O]| {
            let mut f = from_checks(&m, &runs, "2026-01-01");
            assert!(
                !f.iter().any(|f| f.rule == rules::UNTRACED),
                "checks are the evidence outside the model"
            );
            f.extend(from_verify(outcomes));
            evaluate(&m, &runs, &f, outcomes)[1].clone()
        };
        let passed = [o("kms", Status::Passed), o("audit", Status::Passed)];
        let r = eval(&passed);
        assert_eq!(r.result, "Passed");
        assert_eq!(r.reasons, ["checks passed: kms, audit"]);
        let r = eval(&[o("kms", Status::Passed), o("audit", Status::NeedsReview)]);
        assert_eq!(
            (r.result.as_str(), r.reasons[0].as_str()),
            ("Needs Review", "audit detail")
        );
        let r = eval(&[o("kms", Status::Failed), o("audit", Status::NeedsReview)]);
        assert_eq!(r.result, "Failed");
        assert_eq!(eval(&[o("kms", Status::Passed)]).result, "Not Run");
        // A check skipped for want of a token is Not Run, with the reason.
        let r = eval(&[o("kms", Status::NotRun), o("audit", Status::Passed)]);
        assert_eq!(r.result, "Not Run");
        assert_eq!(r.reasons, ["checks not run: kms (kms detail)"]);
        // Without TLC, a requirement backed only by checks is still decided.
        let mut down = run(Expect::Pass, Outcome::Unavailable, None);
        down.result.outcome = Outcome::Unavailable;
        assert_eq!(evaluate(&m, &[down], &[], &passed)[1].result, "Passed");
    }

    #[test]
    fn unchecked_property_is_flagged() {
        let m = model();
        let mut r = run(Expect::Pass, Outcome::Pass, None);
        r.checks = vec!["TypeOK".into()];
        let f = from_checks(&m, &[r], "2026-01-01");
        assert!(
            f.iter()
                .any(|f| f.rule == rules::UNCHECKED && f.requirements == vec!["R1"])
        );
    }

    #[test]
    fn fingerprints_are_stable() {
        let m = model();
        let runs = vec![run(Expect::Pass, Outcome::Violation, Some("NoBypass"))];
        assert_eq!(
            from_checks(&m, &runs, "2026-01-01")[0].id,
            from_checks(&m, &runs, "2026-01-01")[0].id
        );
    }

    fn known_model(mark: &str) -> ThreatModel {
        let mut m = model();
        m.specs = vec![Spec {
            module: "spec/P.tla".into(),
            models: vec![],
            known: Some(serde_json::from_str(mark).unwrap()),
            ..Default::default()
        }];
        m
    }

    #[test]
    fn known_violation_still_fails_but_does_not_block() {
        let runs = vec![run(Expect::Pass, Outcome::Violation, Some("NoBypass"))];
        for mark in [
            r#""https://example.com/issues/1""#,
            r#"{"NoBypass": "https://example.com/issues/1"}"#,
            r#"{"ref": "https://example.com/issues/1", "until": "2026-01-01"}"#,
        ] {
            let m = known_model(mark);
            let f = from_checks(&m, &runs, "2026-01-01");
            let v = f.iter().find(|f| f.rule == rules::VIOLATED).unwrap();
            assert_eq!(
                v.known.as_ref().unwrap().reference,
                "https://example.com/issues/1"
            );
            assert!(!v.blocks(), "{mark}: until is inclusive");
            let e = evaluate(&m, &runs, &f, &[]);
            assert_eq!(e[0].result, "Failed");
            assert!(e[0].reasons[0].contains("https://example.com/issues/1"));
            let j = serde_json::to_value(v).unwrap();
            assert_eq!(j["known"], "https://example.com/issues/1");
        }
        // Another property's mark does not cover this one.
        let m = known_model(r#"{"Other": "x"}"#);
        let f = from_checks(&m, &runs, "2026-01-01");
        assert!(
            f.iter()
                .find(|f| f.rule == rules::VIOLATED)
                .unwrap()
                .blocks()
        );
    }

    #[test]
    fn expired_known_violation_blocks() {
        let m = known_model(r#"{"NoBypass": {"ref": "r", "until": "2026-01-01"}}"#);
        let runs = vec![run(Expect::Pass, Outcome::Violation, Some("NoBypass"))];
        let f = from_checks(&m, &runs, "2026-01-02");
        let v = f.iter().find(|f| f.rule == rules::VIOLATED).unwrap();
        assert!(v.known.as_ref().unwrap().expired && v.blocks());
        let e = evaluate(&m, &runs, &f, &[]);
        assert!(e[0].reasons[0].contains("known until 2026-01-01 (expired): r"));
        let rows = known_list(&f);
        assert_eq!(rows[0]["requirement"], "R1");
        assert_eq!(rows[0]["property"], "NoBypass");
        assert_eq!(rows[0]["expired"], true);
        assert!(rows[0]["config"].is_string());
    }

    #[test]
    fn resolved_known_mark_is_flagged() {
        let m = known_model(r#"{"NoBypass": "r"}"#);
        let f = from_checks(&m, &[run(Expect::Pass, Outcome::Pass, None)], "2026-01-01");
        assert!(f.iter().any(|f| f.rule == rules::KNOWN_RESOLVED));
        // A run that stopped on another property proves nothing about this one.
        let f = from_checks(
            &m,
            &[run(Expect::Pass, Outcome::Violation, Some("Other"))],
            "2026-01-01",
        );
        assert!(!f.iter().any(|f| f.rule == rules::KNOWN_RESOLVED));
    }
}
