//! Compliance frameworks the evaluation is mapped onto.
//!
//! Each requirement in the threat model lists `mappings` such as `SOC2:CC8.1`
//! or `SLSA:Build-L2`. Every criterion of every selected framework is then
//! evaluated as the worst result of the requirements mapped to it, or
//! "Not Addressed" when nothing maps to it — a coverage gap, not a pass.
//!
//! Catalogs are short paraphrased outlines with links to the official text;
//! they say what to map, not what the standard requires word for word.

use crate::findings::RequirementResult;
use crate::model::ThreatModel;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Framework {
    pub id: String,
    pub title: String,
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub note: String,
    pub criteria: Vec<Criterion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Criterion {
    pub id: String,
    pub title: String,
}

const BUILTIN: &[&str] = &[
    include_str!("../frameworks/soc2.yaml"),
    include_str!("../frameworks/iso42001.yaml"),
    include_str!("../frameworks/fedramp.yaml"),
    include_str!("../frameworks/slsa.yaml"),
    include_str!("../frameworks/scs.yaml"),
    include_str!("../frameworks/zta.yaml"),
    include_str!("../frameworks/meti-sms.yaml"),
];

pub fn builtin() -> Vec<Framework> {
    BUILTIN
        .iter()
        .map(|s| serde_yaml::from_str(s).expect("built-in framework catalog"))
        .collect()
}

/// Select frameworks by id (case-insensitive); `all` or empty selects every built-in.
pub fn select(ids: &[String]) -> Vec<Framework> {
    let all = builtin();
    if ids.is_empty() || ids.iter().any(|i| i.eq_ignore_ascii_case("all")) {
        return all;
    }
    all.into_iter()
        .filter(|f| ids.iter().any(|i| i.eq_ignore_ascii_case(&f.id)))
        .collect()
}

/// Split scan inputs into frameworks and corpus inputs. `framework:<id>` selects a
/// built-in (or `framework:all`); a YAML file shaped like a catalog (`id`, `title`,
/// `criteria`) is a custom framework and also stays in the corpus as a controls input.
pub fn from_inputs(inputs: &[String]) -> anyhow::Result<(Vec<Framework>, Vec<String>)> {
    let mut fws: Vec<Framework> = Vec::new();
    let mut rest = Vec::new();
    for i in inputs {
        if let Some(id) = i.strip_prefix("framework:") {
            let sel = select(&[id.to_string()]);
            if sel.is_empty() {
                anyhow::bail!(
                    "unknown framework {id}; built-ins: {}, or all",
                    builtin()
                        .iter()
                        .map(|f| f.id.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            for f in sel {
                if !fws.iter().any(|x| x.id == f.id) {
                    fws.push(f);
                }
            }
            continue;
        }
        let p = std::path::Path::new(i);
        if p.is_file()
            && matches!(p.extension().and_then(|e| e.to_str()), Some("yaml" | "yml"))
            && let Ok(f) = serde_yaml::from_str::<Framework>(&std::fs::read_to_string(p)?)
            && !f.criteria.is_empty()
        {
            fws.retain(|x| x.id != f.id);
            fws.push(f);
        }
        rest.push(i.clone());
    }
    Ok((fws, rest))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CriterionResult {
    pub framework: String,
    pub criterion: String,
    pub title: String,
    /// Passed | Failed | Needs Review | Not Run | Not Addressed
    pub result: String,
    pub requirements: Vec<String>,
}

/// Does mapping `m` (e.g. `SOC2:CC8.1`, `soc2:CC8`, `SLSA:Build-L2`) cover criterion `c` of `f`?
/// A mapping to a sub-criterion covers its parent family (CC6.1 → CC6 is not listed, but
/// FedRAMP `AC-2` covers family `AC`).
fn covers(f: &Framework, c: &Criterion, m: &str) -> bool {
    let Some((fw, id)) = m.split_once(':') else {
        return false;
    };
    if !fw.trim().eq_ignore_ascii_case(&f.id) {
        return false;
    }
    let id = id.trim();
    let norm = |s: &str| s.to_ascii_uppercase().replace(['Ⅱ', '-', ' '], "");
    let (id, cid) = (norm(id), norm(&c.id));
    id == cid
        || id.starts_with(&format!("{cid}."))
        || (id.starts_with(&cid)
            && id[cid.len()..].chars().next().is_some_and(|ch| {
                ch.is_ascii_digit() && !cid.chars().last().is_some_and(|l| l.is_ascii_digit())
            }))
}

pub fn evaluate(
    fws: &[Framework],
    model: &ThreatModel,
    results: &[RequirementResult],
) -> Vec<CriterionResult> {
    let mut out = Vec::new();
    for f in fws {
        for c in &f.criteria {
            let reqs: Vec<&RequirementResult> = model
                .requirements
                .iter()
                .filter(|r| r.mappings.iter().any(|m| covers(f, c, m)))
                .filter_map(|r| results.iter().find(|x| x.requirement == r.id))
                .collect();
            let result = if reqs.is_empty() {
                "Not Addressed".to_string()
            } else {
                crate::report::worst_of(reqs.iter().map(|r| r.result.as_str())).to_string()
            };
            out.push(CriterionResult {
                framework: f.id.clone(),
                criterion: c.id.clone(),
                title: c.title.clone(),
                result,
                requirements: reqs.iter().map(|r| r.requirement.clone()).collect(),
            });
        }
    }
    out
}

/// The catalog section of the model prompt.
pub fn prompt_section(fws: &[Framework]) -> String {
    let mut s = String::from(
        "\n## Frameworks\n\nMap every requirement onto the criteria below in its `mappings` (`<FRAMEWORK>:<criterion id>`, e.g. `SOC2:CC8.1`, `FedRAMP:CM`, `SLSA:Build-L2`). A requirement may map to several frameworks. Where the inputs leave a criterion unaddressed but the system clearly needs it, add a requirement derived from the system's evident intent and map it, so the gap is evaluated instead of silently skipped.\n",
    );
    for f in fws {
        s.push_str(&format!("\n### {} — {} ({})\n", f.id, f.title, f.version));
        for c in &f.criteria {
            s.push_str(&format!("- `{}:{}` {}\n", f.id, c.id, c.title));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Requirement;

    #[test]
    fn frameworks_are_inputs() {
        let d = tempfile::tempdir().unwrap();
        let custom = d.path().join("acme.yaml");
        std::fs::write(&custom, "id: ACME\ntitle: Acme policy\nversion: '1'\nurl: ''\ncriteria:\n  - {id: P1, title: Encrypt}\n").unwrap();
        let (f, rest) = from_inputs(&[
            "framework:soc2".into(),
            "./repo".into(),
            custom.display().to_string(),
        ])
        .unwrap();
        assert_eq!(
            f.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            vec!["SOC2", "ACME"]
        );
        assert_eq!(
            rest,
            vec!["./repo".to_string(), custom.display().to_string()]
        );
        assert_eq!(from_inputs(&["framework:all".into()]).unwrap().0.len(), 7);
        assert!(from_inputs(&["framework:nope".into()]).is_err());
    }

    #[test]
    fn catalogs_parse() {
        let all = builtin();
        assert_eq!(all.len(), 7);
        assert!(all.iter().all(|f| !f.criteria.is_empty()));
        assert_eq!(select(&["slsa".into()]).len(), 1);
    }

    #[test]
    fn mapping_rules() {
        let soc2 = &select(&["SOC2".into()])[0];
        let c = |id: &str| soc2.criteria.iter().find(|c| c.id == id).unwrap().clone();
        assert!(covers(soc2, &c("CC8.1"), "SOC2:CC8.1"));
        assert!(covers(soc2, &c("CC5"), "soc2:CC5.2"));
        assert!(!covers(soc2, &c("CC6.1"), "SOC2:CC6.10"));
        let fed = &select(&["FedRAMP".into()])[0];
        let ac = fed.criteria.iter().find(|c| c.id == "AC").unwrap();
        assert!(covers(fed, ac, "FedRAMP:AC-2"));
        assert!(!covers(fed, ac, "SOC2:AC"));
    }

    #[test]
    fn unmapped_criteria_are_not_addressed() {
        let fws = select(&["SLSA".into()]);
        let model = ThreatModel {
            requirements: vec![Requirement {
                id: "R1".into(),
                text: "t".into(),
                mappings: vec!["SLSA:Build-L2".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let results = vec![RequirementResult {
            requirement: "R1".into(),
            text: "t".into(),
            result: "Failed".into(),
            reasons: vec![],
            findings: vec![],
            text_ja: None,
            reasons_ja: vec![],
        }];
        let e = evaluate(&fws, &model, &results);
        assert_eq!(
            e.iter().find(|r| r.criterion == "Build-L2").unwrap().result,
            "Failed"
        );
        assert_eq!(
            e.iter().find(|r| r.criterion == "Build-L3").unwrap().result,
            "Not Addressed"
        );
    }
}
