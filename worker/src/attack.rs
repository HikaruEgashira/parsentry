//! MITRE ATT&CK (Enterprise) for findings.
//!
//! One agent task maps each threat of the model to the techniques an adversary would use to
//! realise it (`attack.json`, threat id → techniques). Findings take the techniques of their
//! threats, or of the threats sharing their requirements. The worker validates the ids and
//! tactics; the web draws the matrix from them.

use crate::findings::Finding;
use crate::model::ThreatModel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Enterprise tactics in kill-chain order: (shortname, id, name).
pub const TACTICS: &[(&str, &str, &str)] = &[
    ("reconnaissance", "TA0043", "Reconnaissance"),
    ("resource-development", "TA0042", "Resource Development"),
    ("initial-access", "TA0001", "Initial Access"),
    ("execution", "TA0002", "Execution"),
    ("persistence", "TA0003", "Persistence"),
    ("privilege-escalation", "TA0004", "Privilege Escalation"),
    ("defense-evasion", "TA0005", "Defense Evasion"),
    ("credential-access", "TA0006", "Credential Access"),
    ("discovery", "TA0007", "Discovery"),
    ("lateral-movement", "TA0008", "Lateral Movement"),
    ("collection", "TA0009", "Collection"),
    ("command-and-control", "TA0011", "Command and Control"),
    ("exfiltration", "TA0010", "Exfiltration"),
    ("impact", "TA0040", "Impact"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Technique {
    /// `T1078` or `T1078.004`.
    pub id: String,
    pub name: String,
    /// Japanese name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ja: Option<String>,
    /// A shortname of [`TACTICS`].
    pub tactic: String,
}

pub type AttackMap = BTreeMap<String, Vec<Technique>>;

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    let base = b.len() >= 5 && b[0] == b'T' && b[1..5].iter().all(u8::is_ascii_digit);
    base && (b.len() == 5
        || (b.len() == 9 && b[5] == b'.' && b[6..].iter().all(u8::is_ascii_digit)))
}

/// Only well-formed techniques under known tactics survive.
pub fn clean(map: AttackMap) -> AttackMap {
    map.into_iter()
        .map(|(t, v)| {
            let mut v: Vec<Technique> = v
                .into_iter()
                .filter(|x| {
                    valid_id(&x.id)
                        && TACTICS.iter().any(|(s, ..)| *s == x.tactic)
                        && !x.name.trim().is_empty()
                        && x.name.len() <= 120
                })
                .collect();
            v.sort();
            v.dedup();
            (t, v)
        })
        .collect()
}

pub fn load(path: &Path) -> AttackMap {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .map(clean)
        .unwrap_or_default()
}

/// Key of what the mapping depends on: each threat's id, title and description.
pub fn key(model: &ThreatModel) -> String {
    crate::scan::key_of(
        model
            .threats
            .iter()
            // v2: techniques carry Japanese names.
            .map(|t| format!("v2\n{}\n{}\n{}", t.id, t.title, t.description)),
    )
}

pub fn prompt(model: &ThreatModel, out: &Path) -> String {
    let threats: Vec<String> = model
        .threats
        .iter()
        .map(|t| format!("- **{}** {} — {}", t.id, t.title, t.description))
        .collect();
    let tactics: Vec<&str> = TACTICS.iter().map(|(s, ..)| *s).collect();
    format!(
        "# Parsentry: MITRE ATT&CK mapping\n\n\
For each threat below, give the MITRE ATT&CK Enterprise techniques an adversary would use to realise it — \
the most specific sub-technique that fits, one to three per threat, each under the tactic it serves there. \
A threat no technique describes (a pure process or documentation gap) gets an empty list.\n\n{}\n\n\
Write {} as JSON, threat id → techniques:\n\n\
```json\n{{ \"T1\": [{{ \"id\": \"T1078.004\", \"name\": \"Valid Accounts: Cloud Accounts\", \"ja\": \"有効なアカウント: クラウドアカウント\", \"tactic\": \"initial-access\" }}] }}\n```\n\n\
`ja` is the technique's name in Japanese. `tactic` is one of: {}.\n",
        threats.join("\n"),
        out.display(),
        tactics.join(", ")
    )
}

/// Findings take their threats' techniques; without threats, those of the threats sharing a requirement.
pub fn apply(findings: &mut [Finding], model: &ThreatModel, map: &AttackMap) {
    for f in findings.iter_mut() {
        let threats: Vec<&str> = if f.threats.is_empty() {
            model
                .threats
                .iter()
                .filter(|t| t.requirements.iter().any(|r| f.requirements.contains(r)))
                .map(|t| t.id.as_str())
                .collect()
        } else {
            f.threats.iter().map(String::as_str).collect()
        };
        let mut v: Vec<Technique> = threats
            .iter()
            .filter_map(|t| map.get(*t))
            .flatten()
            .cloned()
            .collect();
        v.sort();
        v.dedup();
        f.attack = v;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_well_formed_techniques_under_known_tactics_survive() {
        let t = |id: &str, tactic: &str| Technique {
            id: id.into(),
            name: "x".into(),
            ja: None,
            tactic: tactic.into(),
        };
        let m = clean(BTreeMap::from([(
            "T1".to_string(),
            vec![
                t("T1078", "initial-access"),
                t("T1078.004", "persistence"),
                t("T107", "impact"),
                t("T1078.04", "impact"),
                t("T1190", "nowhere"),
                t("<script>", "impact"),
            ],
        )]));
        assert_eq!(
            m["T1"].iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            vec!["T1078", "T1078.004"]
        );
    }
}
