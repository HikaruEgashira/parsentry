//! System model and its intent, grounded in requirements engineering.
//!
//! * Zave & Jackson: a requirement R is met when the domain assumptions W and
//!   the machine's specification S together entail it (W ∧ S ⊢ R). A spec's
//!   `system` names the parts: `environment` actions and `assumptions` are W
//!   (what the world, including whoever supplies untrusted input, may do),
//!   `machine` actions and `controls` are S (what the code does, with the
//!   code location of each).
//! * Leveson's intent specifications: every element says *why* it exists. A
//!   requirement carries its `intent` (origin and rationale, the goal it
//!   refines); a control names the requirements it serves.
//!
//! The worker then tests the claimed intent instead of trusting it. For each
//! control and each assumption it model-checks a mutant with that operator
//! replaced by TRUE (the control removed, the assumption dropped):
//! * a control whose removal violates no property of the requirements it
//!   claims to serve does not do what its intent says (or the properties do
//!   not test it);
//! * a traced property that no mutation violates holds whatever the controls
//!   and assumptions are: it is vacuous — a restatement of the model, not a
//!   check of it.

use crate::model::{Expect, Source, ThreatModel};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SystemModel {
    #[serde(default)]
    pub actions: Vec<Action>,
    /// Domain assumptions (W): TLA+ operators the behaviour relies on.
    #[serde(default)]
    pub assumptions: Vec<Element>,
    /// Controls (part of S): TLA+ operators that guard machine actions.
    #[serde(default)]
    pub controls: Vec<Element>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Action {
    /// The TLA+ action operator.
    pub name: String,
    /// `machine` (the system under analysis) | `environment` (users, attackers, other systems, time).
    pub actor: String,
    #[serde(default)]
    pub description: String,
    /// Code that implements a machine action.
    #[serde(default)]
    pub locations: Vec<Source>,
    /// Inventory asset ids the action acts on or enters through.
    #[serde(default)]
    pub assets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Element {
    /// The TLA+ operator (a state predicate used in actions or in Init/Next).
    pub name: String,
    pub text: String,
    /// Requirement ids this element exists for (its intent).
    #[serde(default)]
    pub requirements: Vec<String>,
    #[serde(default)]
    pub locations: Vec<Source>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Intent {
    /// `documented` (stated in an input) | `framework` (a criterion of an input framework)
    /// | `inferred` (derived from what the system is).
    pub origin: String,
    /// Why the requirement exists: the goal or hazard it answers.
    pub rationale: String,
    /// Higher-level requirement ids this one refines.
    #[serde(default)]
    pub refines: Vec<String>,
}

pub const ORIGINS: &[&str] = &["documented", "framework", "inferred"];

/// Whether `module` defines operator `name` at the top level.
pub fn defines(module: &str, name: &str) -> bool {
    module.lines().any(|l| def_head(l, name))
}

fn def_head(line: &str, name: &str) -> bool {
    let Some(rest) = line.strip_prefix(name) else {
        return false;
    };
    let rest = rest.trim_start();
    let rest = if rest.starts_with('(') {
        match rest.find(')') {
            Some(i) => rest[i + 1..].trim_start(),
            None => return false,
        }
    } else {
        rest
    };
    rest.starts_with("==")
}

/// The module with the top-level definition of `name` replaced by `TRUE`
/// (parameters kept). None when the module does not define it.
pub fn mutate(module: &str, name: &str) -> Option<String> {
    let lines: Vec<&str> = module.lines().collect();
    let start = lines.iter().position(|l| def_head(l, name))?;
    let head = lines[start];
    let params = head[name.len()..].trim_start();
    let params = if params.starts_with('(') {
        &params[..=params.find(')')?]
    } else {
        ""
    };
    // The definition runs until the next line that starts in column 0 and is not a
    // continuation of a conjunction/disjunction list.
    let mut end = start + 1;
    while end < lines.len() {
        let l = lines[end];
        let top = !l.is_empty() && !l.starts_with(char::is_whitespace);
        if top && !l.starts_with("/\\") && !l.starts_with("\\/") {
            break;
        }
        end += 1;
    }
    let mut out: Vec<String> = lines[..start].iter().map(|s| s.to_string()).collect();
    out.push(format!("{name}{params} == TRUE"));
    out.extend(lines[end..].iter().map(|s| s.to_string()));
    Some(out.join("\n") + "\n")
}

/// Structural checks of the system models and intents. `inventory` (when the scan
/// has one) is used to require that every trust boundary is entered by an
/// environment action.
pub fn validate(
    m: &ThreatModel,
    model_dir: &Path,
    code: &[String],
    inventory: Option<&crate::inventory::Inventory>,
) -> Vec<String> {
    let mut e = Vec::new();
    let reqs: BTreeSet<&str> = m.requirements.iter().map(|r| r.id.as_str()).collect();
    for r in &m.requirements {
        match &r.intent {
            None => e.push(format!(
                "requirement {}: add intent {{origin, rationale}} — why it exists",
                r.id
            )),
            Some(i) => {
                if !ORIGINS.contains(&i.origin.as_str()) {
                    e.push(format!(
                        "requirement {}: intent.origin must be one of {}",
                        r.id,
                        ORIGINS.join("|")
                    ));
                }
                if i.rationale.trim().is_empty() {
                    e.push(format!("requirement {}: intent.rationale is empty", r.id));
                }
                if i.origin == "documented" && r.source.is_none() {
                    e.push(format!(
                        "requirement {}: a documented requirement needs its source",
                        r.id
                    ));
                }
                if i.origin == "framework" && r.mappings.is_empty() {
                    e.push(format!(
                        "requirement {}: a framework requirement needs the criteria in mappings",
                        r.id
                    ));
                }
                for p in &i.refines {
                    if p == &r.id || !reqs.contains(p.as_str()) {
                        e.push(format!(
                            "requirement {}: refines unknown requirement {p}",
                            r.id
                        ));
                    }
                }
            }
        }
    }
    let asset_ids: Option<BTreeSet<&str>> =
        inventory.map(|i| i.assets.iter().map(|a| a.id.as_str()).collect());
    let mut entered: BTreeSet<&str> = BTreeSet::new();
    for s in &m.specs {
        let Some(sys) = &s.system else {
            if s.level == "implementation" {
                e.push(format!(
                    "spec {}: an implementation module needs `system` (machine and environment actions, controls, assumptions)",
                    s.module
                ));
            }
            continue;
        };
        let text = std::fs::read_to_string(model_dir.join(&s.module)).unwrap_or_default();
        if !sys.actions.iter().any(|a| a.actor == "machine") {
            e.push(format!("spec {}: system has no machine action", s.module));
        }
        for a in &sys.actions {
            if !matches!(a.actor.as_str(), "machine" | "environment") {
                e.push(format!(
                    "spec {}: action {}: actor must be machine or environment",
                    s.module, a.name
                ));
            }
            if !defines(&text, &a.name) {
                e.push(format!(
                    "spec {}: action {} is not defined in the module",
                    s.module, a.name
                ));
            }
            if a.actor == "machine" && s.level == "implementation" && a.locations.is_empty() {
                e.push(format!(
                    "spec {}: machine action {} needs the code locations it models",
                    s.module, a.name
                ));
            }
            for id in &a.assets {
                if let Some(ids) = &asset_ids
                    && !ids.contains(id.as_str())
                {
                    e.push(format!(
                        "spec {}: action {}: unknown asset {id}",
                        s.module, a.name
                    ));
                }
                if a.actor == "environment" {
                    entered.insert(id.as_str());
                }
            }
        }
        for (kind, els) in [("control", &sys.controls), ("assumption", &sys.assumptions)] {
            for c in els.iter() {
                if !defines(&text, &c.name) {
                    e.push(format!(
                        "spec {}: {kind} {} is not defined in the module",
                        s.module, c.name
                    ));
                }
                if kind == "control" {
                    if c.requirements.is_empty() {
                        e.push(format!(
                            "spec {}: control {} names no requirement it serves",
                            s.module, c.name
                        ));
                    }
                    if s.level == "implementation" && c.locations.is_empty() {
                        e.push(format!(
                            "spec {}: control {} needs the code locations that enforce it",
                            s.module, c.name
                        ));
                    }
                }
                for r in &c.requirements {
                    if !reqs.contains(r.as_str()) {
                        e.push(format!(
                            "spec {}: {kind} {}: unknown requirement {r}",
                            s.module, c.name
                        ));
                    }
                }
            }
        }
    }
    if !code.is_empty()
        && !m
            .specs
            .iter()
            .any(|s| s.level == "implementation" && s.system.is_some())
    {
        e.push("the inputs contain code but no implementation spec has a system model".into());
    }
    if let Some(inv) = inventory {
        let missing: Vec<&str> = inv
            .assets
            .iter()
            .filter(|a| a.untrusted_input.handles && !entered.contains(a.id.as_str()))
            .map(|a| a.id.as_str())
            .collect();
        if !missing.is_empty() {
            e.push(format!(
                "these inventory assets accept untrusted input but no environment action enters through them: {}",
                missing.join(", ")
            ));
        }
    }
    e
}

/// One model check of a single traced property: the unmutated `baseline`, or a mutant
/// with one `control` / `assumption` replaced by TRUE.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Mutation {
    pub module: String,
    pub config: String,
    pub property: String,
    /// `baseline` | `control` | `assumption`
    pub kind: String,
    #[serde(default)]
    pub target: String,
    pub outcome: crate::tlc::Outcome,
    /// TLC found a behaviour violating the property (a deadlock does not count).
    pub violated: bool,
}

/// One planned check: (module, config, property, temporal, kind, target).
pub type Planned = (String, String, String, bool, String, String);

/// Per spec with a system model, per expect=pass config, per traced property in it:
/// a baseline, then one mutant per control and assumption.
pub fn plan(m: &ThreatModel, configs: &BTreeMap<String, String>) -> Vec<Planned> {
    let traced: BTreeSet<&str> = m
        .traceability
        .iter()
        .flat_map(|t| t.properties.iter().map(String::as_str))
        .collect();
    let mut v = Vec::new();
    for s in &m.specs {
        let Some(sys) = &s.system else { continue };
        if sys.controls.is_empty() && sys.assumptions.is_empty() {
            continue;
        }
        for mc in s.models.iter().filter(|mc| mc.expect == Expect::Pass) {
            let cfg = configs.get(&mc.config).map(String::as_str).unwrap_or("");
            let temporal = crate::tlc::temporal_names(cfg);
            for p in crate::tlc::config_properties(cfg)
                .into_iter()
                .filter(|p| traced.contains(p.as_str()))
            {
                let t = temporal.contains(&p);
                let mut push = |kind: &str, target: &str| {
                    v.push((
                        s.module.clone(),
                        mc.config.clone(),
                        p.clone(),
                        t,
                        kind.to_string(),
                        target.to_string(),
                    ))
                };
                push("baseline", "");
                for c in &sys.controls {
                    push("control", &c.name);
                }
                for a in &sys.assumptions {
                    push("assumption", &a.name);
                }
            }
        }
    }
    v
}

/// Findings from the mutants (see the module docs). Nothing is concluded for a
/// property whose baseline did not pass, or from a mutant that could not be checked.
pub fn findings(m: &ThreatModel, mutations: &[Mutation]) -> Vec<crate::findings::Finding> {
    use crate::findings::{Finding, SpecRef, rules};
    use crate::tlc::Outcome;
    let mut out = Vec::new();
    let traced: BTreeMap<&str, Vec<String>> = {
        let mut t: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for tr in &m.traceability {
            for p in &tr.properties {
                t.entry(p.as_str())
                    .or_default()
                    .push(tr.requirement.clone());
            }
        }
        t
    };
    let fp =
        |parts: &[&str]| crate::input::sha256(parts.join("\u{1f}").as_bytes())[..16].to_string();
    // (module, config, property) whose baseline passed.
    let held: Vec<&Mutation> = mutations
        .iter()
        .filter(|x| x.kind == "baseline" && x.outcome == Outcome::Pass)
        .collect();
    let mutants_of = |b: &Mutation| -> Vec<&Mutation> {
        mutations
            .iter()
            .filter(|x| {
                x.kind != "baseline"
                    && x.module == b.module
                    && x.config == b.config
                    && x.property == b.property
            })
            .collect()
    };
    let checked = |ms: &[&Mutation]| {
        ms.iter()
            .all(|x| matches!(x.outcome, Outcome::Pass | Outcome::Violation))
    };
    for b in &held {
        let ms = mutants_of(b);
        if ms.is_empty() || !checked(&ms) || ms.iter().any(|x| x.violated) {
            continue;
        }
        let p = &b.property;
        out.push(Finding {
            id: fp(&[rules::INTENT_VACUOUS, &b.module, &b.config, p]),
            rule: rules::INTENT_VACUOUS.into(),
            level: "warning".into(),
            title: format!("{p} holds without any control or assumption ({})", b.config),
            message: format!(
                "Removing each of the {} controls and assumptions of {} in turn never violated {p}. The property restates the model rather than testing the controls the requirement relies on (W ∧ S ⊢ R does not depend on S).",
                ms.len(),
                b.module
            ),
            ja: Some(crate::model::Ja {
                title: Some(format!("{p} は統制や前提なしでも成り立つ ({})", b.config)),
                message: Some(format!(
                    "{} の統制と前提を 1 つずつ外しても {p} は破れませんでした。性質はモデルを言い換えているだけで、要件が依存する統制を検査していません (W ∧ S ⊢ R が S に依存していない)。",
                    b.module
                )),
                ..Default::default()
            }),
            requirements: traced.get(p.as_str()).cloned().unwrap_or_default(),
            threats: vec![],
            known: None,
            spec: Some(SpecRef { module: b.module.clone(), config: b.config.clone(), property: Some(p.clone()) }),
            trace: vec![],
            location: None,
            cwe: vec![],
            assets: vec![],
        });
    }
    for s in &m.specs {
        let Some(sys) = &s.system else { continue };
        for c in &sys.controls {
            let serves = |p: &str| {
                traced
                    .get(p)
                    .is_some_and(|rs| rs.iter().any(|r| c.requirements.contains(r)))
            };
            let ms: Vec<&Mutation> = held
                .iter()
                .filter(|b| b.module == s.module && serves(&b.property))
                .flat_map(|b| mutants_of(b))
                .filter(|x| x.kind == "control" && x.target == c.name)
                .collect();
            if ms.is_empty() || !checked(&ms) || ms.iter().any(|x| x.violated) {
                continue;
            }
            out.push(Finding {
                id: fp(&[rules::INTENT_UNJUSTIFIED, &s.module, &c.name]),
                rule: rules::INTENT_UNJUSTIFIED.into(),
                level: "warning".into(),
                title: format!("Control {} is not needed by the requirements it claims to serve", c.name),
                message: format!(
                    "With {} removed from {}, no property of {} was violated. Either the control does not do what its intent says, or those requirements' properties do not test it.",
                    c.name,
                    s.module,
                    c.requirements.join(", ")
                ),
                ja: Some(crate::model::Ja {
                    title: Some(format!("統制 {} は宣言した要件に必要とされていない", c.name)),
                    message: Some(format!(
                        "{} から {} を外しても {} の性質は破れませんでした。統制が意図どおりに働いていないか、要件の性質がこの統制を検査していません。",
                        s.module,
                        c.name,
                        c.requirements.join(", ")
                    )),
                    ..Default::default()
                }),
                requirements: c.requirements.clone(),
                threats: vec![],
                known: None,
                spec: Some(SpecRef { module: s.module.clone(), config: String::new(), property: None }),
                trace: vec![],
                location: c.locations.first().map(|l| crate::findings::Location {
                    artifact: l.artifact.clone(),
                    line: l
                        .locator
                        .split(|ch: char| !ch.is_ascii_digit())
                        .find(|d| !d.is_empty())
                        .and_then(|d| d.parse().ok()),
                }),
                cwe: vec![],
                assets: vec![],
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "---- MODULE M ----\nEXTENDS Naturals\nVARIABLE x\nGuard == x < 3\nOk(n) ==\n    /\\ n > 0\n    /\\ x < 9\nInc == /\\ Guard\n       /\\ x' = x + 1\nInv == x <= 3\n====\n";

    #[test]
    fn finds_and_mutates_definitions() {
        assert!(defines(M, "Guard") && defines(M, "Ok") && !defines(M, "Gua"));
        let g = mutate(M, "Guard").unwrap();
        assert!(g.contains("Guard == TRUE\nOk(n) =="), "{g}");
        let o = mutate(M, "Ok").unwrap();
        assert!(o.contains("Ok(n) == TRUE\nInc =="), "{o}");
        assert!(!o.contains("n > 0"));
        assert!(mutate(M, "Nope").is_none());
    }
}
