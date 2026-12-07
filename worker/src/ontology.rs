//! Discovery as an ontology: typed, tagged entities (repository, host, domain, url,
//! cloud-account, service, person, org, …) and relations between them (hosts, owns,
//! deploys-to, same-as, …), each relation carrying the source that asserted it and
//! its evidence. Discovery drafts are mirrored in; agents add the rest through the
//! CLI (`parsentry discover add | tag | link`), e.g. cloud accounts found from a skill.
//!
//! Grouping is derived, never stored: entities of one type with the same canonical
//! key are `same-as` (a GitHub repository and its local clone, one domain seen by two
//! sources); connected components and shared tags form the other groups. A group's
//! scan inputs take one input per identity, preferring a local checkout.

use crate::input;
use crate::store::Store;
use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Relations derived from the entities themselves; recomputed on every read.
pub const AUTO: &str = "auto";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Entity {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    pub source: String,
    pub key: String,
    pub input: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Relation {
    pub src: String,
    pub rel: String,
    pub dst: String,
    pub source: String,
    pub evidence: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Group {
    pub id: String,
    /// same-as | component | tag
    pub kind: String,
    pub label: String,
    pub members: Vec<String>,
    /// Scan inputs: one per identity, a local checkout before its remote.
    pub inputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Graph {
    pub nodes: Vec<Entity>,
    pub edges: Vec<Relation>,
    pub groups: Vec<Group>,
}

fn token(what: &str, s: &str) -> Result<String> {
    let t = s.trim().to_lowercase();
    if t.is_empty()
        || !t.starts_with(|c: char| c.is_ascii_lowercase())
        || !t
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.:/".contains(c))
    {
        bail!("{what} {s:?}: use lowercase letters, digits and - _ . : /");
    }
    Ok(t)
}

fn hostname(s: &str) -> Option<String> {
    let rest = s.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let host = host.split(':').next()?.trim_end_matches('.').to_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The canonical identity of a name of this type: equal keys are the same thing.
pub fn canonical(kind: &str, name: &str) -> String {
    let n = name.trim().trim_end_matches('/').to_lowercase();
    match kind {
        "repository" => {
            let n = n
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_start_matches("git@")
                .replacen("github.com:", "github.com/", 1)
                .trim_end_matches(".git")
                .to_string();
            let segs: Vec<&str> = n.split('/').collect();
            if segs.len() == 2 && !segs[0].contains('.') && !n.starts_with('/') {
                format!("github.com/{n}")
            } else {
                n
            }
        }
        "domain" | "host" => {
            let h = hostname(&n).unwrap_or(n);
            h.trim_end_matches('.')
                .trim_start_matches("www.")
                .to_string()
        }
        _ => n,
    }
}

fn entity_id(kind: &str, source: &str, name: &str) -> String {
    input::sha256(format!("{kind}\n{source}\n{}", name.trim()).as_bytes())[..12].to_string()
}

fn row(r: &rusqlite::Row) -> rusqlite::Result<Entity> {
    let tags: String = r.get(6)?;
    Ok(Entity {
        id: r.get(0)?,
        kind: r.get(1)?,
        name: r.get(2)?,
        source: r.get(3)?,
        key: r.get(4)?,
        input: r.get(5)?,
        tags: serde_json::from_str(&tags).unwrap_or_default(),
    })
}

const COLS: &str = "id, type, name, source, key, input, tags";

/// Add (or refresh) an entity; tags are merged. Returns its id.
pub fn add(
    store: &Store,
    kind: &str,
    name: &str,
    source: &str,
    tags: &[String],
    input: Option<&str>,
) -> Result<String> {
    upsert(store, kind, name, source, tags, input, None)
}

fn upsert(
    store: &Store,
    kind: &str,
    name: &str,
    source: &str,
    tags: &[String],
    input: Option<&str>,
    draft: Option<&str>,
) -> Result<String> {
    let kind = token("type", kind)?;
    let source = token("source", source)?;
    let name = name.trim();
    if name.is_empty() {
        bail!("an entity needs a name");
    }
    let id = entity_id(&kind, &source, name);
    let now = crate::scan::now_rfc3339();
    let c = store.c();
    let old: Option<String> = c
        .query_row(
            "SELECT tags FROM entities WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?;
    let mut all: BTreeSet<String> = old
        .and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok())
        .unwrap_or_default()
        .into_iter()
        .collect();
    for t in tags {
        all.insert(token("tag", t)?);
    }
    c.execute(
        "INSERT INTO entities (id, type, name, source, key, input, tags, draft, created, updated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT(id) DO UPDATE SET key = ?5, input = coalesce(?6, input), tags = ?7,
           draft = coalesce(?8, draft), updated = ?9",
        params![
            id,
            kind,
            name,
            source,
            canonical(&kind, name),
            input,
            serde_json::to_string(&all)?,
            draft,
            now
        ],
    )?;
    Ok(id)
}

/// The entity an argument names: its id, or a name (or key) only one entity has.
pub fn resolve(store: &Store, what: &str) -> Result<Entity> {
    let c = store.c();
    let mut st = c.prepare(&format!(
        "SELECT {COLS} FROM entities WHERE id = ?1 OR name = ?1 OR key = lower(?1) ORDER BY id = ?1 DESC"
    ))?;
    let hits: Vec<Entity> = st
        .query_map(params![what.trim()], row)?
        .collect::<std::result::Result<_, _>>()?;
    match hits.as_slice() {
        [] => bail!("no entity {what} (parsentry discover graph)"),
        [one, ..] if one.id == what.trim() => Ok(one.clone()),
        [one] => Ok(one.clone()),
        many => bail!(
            "{what} names {} entities; use an id: {}",
            many.len(),
            many.iter()
                .map(|e| format!("{} ({}, {})", e.id, e.kind, e.source))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub fn tag(store: &Store, what: &str, tags: &[String], remove: bool) -> Result<Entity> {
    let mut e = resolve(store, what)?;
    let mut set: BTreeSet<String> = e.tags.iter().cloned().collect();
    for t in tags {
        let t = token("tag", t)?;
        if remove {
            set.remove(&t);
        } else {
            set.insert(t);
        }
    }
    e.tags = set.into_iter().collect();
    store.c().execute(
        "UPDATE entities SET tags = ?2, updated = ?3 WHERE id = ?1",
        params![
            e.id,
            serde_json::to_string(&e.tags)?,
            crate::scan::now_rfc3339()
        ],
    )?;
    Ok(e)
}

pub fn link(
    store: &Store,
    a: &str,
    rel: &str,
    b: &str,
    source: &str,
    evidence: &str,
) -> Result<Relation> {
    let rel = token("relation", rel)?;
    let source = token("source", source)?;
    if source == AUTO {
        bail!("the source {AUTO} is reserved for derived relations");
    }
    if evidence.trim().is_empty() {
        bail!("a relation needs evidence (--evidence)");
    }
    let (a, b) = (resolve(store, a)?, resolve(store, b)?);
    if a.id == b.id {
        bail!("an entity does not relate to itself");
    }
    let r = Relation {
        src: a.id,
        rel,
        dst: b.id,
        source,
        evidence: evidence.trim().to_string(),
    };
    store.c().execute(
        "INSERT INTO relations (src, rel, dst, source, evidence, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(src, rel, dst) DO UPDATE SET source = ?4, evidence = ?5",
        params![r.src, r.rel, r.dst, r.source, r.evidence, crate::scan::now_rfc3339()],
    )?;
    Ok(r)
}

pub fn unlink(store: &Store, a: &str, rel: &str, b: &str) -> Result<usize> {
    let (a, b) = (resolve(store, a)?, resolve(store, b)?);
    Ok(store.c().execute(
        "DELETE FROM relations WHERE src = ?1 AND rel = ?2 AND dst = ?3 AND source != ?4",
        params![a.id, token("relation", rel)?, b.id, AUTO],
    )?)
}

/// Remove an entity and its relations.
pub fn remove(store: &Store, what: &str) -> Result<Entity> {
    let e = resolve(store, what)?;
    let c = store.c();
    c.execute(
        "DELETE FROM relations WHERE src = ?1 OR dst = ?1",
        params![e.id],
    )?;
    c.execute("DELETE FROM entities WHERE id = ?1", params![e.id])?;
    Ok(e)
}

/// Mirror the discovery drafts (not dismissed) as entities: a repository per GitHub or
/// local candidate with its owner, a url per network candidate with its domain. Draft
/// signals become tags. Entities of drafts that are gone or dismissed go.
pub fn sync_drafts(store: &Store) -> Result<()> {
    let drafts: Vec<(String, String, String, String, String)> = {
        let c = store.c();
        let mut st = c.prepare(
            "SELECT id, title, inputs, source, signals FROM drafts WHERE status != 'dismissed'",
        )?;
        st.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    let mut live = BTreeSet::new();
    for (id, title, inputs, source, signals) in &drafts {
        let inputs: Vec<String> = serde_json::from_str(inputs).unwrap_or_default();
        let Some(first) = inputs.first() else {
            continue;
        };
        let tags: Vec<String> =
            serde_json::from_str::<BTreeMap<String, serde_json::Value>>(signals)
                .unwrap_or_default()
                .into_keys()
                .filter(|t| token("tag", t).is_ok())
                .collect();
        let source = token("source", source).unwrap_or_else(|_| "discovery".into());
        let eid =
            if source == "network" || hostname(first).is_some() && !first.contains("github.com") {
                let e = upsert(store, "url", first, &source, &tags, Some(first), Some(id))?;
                if let Some(h) = hostname(first) {
                    live.insert(upsert(store, "domain", &h, &source, &[], None, Some(id))?);
                }
                e
            } else {
                let e = upsert(
                    store,
                    "repository",
                    title,
                    &source,
                    &tags,
                    Some(first),
                    Some(id),
                )?;
                let key = canonical("repository", title);
                if let Some(owner) = key
                    .strip_prefix("github.com/")
                    .and_then(|r| r.split('/').next())
                {
                    live.insert(upsert(
                        store,
                        "org",
                        &format!("github.com/{owner}"),
                        "github",
                        &[],
                        None,
                        Some(id),
                    )?);
                }
                e
            };
        live.insert(eid);
    }
    let c = store.c();
    let mirrored: Vec<String> = {
        let mut st = c.prepare("SELECT id FROM entities WHERE draft IS NOT NULL")?;
        st.query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?
    };
    for id in mirrored.iter().filter(|i| !live.contains(*i)) {
        c.execute(
            "DELETE FROM relations WHERE src = ?1 OR dst = ?1",
            params![id],
        )?;
        c.execute("DELETE FROM entities WHERE id = ?1", params![id])?;
    }
    Ok(())
}

/// Relations that follow from the entities: same-as for equal keys of one type, an
/// org owns the repositories under it, a domain hosts the hosts and urls under it.
pub fn derived(nodes: &[Entity]) -> Vec<Relation> {
    let mut out = Vec::new();
    let auto = |src: &str, rel: &str, dst: &str, evidence: String| Relation {
        src: src.into(),
        rel: rel.into(),
        dst: dst.into(),
        source: AUTO.into(),
        evidence,
    };
    let mut by_key: BTreeMap<(&str, &str), Vec<&Entity>> = BTreeMap::new();
    for e in nodes {
        by_key.entry((&e.kind, &e.key)).or_default().push(e);
    }
    for ((_, key), same) in &by_key {
        for e in same.iter().skip(1) {
            out.push(auto(
                &same[0].id,
                "same-as",
                &e.id,
                format!("same key {key} from {} and {}", same[0].source, e.source),
            ));
        }
    }
    // One representative per identity for the structural relations.
    let rep = |kind: &str, key: &str| by_key.get(&(kind, key)).map(|v| v[0].id.clone());
    for (kind, key) in by_key.keys() {
        match *kind {
            "repository" => {
                if let Some(owner) = key
                    .strip_prefix("github.com/")
                    .and_then(|r| r.split('/').next())
                {
                    let org = format!("github.com/{owner}");
                    if let (Some(o), Some(r)) = (rep("org", &org), rep(kind, key)) {
                        out.push(auto(&o, "owns", &r, format!("repository under {org}")));
                    }
                }
            }
            "url" | "host" => {
                let host = if *kind == "url" {
                    hostname(key)
                } else {
                    Some(key.to_string())
                };
                let Some(host) = host else { continue };
                // The most specific domain the host falls under.
                let dom = by_key
                    .keys()
                    .filter(|(k, d)| {
                        *k == "domain" && (host == *d || host.ends_with(&format!(".{d}")))
                    })
                    .max_by_key(|(_, d)| d.len());
                if let (Some((_, d)), Some(x)) = (dom, rep(kind, key))
                    && let Some(dm) = rep("domain", d)
                {
                    out.push(auto(&dm, "hosts", &x, format!("{host} is under {d}")));
                }
            }
            _ => {}
        }
    }
    out
}

struct Uf(Vec<usize>);
impl Uf {
    fn find(&mut self, i: usize) -> usize {
        let p = self.0[i];
        if p == i {
            return i;
        }
        let r = self.find(p);
        self.0[i] = r;
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[a.max(b)] = a.min(b);
        }
    }
}

fn sets(n: usize, pairs: impl Iterator<Item = (usize, usize)>) -> Vec<Vec<usize>> {
    let mut uf = Uf((0..n).collect());
    for (a, b) in pairs {
        uf.union(a, b);
    }
    let mut m: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..n {
        let r = uf.find(i);
        m.entry(r).or_default().push(i);
    }
    m.into_values().collect()
}

/// Nodes, stored and derived edges, and the groups over them.
pub fn build(nodes: Vec<Entity>, mut edges: Vec<Relation>) -> Graph {
    edges.extend(derived(&nodes));
    let idx: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.as_str(), i))
        .collect();
    let pair = |r: &Relation| Some((*idx.get(r.src.as_str())?, *idx.get(r.dst.as_str())?));
    let same = sets(
        nodes.len(),
        edges.iter().filter(|r| r.rel == "same-as").filter_map(pair),
    );
    let mut identity = vec![0; nodes.len()];
    for (g, s) in same.iter().enumerate() {
        for &i in s {
            identity[i] = g;
        }
    }
    // One input per identity: a local checkout before a remote.
    let inputs_of = |members: &[usize]| -> Vec<String> {
        let mut best: BTreeMap<usize, &Entity> = BTreeMap::new();
        for &i in members {
            let e = &nodes[i];
            if e.input.is_none() {
                continue;
            }
            let slot = best.entry(identity[i]).or_insert(e);
            if slot.source != "local" && e.source == "local" {
                *slot = e;
            }
        }
        let mut v: Vec<String> = best.into_values().filter_map(|e| e.input.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    let degree = |i: usize| {
        edges
            .iter()
            .filter(|r| r.src == nodes[i].id || r.dst == nodes[i].id)
            .count()
    };
    let mut groups = Vec::new();
    for s in same.iter().filter(|s| s.len() > 1) {
        let e = &nodes[s[0]];
        groups.push(Group {
            id: format!("same-as:{}:{}", e.kind, e.key),
            kind: "same-as".into(),
            label: e.key.clone(),
            members: s.iter().map(|&i| nodes[i].id.clone()).collect(),
            inputs: inputs_of(s),
        });
    }
    for s in sets(nodes.len(), edges.iter().filter_map(pair))
        .into_iter()
        .filter(|s| s.len() > 1)
    {
        // Named after its best-connected member; a component that is one identity is that group.
        if same.iter().any(|x| x == &s) {
            continue;
        }
        let hub = *s
            .iter()
            .max_by_key(|&&i| (degree(i), std::cmp::Reverse(i)))
            .unwrap();
        groups.push(Group {
            id: format!("component:{}", nodes[hub].id),
            kind: "component".into(),
            label: nodes[hub].name.clone(),
            members: s.iter().map(|&i| nodes[i].id.clone()).collect(),
            inputs: inputs_of(&s),
        });
    }
    let mut by_tag: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, e) in nodes.iter().enumerate() {
        for t in &e.tags {
            by_tag.entry(t).or_default().push(i);
        }
    }
    for (t, s) in by_tag.into_iter().filter(|(_, s)| s.len() > 1) {
        groups.push(Group {
            id: format!("tag:{t}"),
            kind: "tag".into(),
            label: t.to_string(),
            members: s.iter().map(|&i| nodes[i].id.clone()).collect(),
            inputs: inputs_of(&s),
        });
    }
    Graph {
        nodes,
        edges,
        groups,
    }
}

/// The whole graph, with the drafts mirrored in first.
pub fn graph(store: &Store) -> Result<Graph> {
    sync_drafts(store)?;
    let c = store.c();
    let nodes: Vec<Entity> = {
        let mut st = c.prepare(&format!(
            "SELECT {COLS} FROM entities ORDER BY type, name, source"
        ))?;
        st.query_map([], row)?
            .collect::<std::result::Result<_, _>>()?
    };
    let edges: Vec<Relation> = {
        let mut st = c.prepare(
            "SELECT src, rel, dst, source, evidence FROM relations ORDER BY src, rel, dst",
        )?;
        st.query_map([], |r| {
            Ok(Relation {
                src: r.get(0)?,
                rel: r.get(1)?,
                dst: r.get(2)?,
                source: r.get(3)?,
                evidence: r.get(4)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?
    };
    drop(c);
    Ok(build(nodes, edges))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("p.db")).unwrap();
        (d, s)
    }

    #[test]
    fn canonical_keys_meet_across_sources() {
        assert_eq!(canonical("repository", "Acme/Pay"), "github.com/acme/pay");
        assert_eq!(
            canonical("repository", "https://github.com/acme/pay.git"),
            "github.com/acme/pay"
        );
        assert_eq!(
            canonical("repository", "git@github.com:acme/pay.git"),
            "github.com/acme/pay"
        );
        assert_eq!(
            canonical("repository", "github.com/acme/pay/"),
            "github.com/acme/pay"
        );
        assert_eq!(
            canonical("domain", "https://www.Example.com/x"),
            "example.com"
        );
        assert_eq!(canonical("host", "api.example.com."), "api.example.com");
    }

    #[test]
    fn add_tag_link_and_resolve() {
        let (_d, s) = store();
        let a = add(
            &s,
            "cloud-account",
            "123456789012",
            "aws",
            &["prod".into()],
            None,
        )
        .unwrap();
        let b = add(&s, "service", "payments-api", "aws", &[], None).unwrap();
        // Adding again merges tags rather than duplicating the entity.
        assert_eq!(
            add(
                &s,
                "cloud-account",
                "123456789012",
                "aws",
                &["pci".into()],
                None
            )
            .unwrap(),
            a
        );
        assert_eq!(
            resolve(&s, "123456789012").unwrap().tags,
            vec!["pci", "prod"]
        );
        let e = tag(&s, "payments-api", &["pci".into()], false).unwrap();
        assert_eq!(e.tags, vec!["pci"]);
        assert!(link(&s, &b, "deploys-to", &a, "agent", " ").is_err());
        assert!(link(&s, &b, "deploys-to", &a, AUTO, "x").is_err());
        let r = link(
            &s,
            "payments-api",
            "deploys-to",
            &a,
            "agent",
            "task definition in the account",
        )
        .unwrap();
        assert_eq!((r.src.as_str(), r.dst.as_str()), (b.as_str(), a.as_str()));
        assert!(add(&s, "Bad Type", "x", "agent", &[], None).is_err());
        assert!(resolve(&s, "nothing").is_err());
        let g = graph(&s).unwrap();
        assert!(
            g.groups
                .iter()
                .any(|g| g.kind == "tag" && g.label == "pci" && g.members.len() == 2)
        );
        assert!(
            g.groups
                .iter()
                .any(|g| g.kind == "component" && g.members.len() == 2)
        );
        assert_eq!(unlink(&s, &b, "deploys-to", &a).unwrap(), 1);
        remove(&s, &a).unwrap();
        assert_eq!(graph(&s).unwrap().nodes.len(), 1);
    }

    #[test]
    fn a_clone_and_its_remote_group_and_scan_once_from_the_clone() {
        let (_d, s) = store();
        let cand = |title: &str, input: &str, source: &str| crate::discover::Candidate {
            title: title.into(),
            inputs: vec![input.into()],
            source: source.into(),
            score: 50,
            signals: [("iac".to_string(), vec!["main.tf".to_string()])].into(),
            reason: String::new(),
            scope: None,
            explicit: false,
        };
        crate::discover::save(
            &s,
            &[
                cand("acme/pay", "acme/pay", "github"),
                cand("github.com/acme/pay", "/src/github.com/acme/pay", "local"),
                cand("acme/web", "acme/web", "github"),
                cand("example.com", "https://api.example.com/", "network"),
            ],
        )
        .unwrap();
        add(&s, "domain", "https://api.example.com", "agent", &[], None).unwrap();
        let g = graph(&s).unwrap();
        let same: Vec<_> = g.groups.iter().filter(|g| g.kind == "same-as").collect();
        let pay = same
            .iter()
            .find(|g| g.label == "github.com/acme/pay")
            .unwrap();
        assert_eq!(pay.inputs, vec!["/src/github.com/acme/pay"]);
        assert!(same.iter().any(|g| g.label == "api.example.com"));
        // The org owns both repositories: one component, scanned once per repository.
        let comp = g
            .groups
            .iter()
            .find(|g| g.kind == "component" && g.inputs.len() == 2)
            .unwrap();
        assert_eq!(comp.inputs, vec!["/src/github.com/acme/pay", "acme/web"]);
        assert!(g.edges.iter().any(|r| r.rel == "hosts" && r.source == AUTO));
        let iac = g.groups.iter().find(|g| g.id == "tag:iac").unwrap();
        assert_eq!(iac.members.len(), 4);
        // Dismissing a draft takes its mirrored entities away.
        s.c()
            .execute(
                "UPDATE drafts SET status = 'dismissed' WHERE title = 'acme/web'",
                [],
            )
            .unwrap();
        let g = graph(&s).unwrap();
        assert!(!g.nodes.iter().any(|e| e.name == "acme/web"));
    }
}
