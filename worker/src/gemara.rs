//! Gemara v1.6.0: the bundled CUE schemas (Apache-2.0, `worker/schemas/gemara-v1.6.0`), input
//! ControlCatalogs, and validation with `cue vet`.
//!
//! Parsentry has no CUE evaluator of its own, so it does not keep a second copy of the
//! schema's rules: it writes the bundled files out and runs `cue` (PATH or `$PARSENTRY_CUE`).

use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const VERSION: &str = "1.6.0";

const FILES: &[(&str, &str)] = &[
    (
        "auditlog.cue",
        include_str!("../schemas/gemara-v1.6.0/auditlog.cue"),
    ),
    (
        "capabilitycatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/capabilitycatalog.cue"),
    ),
    (
        "collections.cue",
        include_str!("../schemas/gemara-v1.6.0/collections.cue"),
    ),
    (
        "controlcatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/controlcatalog.cue"),
    ),
    (
        "enforcementlog.cue",
        include_str!("../schemas/gemara-v1.6.0/enforcementlog.cue"),
    ),
    (
        "entities.cue",
        include_str!("../schemas/gemara-v1.6.0/entities.cue"),
    ),
    (
        "evaluationlog.cue",
        include_str!("../schemas/gemara-v1.6.0/evaluationlog.cue"),
    ),
    (
        "guidancecatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/guidancecatalog.cue"),
    ),
    (
        "lexicon.cue",
        include_str!("../schemas/gemara-v1.6.0/lexicon.cue"),
    ),
    (
        "mapping_inline.cue",
        include_str!("../schemas/gemara-v1.6.0/mapping_inline.cue"),
    ),
    (
        "mappingdocument.cue",
        include_str!("../schemas/gemara-v1.6.0/mappingdocument.cue"),
    ),
    (
        "metadata.cue",
        include_str!("../schemas/gemara-v1.6.0/metadata.cue"),
    ),
    (
        "policy.cue",
        include_str!("../schemas/gemara-v1.6.0/policy.cue"),
    ),
    (
        "principlecatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/principlecatalog.cue"),
    ),
    (
        "riskcatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/riskcatalog.cue"),
    ),
    (
        "threatcatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/threatcatalog.cue"),
    ),
    (
        "vectorcatalog.cue",
        include_str!("../schemas/gemara-v1.6.0/vectorcatalog.cue"),
    ),
];

/// The result of validating one document.
#[derive(Debug, PartialEq)]
pub enum Vet {
    Valid,
    Invalid(Vec<String>),
    /// `cue` could not run; the document was not validated.
    Unavailable(String),
}

fn cue() -> String {
    std::env::var("PARSENTRY_CUE").unwrap_or_else(|_| "cue".into())
}

/// The schema files, written once per version into the temp directory.
fn schema_dir() -> Result<PathBuf> {
    let digest = crate::input::sha256(
        FILES
            .iter()
            .map(|(n, t)| format!("{n}\n{t}"))
            .collect::<String>()
            .as_bytes(),
    );
    let dir = std::env::temp_dir().join(format!("parsentry-gemara-{VERSION}-{}", &digest[..12]));
    if !dir.join(".complete").is_file() {
        std::fs::create_dir_all(&dir)?;
        for (name, text) in FILES {
            std::fs::write(dir.join(name), text)?;
        }
        std::fs::write(dir.join(".complete"), "")?;
    }
    Ok(dir)
}

/// Validate a YAML or JSON document against a definition, e.g. `#EvaluationLog`.
pub fn vet(definition: &str, file: &Path) -> Vet {
    vet_with(&cue(), definition, file)
}

