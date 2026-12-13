//! The threat model the agent writes, and its structural validation.
//!
//! The model ties four things together:
//! * **requirements** drawn from the inputs (controls, specifications),
//! * **threats** against the system's assets across trust boundaries,
//! * **formal specs** (TLA+ modules and TLC configurations) that encode the
//!   system's behaviour and the properties the requirements demand,
//! * **traceability** from each requirement to the properties that must hold.
//!
//! Model checking then turns the gap between "what the controls promise" and
//! "what the design allows" into concrete counterexample traces.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// Japanese text next to the English original. Every artifact is bilingual: the
/// main fields are English, and `ja` carries the same text in Japanese.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Ja {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// A requirement's text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThreatModel {
    pub system: String,
    #[serde(default)]
    pub summary: String,
    /// Japanese rendering of the human-readable text (summary).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<Ja>,
    #[serde(default)]
    pub assets: Vec<Named>,
    #[serde(default)]
    pub actors: Vec<Actor>,
    #[serde(default)]
    pub boundaries: Vec<Named>,
    pub requirements: Vec<Requirement>,
    pub threats: Vec<Threat>,
    pub specs: Vec<Spec>,
    pub traceability: Vec<Trace>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Named {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Actor {
    pub id: String,
    pub name: String,
    /// `trusted` | `partial` | `untrusted`
    pub trust: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Requirement {
    pub id: String,
    pub text: String,
    /// Artifact id the requirement was taken from, plus a locator (heading, line).
    #[serde(default)]
    pub source: Option<Source>,
    /// External framework references, e.g. `SOC2:CC8.1`.
    #[serde(default)]
    pub mappings: Vec<String>,
    /// Inventory assets the requirement applies to: asset or service ids,
    /// `kind:<kind>` (e.g. `kind:table`), or `personal-data`.
    #[serde(default)]
    pub applies_to: Vec<String>,
    /// Japanese rendering of the text (`ja.text`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<Ja>,
    /// Why the requirement exists (see `system`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<crate::system::Intent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Source {
    pub artifact: String,
    #[serde(default)]
    pub locator: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Threat {
    pub id: String,
    pub title: String,
    pub description: String,
    /// Japanese rendering of the title and description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<Ja>,
    /// STRIDE categories.
    #[serde(default)]
    pub stride: Vec<String>,
    /// `low` | `medium` | `high` | `critical`
    pub severity: String,
    #[serde(default)]
    pub assets: Vec<String>,
    #[serde(default)]
    pub requirements: Vec<String>,
    /// Spec properties whose violation realises this threat.
    #[serde(default)]
    pub properties: Vec<String>,
    /// Where the implementation of the mitigation lives; drives the conformance phase.
    #[serde(default)]
    pub locations: Vec<Source>,
    #[serde(default)]
    pub cwe: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Spec {
    /// Path under the model directory, e.g. `spec/Pipeline.tla`.
    pub module: String,
    /// `design` (modelled on documents) or `implementation` (modelled on source code).
    #[serde(default = "design")]
    pub level: String,
    /// For implementation modules: the artifact ids of the code they model.
    #[serde(default)]
    pub sources: Vec<String>,
    pub models: Vec<ModelCheck>,
    /// The module as a system model: machine and environment actions, controls and
    /// assumptions (see `system`). Its controls and assumptions are mutation-tested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<crate::system::SystemModel>,
    /// Violations the implementation is known to have (hand-written models): a mark for the
    /// whole spec, or one per property. A known violation is still a finding and still fails
    /// its requirement, but `--fail-on-error` does not stop on it until its `until` passes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known: Option<KnownSpec>,
}

/// `"known": "<ref>"`, `{"ref": "<ref>", "until": "YYYY-MM-DD"}`, or a map of property → either.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum KnownSpec {
    All(KnownMark),
    Properties(std::collections::BTreeMap<String, KnownMark>),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum KnownMark {
    Ref(String),
    Dated {
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<String>,
    },
}

impl KnownMark {
    pub fn reference(&self) -> &str {
        match self {
            KnownMark::Ref(r) => r,
            KnownMark::Dated { reference, .. } => reference,
        }
    }
    pub fn until(&self) -> Option<&str> {
        match self {
            KnownMark::Ref(_) => None,
            KnownMark::Dated { until, .. } => until.as_deref(),
        }
    }
}

impl Spec {
    /// The mark that covers a violation of `property` (None: an unnamed temporal violation,
    /// covered only by a whole-spec mark).
    pub fn known_for(&self, property: Option<&str>) -> Option<&KnownMark> {
        match self.known.as_ref()? {
            KnownSpec::All(m) => Some(m),
            KnownSpec::Properties(m) => property.and_then(|p| m.get(p)),
        }
    }
}

/// `YYYY-MM-DD` with a plausible month and day.
pub fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
        && matches!(s[5..7].parse::<u8>(), Ok(1..=12))
        && matches!(s[8..10].parse::<u8>(), Ok(1..=31))
}

fn design() -> String {
    "design".into()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Expect {
    #[default]
    Pass,
    /// A sanity model: TLC must find a violation of `property`, proving the
    /// property is not vacuous and the guarded path is reachable.
    Violation,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelCheck {
    pub config: String,
    #[serde(default)]
    pub expect: Expect,
    #[serde(default)]
    pub property: Option<String>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Trace {
    pub requirement: String,
    #[serde(default)]
    pub properties: Vec<String>,
    /// Required when `properties` is empty: why no behavioural property exists
    /// (e.g. a static configuration value checked elsewhere).
    #[serde(default)]
    pub reason: String,
    /// Deterministic checks that back the requirement without an LLM (hand-written models
    /// only; see `verify`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<crate::verify::Check>,
}

impl ThreatModel {
    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&s)?)
    }

    /// Structural validation. Returns every problem, not just the first, so the
    /// agent can fix the model in one pass.
    #[cfg(test)]
    pub fn validate(&self, model_dir: &Path) -> Vec<String> {
        self.validate_with(model_dir, &[])
    }

    /// `code`: artifact ids of source / infrastructure / pipeline inputs. When any
    /// exist, the code itself must be specified by an implementation module.
    pub fn validate_with(&self, model_dir: &Path, code: &[String]) -> Vec<String> {
        let mut e = Vec::new();
        if !code.is_empty() && !self.specs.iter().any(|s| s.level == "implementation") {
            e.push(format!(
                "the inputs contain code ({} artifacts, e.g. {}) but no spec has level \"implementation\": specify evidenced normal operations and controls as a TLA+ module",
                code.len(),
                code.iter().take(3).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        for s in &self.specs {
            if !matches!(s.level.as_str(), "design" | "implementation") {
                e.push(format!(
                    "spec {}: level must be design or implementation",
                    s.module
                ));
            }
            if s.level == "implementation" && s.sources.is_empty() {
                e.push(format!("spec {}: an implementation module must list the artifacts it models in sources", s.module));
            }
            let marks: Vec<(Option<&String>, &KnownMark)> = match &s.known {
                None => vec![],
                Some(KnownSpec::All(m)) => vec![(None, m)],
                Some(KnownSpec::Properties(m)) => m.iter().map(|(p, m)| (Some(p), m)).collect(),
            };
            for (p, m) in marks {
                let at = p.map(|p| format!(" ({p})")).unwrap_or_default();
                if m.reference().trim().is_empty() {
                    e.push(format!(
                        "spec {}: known{at} needs a reference (e.g. an issue URL)",
                        s.module
                    ));
                }
                if let Some(u) = m.until()
                    && !is_date(u)
                {
                    e.push(format!(
                        "spec {}: known{at} until {u} is not a YYYY-MM-DD date",
                        s.module
                    ));
                }
            }
            if s.known.is_some() && !s.models.iter().any(|m| m.expect == Expect::Pass) {
                e.push(format!(
                    "spec {}: known marks violations of expect=pass models, but the spec has none",
                    s.module
                ));
            }
            for src in &s.sources {
                if !code.is_empty() && !code.contains(src) {
                    e.push(format!(
                        "spec {}: source {src} is not a code artifact in the corpus",
                        s.module
                    ));
                }
            }
        }
        if self.requirements.is_empty() {
            e.push(
                "requirements is empty: extract at least one requirement from the inputs".into(),
            );
        }
        if self.specs.is_empty() {
            e.push(
                "specs is empty: write at least one TLA+ module with a TLC configuration".into(),
            );
        }
        let mut seen = BTreeSet::new();
        for id in self
            .requirements
            .iter()
            .map(|r| &r.id)
            .chain(self.threats.iter().map(|t| &t.id))
        {
            if !seen.insert(id.as_str()) {
                e.push(format!("duplicate id {id}"));
            }
        }
        let reqs: BTreeSet<_> = self.requirements.iter().map(|r| r.id.as_str()).collect();
        for t in &self.threats {
            if !matches!(t.severity.as_str(), "low" | "medium" | "high" | "critical") {
                e.push(format!(
                    "threat {}: severity must be low|medium|high|critical",
                    t.id
                ));
            }
            for r in &t.requirements {
                if !reqs.contains(r.as_str()) {
                    e.push(format!("threat {}: unknown requirement {r}", t.id));
                }
            }
        }
        for s in &self.specs {
            if !safe_rel(&s.module) || !model_dir.join(&s.module).is_file() {
                e.push(format!(
                    "spec module {} does not exist under the model directory",
                    s.module
                ));
            }
            if s.models.is_empty() {
                e.push(format!("spec {} has no models", s.module));
            }
            for m in &s.models {
                if !safe_rel(&m.config) || !model_dir.join(&m.config).is_file() {
                    e.push(format!(
                        "config {} does not exist under the model directory",
                        m.config
                    ));
                }
                if m.expect == Expect::Violation && m.property.is_none() {
                    e.push(format!(
                        "config {}: expect=violation needs the property TLC must violate",
                        m.config
                    ));
                }
            }
        }
        let traced: BTreeSet<_> = self
            .traceability
            .iter()
            .map(|t| t.requirement.as_str())
            .collect();
        for t in &self.traceability {
            if !reqs.contains(t.requirement.as_str()) {
                e.push(format!(
                    "traceability: unknown requirement {}",
                    t.requirement
                ));
            }
            if t.properties.is_empty() && t.reason.trim().is_empty() && t.checks.is_empty() {
                e.push(format!(
                    "traceability {}: no properties, no checks and no reason",
                    t.requirement
                ));
            }
        }
        for r in &reqs {
            if !traced.contains(r) {
                e.push(format!("requirement {r} has no traceability entry"));
            }
        }
        e.extend(crate::verify::validate(self));
        e
    }

    pub fn has_checks(&self) -> bool {
        self.traceability.iter().any(|t| !t.checks.is_empty())
    }

    pub fn requirement(&self, id: &str) -> Option<&Requirement> {
        self.requirements.iter().find(|r| r.id == id)
    }
}

/// A relative path that stays inside the model directory.
pub fn safe_rel(p: &str) -> bool {
    let path = Path::new(p);
    !p.is_empty()
        && path.is_relative()
        && path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_inputs_require_an_implementation_spec() {
        let d = tempfile::tempdir().unwrap();
        let m = ThreatModel {
            specs: vec![Spec {
                module: "spec/A.tla".into(),
                level: "design".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = m
            .validate_with(d.path(), &["repo/src/main.rs".into()])
            .join("\n");
        assert!(e.contains("no spec has level \"implementation\""), "{e}");
        let m = ThreatModel {
            specs: vec![Spec {
                module: "spec/A.tla".into(),
                level: "implementation".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(
            m.validate_with(d.path(), &["repo/src/main.rs".into()])
                .join("\n")
                .contains("must list the artifacts")
        );
    }

    #[test]
    fn rejects_escaping_paths() {
        assert!(safe_rel("spec/A.tla"));
        assert!(!safe_rel("../A.tla"));
        assert!(!safe_rel("/etc/passwd"));
        assert!(!safe_rel(""));
    }

    #[test]
    fn validation_reports_all_gaps() {
        let d = tempfile::tempdir().unwrap();
        let m = ThreatModel {
            system: "s".into(),
            requirements: vec![
                Requirement {
                    id: "R1".into(),
                    text: "t".into(),
                    ..Default::default()
                },
                Requirement {
                    id: "R2".into(),
                    text: "t".into(),
                    ..Default::default()
                },
            ],
            threats: vec![Threat {
                id: "T1".into(),
                severity: "huge".into(),
                requirements: vec!["R9".into()],
                ..Default::default()
            }],
            specs: vec![Spec {
                module: "spec/A.tla".into(),
                level: "design".into(),
                sources: vec![],
                models: vec![ModelCheck {
                    config: "spec/A.cfg".into(),
                    expect: Expect::Violation,
                    ..Default::default()
                }],
                system: None,
                known: Some(KnownSpec::All(KnownMark::Dated {
                    reference: " ".into(),
                    until: Some("2026-13-01".into()),
                })),
            }],
            traceability: vec![Trace {
                requirement: "R1".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let e = m.validate(d.path()).join("\n");
        for needle in [
            "severity",
            "unknown requirement R9",
            "spec/A.tla",
            "spec/A.cfg",
            "needs the property",
            "no properties, no checks and no reason",
            "R2 has no traceability",
            "known needs a reference",
            "until 2026-13-01 is not a YYYY-MM-DD date",
            "but the spec has none",
        ] {
            assert!(e.contains(needle), "missing {needle} in\n{e}");
        }
    }
}
