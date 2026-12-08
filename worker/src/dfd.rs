//! Data flows for a model written without them (`flows.json`): one agent task names the flows between
//! the model's actors and assets so the DFD can be drawn. The model file itself stays as written.

use crate::model::{Flow, ThreatModel};
use std::path::Path;

/// Key of what the flows depend on: actors, assets and boundaries.
pub fn key(m: &ThreatModel) -> String {
    crate::scan::key_of(
        m.actors
            .iter()
            .map(|a| format!("actor {} {} {}", a.id, a.name, a.trust))
            .chain(
                m.assets
                    .iter()
                    .map(|a| format!("asset {} {} {}", a.id, a.name, a.description)),
            )
            .chain(
                m.boundaries
                    .iter()
                    .map(|b| format!("boundary {} {} {}", b.id, b.name, b.description)),
            ),
    )
}

/// Only flows whose ends and boundaries exist in the model.
pub fn clean(m: &ThreatModel, flows: Vec<Flow>) -> Vec<Flow> {
    let node =
        |id: &str| m.actors.iter().any(|a| a.id == id) || m.assets.iter().any(|a| a.id == id);
    flows
        .into_iter()
        .filter(|f| node(&f.from) && node(&f.to) && f.from != f.to)
        .map(|mut f| {
            f.crosses
                .retain(|b| m.boundaries.iter().any(|x| &x.id == b));
            f.data = f.data.chars().take(120).collect();
            f
        })
        .collect()
}

pub fn load(m: &ThreatModel, path: &Path) -> Vec<Flow> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .map(|f| clean(m, f))
        .unwrap_or_default()
}

pub fn prompt(m: &ThreatModel, out: &Path) -> String {
    let actors: Vec<String> = m
        .actors
        .iter()
        .map(|a| format!("- {} {} ({})", a.id, a.name, a.trust))
        .collect();
    let assets: Vec<String> = m
        .assets
        .iter()
        .map(|a| format!("- {} {} — {}", a.id, a.name, a.description))
        .collect();
    let bounds: Vec<String> = m
        .boundaries
        .iter()
        .map(|b| format!("- {} {} — {}", b.id, b.name, b.description))
        .collect();
    format!(
        "# Parsentry: data flows\n\n\
Name the data flows of this threat model for its data flow diagram: who or what sends which data to whom, \
between the actors and assets below. Each flow lists the trust boundaries it crosses. Use only these ids.\n\n\
Actors:\n{}\n\nAssets:\n{}\n\nTrust boundaries:\n{}\n\n\
Write {} as a JSON array:\n\n\
```json\n[{{ \"id\": \"F1\", \"from\": \"U1\", \"to\": \"A1\", \"data\": \"login with OTP\", \"crosses\": [\"B1\"] }}]\n```\n",
        actors.join("\n"),
        assets.join("\n"),
        bounds.join("\n"),
        out.display()
    )
}