fn vet_with(cue: &str, definition: &str, file: &Path) -> Vet {
    let dir = match schema_dir() {
        Ok(d) => d,
        Err(e) => return Vet::Unavailable(format!("{e:#}")),
    };
    let mut cmd = Command::new(cue);
    cmd.args(["vet", "-c", "-d", definition]);
    for (name, _) in FILES {
        cmd.arg(dir.join(name));
    }
    match cmd.arg(file).output() {
        Err(e) => Vet::Unavailable(format!("{cue}: {e}")),
        Ok(o) if o.status.success() => Vet::Valid,
        Ok(o) => {
            let text =
                String::from_utf8_lossy(&o.stderr).replace(&*dir.to_string_lossy(), "gemara");
            let lines: Vec<String> = text
                .lines()
                .map(str::trim_end)
                .filter(|l| !l.trim().is_empty())
                .map(String::from)
                .collect();
            Vet::Invalid(if lines.is_empty() {
                vec![format!("cue vet exited with {}", o.status)]
            } else {
                lines
            })
        }
    }
}

/// What the EvaluationLog needs from an input ControlCatalog.
#[derive(Debug, Clone, PartialEq)]
pub struct Catalog {
    /// `metadata.id`: the mapping reference the evaluation points to.
    pub id: String,
    pub title: String,
    pub version: String,
    /// assessment requirement id → (control id, applicability).
    pub requirements: BTreeMap<String, (String, Vec<String>)>,
    /// The input artifact it was read from, and its sha256 (set by the scan).
    pub artifact: String,
    pub sha256: String,
}

/// Read a ControlCatalog (YAML or JSON). None when the document is not one.
pub fn catalog(path: &Path) -> Option<Catalog> {
    let text = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_yaml::from_str(&text).ok()?;
    if v["metadata"]["type"] != "ControlCatalog" {
        return None;
    }
    let s = |x: &serde_json::Value| x.as_str().map(String::from);
    let mut requirements = BTreeMap::new();
    for c in v["controls"].as_array().into_iter().flatten() {
        let Some(control) = s(&c["id"]) else { continue };
        for r in c["assessment-requirements"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(id) = s(&r["id"]) {
                let applicability = r["applicability"]
                    .as_array()
                    .map(|a| a.iter().filter_map(s).collect())
                    .unwrap_or_default();
                requirements.insert(id, (control.clone(), applicability));
            }
        }
    }
    Some(Catalog {
        id: s(&v["metadata"]["id"])?,
        title: s(&v["title"]).unwrap_or_default(),
        version: s(&v["metadata"]["version"]).unwrap_or_else(|| "unversioned".into()),
        requirements,
        artifact: String::new(),
        sha256: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue_available() -> bool {
        Command::new(cue())
            .arg("version")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    #[test]
    fn reads_the_example_catalog() {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/change-control/catalog.yaml");
        let c = catalog(&p).unwrap();
        assert_eq!(c.id, "example-change-control");
        assert_eq!(c.version, "1.0.0");
        assert_eq!(
            c.requirements["CC-01.02"],
            ("CC-01".to_string(), vec!["production".to_string()])
        );
        let d = tempfile::tempdir().unwrap();
        let other = d.path().join("x.yaml");
        std::fs::write(&other, "metadata: { type: Policy }\n").unwrap();
        assert!(catalog(&other).is_none());
    }

    #[test]
    fn vets_with_the_bundled_schema() {
        if !cue_available() {
            if std::env::var("CI").is_ok() {
                panic!("cue must be available in CI");
            }
            return;
        }
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/change-control/catalog.yaml");
        assert_eq!(vet("#ControlCatalog", &p), Vet::Valid);
        let d = tempfile::tempdir().unwrap();
        let bad = d.path().join("bad.yaml");
        std::fs::write(
            &bad,
            "title: x\nmetadata: { id: x, type: ControlCatalog }\n",
        )
        .unwrap();
        match vet("#ControlCatalog", &bad) {
            Vet::Invalid(e) => assert!(!e.is_empty()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn missing_cue_is_reported_not_passed() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x.yaml");
        std::fs::write(&f, "a: 1\n").unwrap();
        let missing = d.path().join("no-cue");
        let r = vet_with(missing.to_str().unwrap(), "#ControlCatalog", &f);
        assert!(matches!(r, Vet::Unavailable(_)), "{r:?}");
    }
}
