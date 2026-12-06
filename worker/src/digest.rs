//! `parsentry digest`: the facts of one scan, condensed for an agent to write a
//! one-screen summary from. The digest is deterministic; the summary is not —
//! the calling agent (the skill) reads this, judges what matters, and writes
//! `summary.<lang>.md` next to the scan's other outputs, where the screen shows it.

use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

const TOP: usize = 12;

fn read(dir: &Path, f: &str) -> Value {
    std::fs::read_to_string(dir.join(f))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn rank(l: &str) -> u8 {
    match l {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    }
}

pub fn digest(dir: &Path, lang: &str) -> Result<Value> {
    let ja = lang == "ja";
    let local = |v: &Value, k: &str, ja_key: &str| -> Value {
        if ja {
            for x in [&v[ja_key], &v["ja"][k]] {
                if !x.is_null() && x.as_array().is_none_or(|a| !a.is_empty()) {
                    return x.clone();
                }
            }
        }
        v[k].clone()
    };
    let model = read(dir, "model/threat-model.json");
    let findings = read(dir, "findings.json")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let eval = read(dir, "evaluation.json")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let assets = read(dir, "assets.json")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let check = read(dir, "check.json");

    let mut tally: BTreeMap<String, usize> = BTreeMap::new();
    for r in &eval {
        *tally
            .entry(r["result"].as_str().unwrap_or("").into())
            .or_default() += 1;
    }
    let per_req = |id: &str| -> Value {
        let mut c = [0usize; 3];
        for f in &findings {
            if f["requirements"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x == id))
            {
                c[rank(f["level"].as_str().unwrap_or("note")) as usize] += 1;
            }
        }
        json!({"error": c[0], "warning": c[1], "note": c[2]})
    };
    let requirements: Vec<Value> = eval
        .iter()
        .map(|r| {
            let id = r["requirement"].as_str().unwrap_or("");
            json!({
                "id": id,
                "result": r["result"],
                "text": local(r, "text", "text_ja"),
                "reasons": local(r, "reasons", "reasons_ja"),
                "findings": per_req(id),
            })
        })
        .collect();

    let mut sorted = findings.clone();
    sorted.sort_by_key(|f| rank(f["level"].as_str().unwrap_or("note")));
    let top: Vec<Value> = sorted
        .iter()
        .filter(|f| f["level"] == "error")
        .take(TOP)
        .map(|f| {
            json!({
                "id": f["id"], "rule": f["rule"], "level": f["level"],
                "title": local(f, "title", ""),
                "requirements": f["requirements"],
                "location": f["location"],
                "trace_steps": f["trace"].as_array().map(|t| t.len()).unwrap_or(0),
            })
        })
        .collect();
    let mut levels = [0usize; 3];
    for f in &findings {
        levels[rank(f["level"].as_str().unwrap_or("note")) as usize] += 1;
    }

    let tlc: Vec<Value> = check["runs"]
        .as_array()
        .map(|rs| {
            rs.iter()
                .map(|r| {
                    json!({
                        "config": r["config"], "level": r["level"], "expect": r["expect"],
                        "outcome": r["result"]["outcome"], "violated": r["result"]["violated"],
                        // A negative control is meant to fail; only a surprise is news.
                        "as_expected": r["expect"] == r["result"]["outcome"],
                        "trace_steps": r["result"]["trace"].as_array().map(|t| t.len()).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let failing_assets: Vec<Value> = assets
        .iter()
        .filter(|a| a["result"] == "Failed")
        .map(|a| json!({"name": a["asset"]["name"], "kind": a["asset"]["kind"]}))
        .collect();

    // Stages as the scan walked them; costs live in the local store, not the workdir.
    let mut stages: Vec<Value> = Vec::new();
    if let Ok(runs) = crate::store::Store::open_default().and_then(|s| s.runs_of(dir)) {
        let mut by: Vec<(String, Vec<_>)> = Vec::new();
        for r in runs {
            match by.iter_mut().find(|(p, _)| *p == r.1) {
                Some((_, v)) => v.push(r),
                None => by.push((r.1.clone(), vec![r])),
            }
        }
        for (phase, rs) in by {
            stages.push(json!({
                "phase": phase,
                "started": rs[0].2,
                "runs": rs.len(),
                "failed": rs.iter().filter(|r| r.4 != "ok").count(),
                "seconds": rs.iter().filter_map(|r| r.3).sum::<i64>() / 1000,
                "cost_usd": (rs.iter().filter_map(|r| r.5).sum::<f64>() * 100.0).round() / 100.0,
                "tasks": rs.iter().map(|r| r.0.clone()).collect::<std::collections::BTreeSet<_>>(),
            }));
        }
    }

    let out = format!("summary.{lang}.md");
    Ok(json!({
        "system": model["system"],
        "workdir": dir.display().to_string(),
        "language": lang,
        "requirements_tally": tally,
        "requirements": requirements,
        "findings_total": findings.len(),
        "findings_by_level": {"error": levels[0], "warning": levels[1], "note": levels[2]},
        "top_errors": top,
        "threats": model["threats"].as_array().map(|ts| ts.iter().map(|t| json!({
            "id": t["id"], "severity": t["severity"], "title": local(t, "title", ""),
        })).collect::<Vec<_>>()).unwrap_or_default(),
        "assets_total": assets.len(),
        "assets_failing": failing_assets,
        "tlc": tlc,
        "stages": stages,
        "write_summary_to": dir.join(&out).display().to_string(),
        "summary_guide": GUIDE,
    }))
}

const GUIDE: &str = "Write one screen (at most ~30 lines) of Markdown in the digest's language. \
Start with a single-sentence verdict that names the system and the result. \
Then '## Key risks': 3-5 bullets, each one broken requirement in plain words, why it matters, the evidence (file or TLC property), and the fix. \
Then '## What was explored': one line per stage with what it produced. \
Then '## Next': 1-3 concrete actions. \
Judge what matters; do not list every finding. Use requirement and finding ids so a reader can look them up.";
