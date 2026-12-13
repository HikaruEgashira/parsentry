//! Asset inventory: the services, endpoints, tables, queues, buckets and jobs
//! the agent enumerates from source, IaC and interface definitions — each with
//! how it handles personal data. Requirements apply to assets (`applies_to` in
//! the threat model), and an asset review decides, per asset and requirement,
//! whether the asset complies. That is what lets a privacy policy given as an
//! input be checked table by table and endpoint by endpoint.

use crate::model::{Source, ThreatModel};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Inventory {
    /// The concerns this system is evaluated under, derived from the system
    /// itself before any asset is listed.
    #[serde(default)]
    pub perspectives: Vec<Perspective>,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Perspective {
    pub id: String,
    pub concern: String,
    #[serde(default)]
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Asset {
    pub id: String,
    /// service | endpoint | table | queue | bucket | job | function | secret | other
    pub kind: String,
    pub name: String,
    /// The service this asset belongs to (an asset id of kind `service`).
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub location: Option<Source>,
    #[serde(default)]
    pub personal_data: PersonalData,
    /// Input from outside the user's trust (files, repositories, network,
    /// editor/IPC messages) and what the asset can do with it. Local tools —
    /// compilers, CLIs, language servers, code generators — have no tables or
    /// personal data but are reached through exactly this.
    #[serde(default)]
    pub untrusted_input: UntrustedInput,
    /// Perspective ids this asset was enumerated for.
    #[serde(default)]
    pub perspectives: Vec<String>,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct UntrustedInput {
    pub handles: bool,
    /// Where it comes from, in the agent's words (no fixed vocabulary).
    #[serde(default)]
    pub sources: Vec<String>,
    /// What the asset can do while handling it, in the agent's words.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct PersonalData {
    pub handles: bool,
    /// e.g. email, name, address, phone, birthdate, ip_address, payment, location, health
    #[serde(default)]
    pub categories: Vec<String>,
    /// collect | store | read | transmit | share | delete
    #[serde(default)]
    pub operations: Vec<String>,
}

pub const KINDS: &[&str] = &[
    "service", "endpoint", "table", "queue", "bucket", "job", "function", "secret", "other",
];

impl Inventory {
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if self.assets.is_empty() {
            e.push("inventory has no assets: enumerate the services, endpoints and data stores in the code".into());
        }
        if self.perspectives.is_empty() {
            e.push("inventory has no perspectives: first describe what the system is and the concerns it should be evaluated under".into());
        }
        let pids: BTreeSet<&str> = self.perspectives.iter().map(|p| p.id.as_str()).collect();
        let ids: BTreeSet<&str> = self.assets.iter().map(|a| a.id.as_str()).collect();
        if ids.len() != self.assets.len() {
            e.push("asset ids must be unique".into());
        }
        for a in &self.assets {
            if !KINDS.contains(&a.kind.as_str()) {
                e.push(format!(
                    "asset {}: kind must be one of {}",
                    a.id,
                    KINDS.join("|")
                ));
            }
            if let Some(s) = &a.service
                && !self
                    .assets
                    .iter()
                    .any(|x| &x.id == s && x.kind == "service")
            {
                e.push(format!(
                    "asset {}: service {s} is not a service asset",
                    a.id
                ));
            }
            if a.personal_data.handles && a.personal_data.categories.is_empty() {
                e.push(format!(
                    "asset {}: handles personal data but lists no categories",
                    a.id
                ));
            }
            for p in &a.perspectives {
                if !pids.contains(p.as_str()) {
                    e.push(format!(
                        "asset {}: perspective {p} is not listed in perspectives",
                        a.id
                    ));
                }
            }
            if a.untrusted_input.handles && a.untrusted_input.sources.is_empty() {
                e.push(format!(
                    "asset {}: handles untrusted input but lists no sources",
                    a.id
                ));
            }
        }
        e
    }

    /// Review groups: one per service (its own asset plus everything in it);
    /// assets without a service form groups of their own kind.
    pub fn groups(&self) -> BTreeMap<String, Vec<&Asset>> {
        let mut g: BTreeMap<String, Vec<&Asset>> = BTreeMap::new();
        for a in &self.assets {
            let key = match (&a.service, a.kind.as_str()) {
                (Some(s), _) => s.clone(),
                (None, "service") => a.id.clone(),
                (None, k) => format!("unassigned-{k}"),
            };
            g.entry(key).or_default().push(a);
        }
        g
    }
}

/// Requirements that apply to an asset: listed by id, by kind (`kind:table`), or
/// by personal data (`personal-data`), or by untrusted input (`untrusted-input`).
pub fn applicable<'a>(model: &'a ThreatModel, a: &Asset) -> Vec<&'a crate::model::Requirement> {
    model
        .requirements
        .iter()
        .filter(|r| {
            r.applies_to.iter().any(|t| {
                t == &a.id
                    || t.strip_prefix("kind:") == Some(a.kind.as_str())
                    || (t == "personal-data" && a.personal_data.handles)
                    || (t == "untrusted-input" && a.untrusted_input.handles)
                    || a.service.as_deref() == Some(t.as_str())
            })
        })
        .collect()
}

