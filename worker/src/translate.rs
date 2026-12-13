//! Japanese for every human-readable string a scan produces.
//!
//! Agents are asked to write `ja` beside their English text, but they miss some,
//! and requirement texts quoted from English controls, evaluation reasons and
//! asset evidence have no `ja` of their own. Before the report, every English
//! string still lacking Japanese goes to one translation task; the answers are
//! kept in `translations.json` (English → Japanese) and applied to the model,
//! findings and evaluation.

use crate::findings::{Finding, RequirementResult};
use crate::model::{Ja, ThreatModel};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub type Tr = BTreeMap<String, String>;

pub fn load(path: &Path) -> Tr {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn has_japanese(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c as u32, 0x3040..=0x30ff | 0x4e00..=0x9fff))
}

/// English strings that have no Japanese yet.
pub fn needed(
    model: &ThreatModel,
    findings: &[Finding],
    results: &[RequirementResult],
    extra: &[&str],
    tr: &Tr,
) -> Vec<String> {
    let mut out = BTreeSet::new();
    let mut want = |s: &str, have: bool| {
        let s = s.trim();
        if !have && !s.is_empty() && !has_japanese(s) && !tr.contains_key(s) {
            out.insert(s.to_string());
        }
    };
    let ja = model.ja.as_ref();
    want(
        &model.summary,
        ja.and_then(|j| j.summary.as_ref()).is_some(),
    );
    for q in &model.requirements {
        want(
            &q.text,
            q.ja.as_ref().and_then(|j| j.text.as_ref()).is_some(),
        );
    }
    for t in &model.threats {
        let j = t.ja.as_ref();
        want(&t.title, j.and_then(|j| j.title.as_ref()).is_some());
        want(
            &t.description,
            j.and_then(|j| j.description.as_ref()).is_some(),
        );
    }
    for f in findings {
        let j = f.ja.as_ref();
        want(&f.title, j.and_then(|j| j.title.as_ref()).is_some());
        want(&f.message, j.and_then(|j| j.message.as_ref()).is_some());
    }
    for s in extra {
        want(s, false);
    }
    for r in results {
        for x in &r.reasons {
            // reasons that are finding titles are covered above
            want(
                x,
                findings.iter().any(|f| {
                    &f.title == x && f.ja.as_ref().and_then(|j| j.title.as_ref()).is_some()
                }),
            );
        }
    }
    out.into_iter().collect()
}

pub fn prompt(strings: &[String], out: &Path) -> String {
    let skeleton: BTreeMap<&str, &str> = strings.iter().map(|s| (s.as_str(), "")).collect();
    format!(
        "# Translate a security report into Japanese\n\n\
Translate every key of the JSON object below into natural, precise Japanese for a security \
audience, and write the completed object (same keys, Japanese values) to `{}`. Keep ids, property \
names, file paths, code, commands and configuration keys untranslated. Do not drop or add keys. \
This is a pure translation task: the strings are complete as given, nothing needs to be verified \
or looked up, and an empty file is a failure. Write the whole object in one step (for example \
`cat > <file> <<'JSON' … JSON`), then stop; do not run parsentry yourself.\n\n```json\n{}\n```\n",
        out.display(),
        serde_json::to_string_pretty(&skeleton).unwrap_or_default()
    )
}

pub fn get(tr: &Tr, s: &str) -> Option<String> {
    tr.get(s.trim()).filter(|v| !v.trim().is_empty()).cloned()
}

/// Fill missing `ja` on findings from the translations.
pub fn apply_findings(findings: &mut [Finding], tr: &Tr) {
    for f in findings {
        let j = f.ja.get_or_insert_with(Ja::default);
        if j.title.is_none() {
            j.title = get(tr, &f.title);
        }
        if j.message.is_none() {
            j.message = get(tr, &f.message);
        }
        if j.title.is_none() && j.message.is_none() {
            f.ja = None;
        }
    }
}

/// Fill the Japanese requirement text and reasons of each result.
pub fn apply_results(
    results: &mut [RequirementResult],
    model: &ThreatModel,
    findings: &[Finding],
    tr: &Tr,
) {
    for r in results {
        r.text_ja = model
            .requirement(&r.requirement)
            .and_then(|q| q.ja.as_ref().and_then(|j| j.text.clone()))
            .or_else(|| get(tr, &r.text));
        r.reasons_ja = r
            .reasons
            .iter()
            .map(|x| {
                findings
                    .iter()
                    .find(|f| &f.title == x)
                    .and_then(|f| f.ja.as_ref().and_then(|j| j.title.clone()))
                    .or_else(|| get(tr, x))
                    .unwrap_or_else(|| x.clone())
            })
            .collect();
    }
}

/// The model with Japanese in its main fields, for the Japanese report.
pub fn japanese_model(m: &ThreatModel, tr: &Tr) -> ThreatModel {
    let mut m = m.clone();
    if let Some(s) =
        m.ja.as_ref()
            .and_then(|j| j.summary.clone())
            .or_else(|| get(tr, &m.summary))
    {
        m.summary = s;
    }
    for q in &mut m.requirements {
        if let Some(x) =
            q.ja.as_ref()
                .and_then(|j| j.text.clone())
                .or_else(|| get(tr, &q.text))
        {
            q.text = x;
        }
    }
    for t in &mut m.threats {
        let j = t.ja.clone().unwrap_or_default();
        if let Some(x) = j.title.or_else(|| get(tr, &t.title)) {
            t.title = x;
        }
        if let Some(x) = j.description.or_else(|| get(tr, &t.description)) {
            t.description = x;
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_untranslated_english_is_needed() {
        let m = ThreatModel {
            system: "s".into(),
            summary: "already".into(),
            ja: Some(Ja {
                summary: Some("済み".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut tr = Tr::new();
        let f = |t: &str| Finding {
            known: None,
            id: t.into(),
            rule: "r".into(),
            level: "error".into(),
            title: t.into(),
            message: "日本語の本文".into(),
            requirements: vec![],
            threats: vec![],
            spec: None,
            trace: vec![],
            location: None,
            cwe: vec![],
            assets: vec![],
            ja: None,
        };
        let fs = vec![f("deploy bypasses checks"), f("known")];
        tr.insert("known".into(), "既知".into());
        assert_eq!(
            needed(&m, &fs, &[], &[], &tr),
            vec!["deploy bypasses checks".to_string()]
        );
        let mut fs = fs;
        apply_findings(&mut fs, &tr);
        assert_eq!(fs[1].ja.as_ref().unwrap().title.as_deref(), Some("既知"));
        assert!(fs[0].ja.is_none());
    }
}
