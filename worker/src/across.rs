//! Results across scans: every scan's findings in one list, the same finding (by its stable
//! fingerprint) merged with the scans it appeared in, and each requirement's result over time.
//! `web/src/server.ts` (`crossScan`) follows the same rules for the screen.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// One finished scan's results, as read from its work directory and the store.
pub struct ScanResults {
    pub id: String,
    /// The scan's inputs: scans of the same inputs are the same target.
    pub target: String,
    pub at: String,
    pub findings: Value,
    pub evaluation: Value,
    /// fingerprint -> triage verdict (confirmed | false_positive).
    pub verdicts: BTreeMap<String, String>,
}

/// `scans` in any order. A finding is `open` while the latest scan of one of its targets still
/// reports it, `resolved` otherwise; the verdict is the latest triage across its scans.
pub fn cross_scan(scans: &[ScanResults]) -> Value {
    let mut order: Vec<&ScanResults> = scans.iter().collect();
    order.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
    let mut latest: BTreeMap<&str, &str> = BTreeMap::new();
    for s in &order {
        latest.insert(&s.target, &s.id);
    }
    let mut findings: BTreeMap<String, Value> = BTreeMap::new();
    let mut reqs: BTreeMap<(String, String), Value> = BTreeMap::new();
    for s in &order {
        for f in s.findings.as_array().into_iter().flatten() {
            let Some(id) = f["id"].as_str() else { continue };
            let e = findings.entry(id.to_string()).or_insert_with(
                || json!({ "first_seen": s.at, "scans": [], "targets": [], "verdict": null }),
            );
            let mut merged = f.clone();
            for k in ["first_seen", "scans", "targets", "verdict"] {
                merged[k] = e[k].take();
            }
            merged["last_seen"] = json!(s.at);
            merged["scans"].as_array_mut().unwrap().push(json!(s.id));
            let ts = merged["targets"].as_array_mut().unwrap();
            if !ts.iter().any(|t| t == &json!(s.target)) {
                ts.push(json!(s.target));
            }
            if let Some(v) = s.verdicts.get(id) {
                merged["verdict"] = json!(v);
            }
            *e = merged;
        }
        for r in s.evaluation.as_array().into_iter().flatten() {
            let Some(rid) = r["requirement"].as_str() else {
                continue;
            };
            let e = reqs
                .entry((s.target.clone(), rid.to_string()))
                .or_insert_with(
                    || json!({ "target": s.target, "requirement": rid, "history": [] }),
                );
            e["text"] = r["text"].clone();
            e["result"] = r["result"].clone();
            e["scan"] = json!(s.id);
            e["history"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "scan": s.id, "at": s.at, "result": r["result"] }));
        }
    }
    let findings: Vec<Value> = findings
        .into_values()
        .map(|mut f| {
            let open = f["scans"]
                .as_array()
                .unwrap()
                .iter()
                .any(|id| latest.values().any(|l| id.as_str() == Some(l)));
            f["status"] = json!(if open { "open" } else { "resolved" });
            f
        })
        .collect();
    json!({
        "scans": order.iter().map(|s| json!({ "id": s.id, "target": s.target, "at": s.at })).collect::<Vec<_>>(),
        "findings": findings,
        "requirements": reqs.into_values().collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(id: &str, target: &str, at: &str, f: &[&str], r: &str) -> ScanResults {
        ScanResults {
            id: id.into(),
            target: target.into(),
            at: at.into(),
            findings: Value::Array(
                f.iter()
                    .map(|i| json!({ "id": i, "rule": "spec/property-violated", "level": "error" }))
                    .collect(),
            ),
            evaluation: json!([{ "requirement": "R1", "text": "t", "result": r }]),
            verdicts: BTreeMap::new(),
        }
    }

    #[test]
    fn merges_by_fingerprint_and_tracks_requirements() {
        let mut b = scan("b", "x", "2026-01-02", &["f1"], "Passed");
        b.verdicts.insert("f1".into(), "confirmed".into());
        let v = cross_scan(&[
            b,
            scan("a", "x", "2026-01-01", &["f1", "f2"], "Failed"),
            scan("c", "y", "2026-01-03", &["f2"], "Failed"),
        ]);
        let f = v["findings"].as_array().unwrap();
        assert_eq!(f.len(), 2, "one entry per fingerprint");
        assert_eq!(f[0]["scans"], json!(["a", "b"]));
        assert_eq!(f[0]["status"], "open");
        assert_eq!(f[0]["verdict"], "confirmed");
        assert_eq!(f[0]["first_seen"], "2026-01-01");
        assert_eq!(f[0]["last_seen"], "2026-01-02");
        // f2 left target x but is still reported by y's latest scan.
        assert_eq!(f[1]["targets"], json!(["x", "y"]));
        assert_eq!(f[1]["status"], "open");
        let r = v["requirements"].as_array().unwrap();
        assert_eq!(r[0]["target"], "x");
        assert_eq!(r[0]["result"], "Passed");
        assert_eq!(r[0]["history"].as_array().unwrap().len(), 2);
        assert_eq!(r[0]["history"][0]["result"], "Failed");
        let v = cross_scan(&[
            scan("a", "x", "1", &["f1"], "Failed"),
            scan("b", "x", "2", &[], "Passed"),
        ]);
        assert_eq!(v["findings"][0]["status"], "resolved");
    }
}