/// What the agent writes for one review group.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AssetReview {
    pub verdicts: Vec<Verdict>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Verdict {
    pub asset: String,
    pub requirement: String,
    /// complies | violates | unknown
    pub verdict: String,
    pub evidence: String,
    /// Japanese evidence (filled before the report).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_ja: Option<String>,
    #[serde(default)]
    pub artifact: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AssetResult {
    pub asset: Asset,
    /// Passed | Failed | Needs Review | Not Applicable
    pub result: String,
    pub verdicts: Vec<Verdict>,
    /// Findings that name this asset through a threat.
    pub findings: Vec<String>,
}

pub fn result_of(verdicts: &[Verdict]) -> &'static str {
    if verdicts.is_empty() {
        "Not Applicable"
    } else if verdicts.iter().any(|v| v.verdict == "violates") {
        "Failed"
    } else if verdicts.iter().any(|v| v.verdict != "complies") {
        "Needs Review"
    } else {
        "Passed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Requirement;

    fn asset(id: &str, kind: &str, service: Option<&str>, pd: bool) -> Asset {
        Asset {
            id: id.into(),
            kind: kind.into(),
            name: id.into(),
            service: service.map(String::from),
            personal_data: PersonalData {
                handles: pd,
                categories: if pd { vec!["email".into()] } else { vec![] },
                operations: vec![],
            },
            ..Default::default()
        }
    }

    #[test]
    fn validates_and_groups() {
        let inv = Inventory {
            perspectives: vec![Perspective {
                id: "p".into(),
                concern: "c".into(),
                why: String::new(),
            }],
            assets: vec![
                asset("svc", "service", None, false),
                asset("users", "table", Some("svc"), true),
                asset("q", "queue", None, false),
            ],
        };
        assert!(inv.validate().is_empty(), "{:?}", inv.validate());
        let g = inv.groups();
        assert_eq!(g["svc"].len(), 2);
        assert_eq!(g["unassigned-queue"].len(), 1);
        let bad = Inventory {
            perspectives: vec![],
            assets: vec![asset("t", "tabel", Some("nope"), false)],
        };
        let e = bad.validate().join("\n");
        assert!(
            e.contains("kind must be")
                && e.contains("not a service")
                && e.contains("no perspectives")
        );
    }

    #[test]
    fn requirements_apply_by_id_kind_and_personal_data() {
        let m = ThreatModel {
            requirements: vec![
                Requirement {
                    id: "P1".into(),
                    text: "".into(),
                    applies_to: vec!["personal-data".into()],
                    ..Default::default()
                },
                Requirement {
                    id: "P2".into(),
                    text: "".into(),
                    applies_to: vec!["kind:endpoint".into()],
                    ..Default::default()
                },
                Requirement {
                    id: "P3".into(),
                    text: "".into(),
                    applies_to: vec!["users".into()],
                    ..Default::default()
                },
                Requirement {
                    id: "P4".into(),
                    text: "".into(),
                    applies_to: vec!["untrusted-input".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let ids = |a: &Asset| {
            applicable(&m, a)
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&asset("users", "table", None, true)), vec!["P1", "P3"]);
        assert_eq!(ids(&asset("get", "endpoint", None, false)), vec!["P2"]);
        let mut cli = asset("compile", "endpoint", None, false);
        cli.untrusted_input = UntrustedInput {
            handles: true,
            sources: vec!["file".into()],
            capabilities: vec!["codegen".into(), "file-write".into()],
        };
        assert_eq!(ids(&cli), vec!["P2", "P4"]);
        cli.untrusted_input.sources.clear();
        cli.perspectives = vec!["nope".into()];
        let e = Inventory {
            perspectives: vec![],
            assets: vec![cli],
        }
        .validate()
        .join("\n");
        assert!(e.contains("perspective nope is not listed"), "{e}");
        assert!(e.contains("untrusted input but lists no sources"), "{e}");
    }

    #[test]
    fn results() {
        let v = |x: &str| Verdict {
            asset: "a".into(),
            requirement: "r".into(),
            verdict: x.into(),
            evidence: "".into(),
            evidence_ja: None,
            artifact: None,
            line: None,
        };
        assert_eq!(result_of(&[]), "Not Applicable");
        assert_eq!(result_of(&[v("complies"), v("violates")]), "Failed");
        assert_eq!(result_of(&[v("complies"), v("unknown")]), "Needs Review");
        assert_eq!(result_of(&[v("complies")]), "Passed");
    }
}
