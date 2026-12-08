//! parsentry v4 — spec-driven threat modeling scanner.

mod across;
mod active;
mod attack;
mod audit;
mod dfd;
mod discover;
mod events;
mod findings;
mod frameworks;
mod gemara;
mod harness;
mod honeytoken;
mod input;
mod inventory;
mod mcp;
mod model;
mod net;
mod ontology;
mod prompt;
mod report;
mod sandbox;
mod scan;
mod scope;
mod store;
mod tlc;
mod translate;
mod verify;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(
    name = "parsentry",
    version,
    about = "Spec-driven threat modeling: any input → TLA+ threat model → model-checked risks"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum PathOp {
    /// Add a node (or update its label/state) and link it from another node.
    Add {
        #[arg(long)]
        scan: Option<String>,
        #[arg(long, env = "PARSENTRY_TASK")]
        task: Option<String>,
        /// Short stable id, unique within the scan (reuse it to update the node).
        #[arg(long)]
        id: String,
        /// goal | intent | fact | finding | hint
        #[arg(long)]
        kind: String,
        /// One line.
        #[arg(long)]
        label: String,
        /// Node it came from (default: this task's node, else the current phase).
        #[arg(long)]
        from: Option<String>,
        /// spawns | yields | proves | derived_from
        #[arg(long, default_value = "spawns")]
        rel: String,
        /// open | confirmed | dismissed | done
        #[arg(long)]
        state: Option<String>,
        #[arg(long)]
        note: Option<String>,
    },
    /// Link two existing nodes.
    Link {
        #[arg(long)]
        scan: Option<String>,
        from: String,
        to: String,
        #[arg(long, default_value = "spawns")]
        rel: String,
    },
    /// Print the path so far (ids to link to and reuse).
    Show {
        #[arg(long)]
        scan: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

const NODE_KINDS: &[&str] = &["goal", "intent", "fact", "finding", "hint"];
const RELS: &[&str] = &["spawns", "yields", "proves", "derived_from", "next"];
const BROADCAST_KINDS: &[&str] = &["intent", "fact", "hint", "decision", "question"];

/// The scan a broadcast or path call is about: --scan, else the environment the harness sets.
fn scan_of(st: &store::Store, scan: Option<String>) -> Result<String> {
    let arg = scan
        .or_else(|| std::env::var("PARSENTRY_SCAN").ok())
        .or_else(|| std::env::var("PARSENTRY_WORKDIR").ok())
        .ok_or_else(|| anyhow::anyhow!("which scan? pass --scan <id|workdir>"))?;
    st.scan_id(&arg)
}

fn record(
    st: &store::Store,
    scan: &str,
    task: Option<&str>,
    kind: &str,
    tool: &str,
    summary: String,
) -> Result<()> {
    st.activity(
        scan,
        store::Activity {
            task,
            run: None,
            kind,
            tool: Some(tool),
            tool_use_id: None,
            is_error: false,
            summary,
            detail: None,
        },
    )?;
    Ok(())
}

#[derive(Subcommand)]
enum DiscoverOp {
    /// Add (or refresh) an entity: a repository, host, domain, url, cloud-account,
    /// service, person, org… Prints its id. Tags merge with the ones it has.
    Add {
        #[arg(long = "type")]
        kind: String,
        #[arg(long)]
        name: String,
        /// Who found it: local, github, network, aws, agent…
        #[arg(long, default_value = "agent")]
        source: String,
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// The scan input it stands for (a path, owner/repo or URL), if it can be scanned.
        #[arg(long)]
        input: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Tag an entity (id or a name only it has).
    Tag {
        entity: String,
        #[arg(required = true)]
        tags: Vec<String>,
        #[arg(long)]
        remove: bool,
    },
    /// Relate two entities: `<a> <rel> <b>` (hosts, owns, deploys-to, same-as…).
    Link {
        a: String,
        rel: String,
        b: String,
        /// What shows the relation (a record, a file, a command's output).
        #[arg(long, required = true)]
        evidence: String,
        #[arg(long, default_value = "agent")]
        source: String,
    },
    /// Remove a relation added with `link`.
    Unlink { a: String, rel: String, b: String },
    /// Remove an entity and its relations.
    Rm { entity: String },
    /// Print the entities, relations and the groups derived from them.
    Graph {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ScopeOp {
    /// List the scopes in force (scopes.yaml, or the defaults) and when each was discovered.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Validate a scopes file (default: $PARSENTRY_HOME/scopes.yaml).
    Check { file: Option<PathBuf> },
    /// Write a commented scopes.yaml with the defaults, to edit. Never overwrites.
    Init,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a scan. By default print the next phase's prompt for the calling agent
    /// (agent-skill mode). With --harness, drive the local harness pool until complete.
    Scan {
        /// Inputs: paths (files or directories), owner/repo, git URLs, and frameworks to
        /// evaluate against — `framework:SOC2` (built-ins: SOC2, ISO42001, FedRAMP, SLSA, SCS,
        /// NIST-800-207, METI-SMS, or `framework:all`) or a framework catalog YAML file. Mix freely.
        #[arg(required_unless_present = "model")]
        inputs: Vec<String>,
        /// A hand-written threat model: a directory with `threat-model.json` and the TLA+
        /// modules and configs it names. It is the fixed input — validated and model-checked,
        /// never written or repaired by an agent (no inventory, model, fix or translate phase).
        #[arg(long, value_name = "DIR")]
        model: Option<PathBuf>,
        /// Results of deterministic checks from CI: `terraform test -json` output, or a JSON
        /// object `{ "<check id>": "pass" | "fail" }`. Repeatable.
        #[arg(long, value_name = "FILE")]
        check_results: Vec<PathBuf>,
        /// Work directory holding the scan state (default: user cache dir).
        #[arg(long, env = "PARSENTRY_WORKDIR")]
        workdir: Option<PathBuf>,
        /// Drive the local harnesses ($PARSENTRY_HOME/harness.yaml, or claude / codex on PATH).
        #[arg(long)]
        harness: bool,
        /// Ad-hoc harness command that reads a prompt on stdin (implies --harness).
        #[arg(long, env = "PARSENTRY_AGENT")]
        agent: Option<String>,
        /// Parallel agent processes for conformance reviews.
        #[arg(long, default_value_t = 4)]
        jobs: usize,
        /// Maximum agent rounds before giving up (review and audit loops add rounds).
        #[arg(long, default_value_t = 30)]
        max_rounds: u32,
        /// Download the pinned tla2tools.jar if it is not cached.
        #[arg(long)]
        fetch_tlc: bool,
        /// Per-model TLC timeout in seconds.
        #[arg(long, default_value_t = 300)]
        tlc_timeout: u64,
        /// Language of agent-written text and the report: en | ja
        /// (default: `language` in harness.yaml, else en).
        #[arg(long, env = "PARSENTRY_LANG", value_parser = ["en", "ja"])]
        lang: Option<String>,
        /// Print NDJSON events on stdout (for the web UI).
        #[arg(long)]
        json: bool,
        /// Exit non-zero when the evaluation is Failed (for CI gates).
        #[arg(long)]
        fail_on_error: bool,
        /// Never stop for an agent (headless CI): skip inventory, model writing, fix,
        /// conformance and translation, and decide every requirement from TLC and the
        /// deterministic checks alone. Needs a model (`--model`). Fetches TLC if missing.
        #[arg(long, conflicts_with_all = ["harness", "agent"])]
        no_agent: bool,
    },
    /// Model-check one TLA+ module with one config and print the result as JSON.
    Check {
        module: PathBuf,
        #[arg(long)]
        config: PathBuf,
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
    /// List how parsentry classifies the given inputs.
    Ingest { inputs: Vec<String> },
    /// Download and verify the pinned tla2tools.jar.
    Setup,
    /// Write the audit report of a finished scan (HTML, and PDF with --pdf) in English and Japanese.
    Report {
        /// The scan's work directory.
        workdir: PathBuf,
        /// Only this language (en | ja); both by default.
        #[arg(long)]
        lang: Option<String>,
        /// Also print each report to PDF (needs Chrome, Chromium, Edge or $PARSENTRY_CHROME).
        #[arg(long)]
        pdf: bool,
    },
    /// List recorded scans, newest first.
    Scans {
        #[arg(long)]
        json: bool,
    },
    /// Post a judgement to the scan's broadcast. Agents call this as they work so people can
    /// follow the scan live: what they set out to check, what they established, what they decided.
    Broadcast {
        /// Scan id (or prefix) or work directory [env: PARSENTRY_SCAN, PARSENTRY_WORKDIR].
        #[arg(long)]
        scan: Option<String>,
        /// The agent task posting [env: PARSENTRY_TASK].
        #[arg(long, env = "PARSENTRY_TASK")]
        task: Option<String>,
        /// intent | fact | hint | decision | question
        #[arg(long, default_value = "fact")]
        kind: String,
        /// One line.
        text: Vec<String>,
    },
    /// Grow or read the scan's exploration path: nodes for what was found worth exploring,
    /// edges for how one led to another.
    Path {
        #[command(subcommand)]
        op: PathOp,
    },
    /// Read a scan's results: the evaluation per requirement and the findings.
    Results {
        /// Scan id (or a unique prefix), its work directory, or `latest`.
        #[arg(default_value = "latest")]
        scan: String,
        /// Only findings at this level or above: error | warning | note.
        #[arg(long)]
        level: Option<String>,
        /// Only findings of this rule (e.g. impl/nonconformance, spec/property-violated).
        #[arg(long)]
        rule: Option<String>,
        /// Text language: en | ja (default: harness.yaml language, else en).
        #[arg(long, env = "PARSENTRY_LANG")]
        lang: Option<String>,
        /// Print the results as one JSON object for tools: the requirements, the ones not
        /// passing, the changes against the baseline, and the findings.
        #[arg(long)]
        json: bool,
        /// With --json: compare against this earlier `results --json` output or evaluation.json
        /// (default: the scan's previous evaluation, when there is one).
        #[arg(long, requires = "json", value_name = "FILE")]
        baseline: Option<PathBuf>,
        /// With --json: every finished scan's results in one list. A finding is one entry by its
        /// fingerprint with the scans it appeared in; each requirement carries its result over time.
        #[arg(long, requires = "json", conflicts_with = "baseline")]
        all: bool,
    },
    /// Print the default work directory for the given inputs.
    Workdir { inputs: Vec<String> },
    /// For agents inside a scan's sandbox: send one request to a target selected for active
    /// verification (GET, HEAD or OPTIONS). The run's proxy checks the selection, the level
    /// and the rate, sends it without credentials, and logs it; prints the result as JSON.
    Probe {
        /// Confirm a protected endpoint refuses a request without credentials (401/403);
        /// needs the probe-unauth level.
        #[arg(long)]
        expect_refusal: bool,
        method: String,
        url: String,
    },
    /// PreToolUse hook of MCP asset enumeration: refuses tools that may change something,
    /// servers outside the scope, and shell commands other than `parsentry discover add|link|tag`.
    #[command(hide = true)]
    McpGuard {
        #[arg(long, default_value = "all")]
        scope: String,
    },
    /// Continue a finished agent session of a scan with a message (Claude: `--resume`), in the
    /// same sandbox as the scan's runs. The scan is not re-evaluated; rescan to use the result.
    Reply {
        scan: String,
        task: String,
        /// The message; `-` reads stdin.
        message: String,
    },
    /// Discover scan candidates in the discovery scopes (passive) and record them as drafts.
    /// Without arguments: every scope in scopes.yaml (without the file: `ghq root` and your
    /// GitHub user and organisations). A person starts the scans.
    /// Subcommands edit what was discovered as an ontology (entities, tags, relations).
    #[command(args_conflicts_with_subcommands = true)]
    Discover {
        #[command(subcommand)]
        op: Option<DiscoverOp>,
        /// Only these scopes of scopes.yaml (id, or as written: `keyword:pci`, `acme/pay`).
        #[arg(long = "scope")]
        scopes: Vec<String>,
        /// Only the scopes that are due: new or changed, or not discovered within `interval`
        /// (what the launchd job runs, on a timer and when scopes.yaml changes).
        #[arg(long)]
        due: bool,
        /// Search only: print what discovery finds, record nothing (no drafts, no state).
        #[arg(long)]
        dry_run: bool,
        /// Ad hoc, not stored: a keyword to dig for (local clones, GitHub repository and code search).
        #[arg(long)]
        keyword: Option<String>,
        /// Ad hoc, not stored: directories to search for git repositories.
        #[arg(long = "root")]
        roots: Vec<PathBuf>,
        /// Ad hoc, not stored: GitHub owners whose repositories to list.
        #[arg(long = "owner")]
        owners: Vec<String>,
        /// Only local and network targets.
        #[arg(long)]
        no_github: bool,
        /// Skip repositories without commits in this many days.
        #[arg(long, default_value_t = 180)]
        max_age_days: u64,
        #[arg(long, default_value_t = 40)]
        min_score: u32,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// At most this many GitHub file-tree requests per run (the quota is shared).
        #[arg(long, default_value_t = 40)]
        max_api_calls: usize,
        #[arg(long)]
        json: bool,
        /// Explain how one repository scores, and why it is or is not a candidate.
        #[arg(long, value_name = "REPO")]
        explain: Option<PathBuf>,
    },
    /// Discovery scopes, defined in $PARSENTRY_HOME/scopes.yaml (paths, repositories,
    /// organisations, URLs, hosts, keywords). Edit the file; discovery follows it.
    Scope {
        #[command(subcommand)]
        op: ScopeOp,
    },
    /// List the built-in frameworks (use them as scan inputs: `framework:<id>`).
    Frameworks {
        #[arg(long)]
        json: bool,
    },
    /// Show the harness profiles parsentry would use, and their health.
    Harness {
        #[arg(long)]
        json: bool,
    },
}

fn discovery_report_line(report: &discover::Report, new: usize, updated: usize) -> String {
    format!(
        "{} examined ({} changed / {} unchanged since the last run): {} candidates ({new} new drafts, {updated} refreshed); passed over: {} below score {}, {} stale (> {} days), {} unreadable, {} unreachable, {} beyond the limit, {} waiting for API budget, {} duplicate checkouts",
        report.examined,
        report.changed,
        report.unchanged,
        report.candidates.len(),
        report.count("below-score"),
        report.min_score,
        report.count("stale"),
        report.max_age_days,
        report.count("unreadable"),
        report.count("unreachable"),
        report.count("truncated"),
        report.count("budget"),
        report.count("duplicate"),
    )
}

/// Discover over `targets`, record drafts, mark the stored scopes discovered, and print.
fn run_discovery(
    store: &store::Store,
    targets: &[discover::Target],
    opts: &discover::Options,
    json: bool,
) -> Result<()> {
    let report = discover::discover(targets, opts, &mut |l| eprintln!("{l}"));
    let found = &report.candidates;
    if !opts.record {
        // A search: what it found, nothing kept.
        if json {
            println!(
                "{}",
                serde_json::json!({ "candidates": found, "examined": report.examined, "skipped": report.skipped, "scopes": report.scopes })
            );
        } else {
            for c in found {
                println!(
                    "{:>4}  {:<7} {}  — {}",
                    c.score, c.source, c.title, c.reason
                );
            }
        }
        return Ok(());
    }
    let (new, updated) = discover::save(store, found)?;
    // MCP scopes: an agent enumerates assets through the connected servers.
    for t in targets.iter().filter(|t| t.kind == "mcp") {
        match mcp::enumerate(&t.value, 2.0, &mut |l| eprintln!("{l}")) {
            Ok(n) => eprintln!("mcp:{}: {n} new entities", t.value),
            Err(e) => eprintln!("mcp:{}: {e:#}", t.value),
        }
    }
    for t in targets.iter().filter(|t| t.id.is_some()) {
        store.scope_discovered(&scope::Scope::new(&t.kind, &t.value))?;
    }
    let mut dupes = discover::superseded_github_inputs(found);
    dupes.extend(
        report
            .skipped
            .iter()
            .filter(|s| s.reason == "duplicate")
            .map(|s| vec![s.input.clone()]),
    );
    let withdrawn = store.withdraw_drafts(&dupes)?;
    if withdrawn > 0 {
        eprintln!("drafts: withdrew {withdrawn} duplicate or superseded drafts");
    }
    if json {
        println!(
            "{}",
            serde_json::json!({ "new": new, "updated": updated, "candidates": found, "examined": report.examined, "skipped": report.skipped, "scopes": report.scopes })
        );
        return Ok(());
    }
    for c in found {
        println!(
            "{:>4}  {:<7} {}  — {}",
            c.score, c.source, c.title, c.reason
        );
    }
    println!("\n{}", discovery_report_line(&report, new, updated));
    let near: Vec<_> = report
        .skipped
        .iter()
        .filter(|s| s.reason == "below-score" && s.score > 0)
        .take(10)
        .collect();
    if !near.is_empty() {
        println!("\nNear misses (parsentry discover --explain <repo> for the breakdown):");
        for s in near {
            println!(
                "{:>4}  {:<7} {}  — {}",
                s.score, s.source, s.title, s.detail
            );
        }
    }
    Ok(())
}

/// A scope of scopes.yaml by id, value, or as written (`keyword:threat model`, `./examples`).
fn find_scope<'a>(cfg: &'a scope::Config, key: &str) -> Option<&'a scope::Scope> {
    let parsed = scope::parse(key).ok().map(|(k, v)| scope::id(&k, &v));
    cfg.scopes
        .iter()
        .find(|s| s.id == key || s.value == key || parsed.as_deref() == Some(s.id.as_str()))
}

/// Seconds from one RFC 3339 UTC timestamp (as `scan::now_rfc3339` writes) to another.
fn seconds_between(a: &str, b: &str) -> Option<u64> {
    let secs = |ts: &str| -> Option<i64> {
        let n = |r: std::ops::Range<usize>| ts.get(r)?.parse::<i64>().ok();
        let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
        let (hh, mm, ss) = (n(11..13)?, n(14..16)?, n(17..19)?);
        let y2 = if m <= 2 { y - 1 } else { y };
        let era = y2.div_euclid(400);
        let yoe = y2 - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
        Some(days * 86400 + hh * 3600 + mm * 60 + ss)
    };
    Some((secs(b)? - secs(a)?).max(0) as u64)
}

fn discover_op(op: DiscoverOp) -> Result<()> {
    let store = store::Store::open_default()?;
    match op {
        DiscoverOp::Add {
            kind,
            name,
            source,
            tags,
            input,
            json,
        } => {
            let id = ontology::add(&store, &kind, &name, &source, &tags, input.as_deref())?;
            let e = ontology::resolve(&store, &id)?;
            if json {
                println!("{}", serde_json::to_string(&e)?);
            } else {
                println!("{id}");
            }
        }
        DiscoverOp::Tag {
            entity,
            tags,
            remove,
        } => {
            let e = ontology::tag(&store, &entity, &tags, remove)?;
            println!("{} {}", e.id, e.tags.join(","));
        }
        DiscoverOp::Link {
            a,
            rel,
            b,
            evidence,
            source,
        } => {
            let r = ontology::link(&store, &a, &rel, &b, &source, &evidence)?;
            println!("{} {} {}", r.src, r.rel, r.dst);
        }
        DiscoverOp::Unlink { a, rel, b } => {
            if ontology::unlink(&store, &a, &rel, &b)? == 0 {
                bail!("no relation {a} {rel} {b} added with link");
            }
        }
        DiscoverOp::Rm { entity } => {
            let e = ontology::remove(&store, &entity)?;
            println!("removed {} {}", e.id, e.name);
        }
        DiscoverOp::Graph { json } => {
            let g = ontology::graph(&store)?;
            if json {
                println!("{}", serde_json::to_string(&g)?);
                return Ok(());
            }
            let name = |id: &str| {
                g.nodes
                    .iter()
                    .find(|e| e.id == id)
                    .map_or(id.to_string(), |e| e.name.clone())
            };
            for e in &g.nodes {
                println!(
                    "{}  {:<13} {:<8} {}  {}",
                    e.id,
                    e.kind,
                    e.source,
                    e.name,
                    e.tags.join(",")
                );
            }
            for r in &g.edges {
                println!(
                    "{} {} {}  [{}] {}",
                    name(&r.src),
                    r.rel,
                    name(&r.dst),
                    r.source,
                    r.evidence
                );
            }
            for gr in &g.groups {
                println!(
                    "group {}  {} members  inputs: {}",
                    gr.id,
                    gr.members.len(),
                    gr.inputs.join(" ")
                );
            }
        }
    }
    Ok(())
}

fn scope_cmd(op: ScopeOp) -> Result<()> {
    match op {
        ScopeOp::Ls { json } => {
            let cfg = scope::load()?;
            let store = store::Store::open_default()?;
            store.scope_sync(&cfg.scopes)?;
            let at = store.scope_discovered_at()?;
            if json {
                let scopes: Vec<_> = cfg
                    .scopes
                    .iter()
                    .map(|s| serde_json::json!({ "id": s.id, "kind": s.kind, "value": s.value, "last_discovered": at.get(&s.id) }))
                    .collect();
                println!(
                    "{}",
                    serde_json::json!({ "config": cfg.path, "configured": cfg.configured, "interval": cfg.interval, "text": cfg.text, "scopes": scopes })
                );
                return Ok(());
            }
            println!(
                "{}{} · every {}s",
                cfg.path.display(),
                if cfg.configured {
                    ""
                } else {
                    " (not written: defaults)"
                },
                cfg.interval
            );
            for s in &cfg.scopes {
                println!(
                    "{}  {:<8} {}  {}",
                    s.id,
                    s.kind,
                    s.value,
                    at.get(&s.id)
                        .map(|t| format!("discovered {t}"))
                        .unwrap_or_else(|| "not discovered yet".into())
                );
            }
            Ok(())
        }
        ScopeOp::Check { file } => {
            let path = file.unwrap_or_else(scope::config_path);
            let text = std::fs::read_to_string(&path)
                .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
            let (interval, scopes) = scope::parse_file(&text)
                .map_err(|e| anyhow::anyhow!("{}: {e:#}", path.display()))?;
            println!(
                "{}: ok · {} scopes · every {interval}s",
                path.display(),
                scopes.len()
            );
            Ok(())
        }
        ScopeOp::Init => {
            let path = scope::config_path();
            if path.exists() {
                bail!("{} exists; edit it", path.display());
            }
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            let text = match discover::ghq_root() {
                Some(r) => scope::TEMPLATE.replace("~/ghq", &r.display().to_string()),
                None => scope::TEMPLATE.replace(
                    "  - path: ~/ghq            # local clones (default: ghq root)\n",
                    "",
                ),
            };
            std::fs::write(&path, text)?;
            println!("wrote {}", path.display());
            Ok(())
        }
    }
}

fn main() {
    if let Err(e) = real_main() {
        // `parsentry results | head` closing the pipe is not a failure.
        if e.downcast_ref::<std::io::Error>()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe)
        {
            return;
        }
        eprintln!("parsentry: {e:#}");
        std::process::exit(2);
    }
}

fn real_main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Scan {
            inputs,
            model,
            check_results,
            workdir,
            harness,
            agent,
            jobs,
            max_rounds,
            fetch_tlc,
            tlc_timeout,
            lang,
            json,
            fail_on_error,
            no_agent,
        } => {
            let lang = lang
                .or_else(harness::configured_language)
                .unwrap_or_else(|| "en".into());
            let model = model
                .map(|m| {
                    m.canonicalize()
                        .map_err(|e| anyhow::anyhow!("--model {}: {e}", m.display()))
                })
                .transpose()?;
            let workdir = workdir.unwrap_or_else(|| {
                let mut key = inputs.clone();
                if let Some(m) = &model {
                    key.push(format!("model:{}", m.display()));
                }
                scan::default_workdir(&key)
            });
            // Active targets are inputs too (`active:<level>:<target>`), opt-in per scan.
            let (active_scope, passive) = active::Scope::from_inputs(&inputs)?;
            // Frameworks are inputs too: `framework:<id>` or a catalog file.
            let (fws, inputs_for_corpus) = frameworks::from_inputs(&passive)?;
            std::fs::create_dir_all(&workdir)?;
            active_scope.save(&workdir)?;
            let drive = harness || agent.is_some();
            let profiles = if drive {
                let ps = harness::profiles(agent.as_deref())?;
                for w in ps.iter().filter_map(harness::command_problem) {
                    eprintln!("warning: {w}");
                }
                ps
            } else {
                vec![]
            };
            let rerun = if drive {
                String::new()
            } else if lang == "en" {
                rerun_command(&inputs, model.as_deref(), &check_results, &workdir)
            } else {
                rerun_command(&inputs, model.as_deref(), &check_results, &workdir).replacen(
                    "parsentry scan",
                    &format!("parsentry scan --lang {lang}"),
                    1,
                )
            };
            let store = std::sync::Arc::new(store::Store::open_default()?);
            let scan_id = scan::scan_id(&workdir);
            store.upsert_scan(&scan_id, &workdir, &inputs)?;
            store.set_lang(&scan_id, &lang)?;
            let s = scan::Scan {
                inputs: inputs_for_corpus,
                events: events::Events::new(Some(store.clone()), scan_id.clone(), json),
                workdir,
                rerun,
                lang,
                frameworks: fws,
                fetch_tlc: fetch_tlc || drive || no_agent,
                tlc_timeout: Duration::from_secs(tlc_timeout),
                fixed_model: model,
                check_results: check_results
                    .iter()
                    .map(|p| {
                        p.canonicalize()
                            .map_err(|e| anyhow::anyhow!("--check-results {}: {e}", p.display()))
                    })
                    .collect::<Result<_>>()?,
                verified: Default::default(),
                no_agent,
            };
            // Every agent runs inside srt: without a working one the scan fails here,
            // before any agent starts.
            let result = if drive {
                harness::configured_egress()
                    .and_then(|egress| sandbox::Sandbox::prepare(&inputs, &s.workdir, &egress))
                    // A fresh set of honeytokens per scan run, kept only in the store.
                    .and_then(|sb| {
                        if let Some(h) = &sb.honey {
                            store.set_honeytokens(&scan_id, &h.tokens)?;
                        }
                        Ok(Some(sb))
                    })
            } else {
                Ok(None)
            }
            .and_then(|sandbox| {
                let pool = harness::Pool {
                    profiles,
                    events: &s.events,
                    workdir: s.workdir.clone(),
                    jobs,
                    sandbox,
                };
                drive_scan(&s, &pool, drive, max_rounds, json, fail_on_error)
            });
            if let Err(e) = &result {
                let _ = store.scan_state(&scan_id, "failed", None, Some(&format!("{e:#}")));
            }
            result
        }
        Cmd::Check {
            module,
            config,
            timeout,
        } => {
            let jar = tlc::locate_jar(true)?;
            let module = module.canonicalize()?;
            let config = config.canonicalize()?;
            let r = tlc::check(
                &jar,
                module.parent().unwrap(),
                module.file_name().unwrap().to_str().unwrap(),
                config.to_str().unwrap(),
                Duration::from_secs(timeout),
            );
            println!("{}", serde_json::to_string_pretty(&r)?);
            if r.outcome != tlc::Outcome::Pass {
                std::process::exit(1);
            }
            Ok(())
        }
        Cmd::Ingest { inputs } => {
            let work = std::env::temp_dir().join("parsentry-ingest");
            for i in &inputs {
                let inp = input::resolve(i, &work)?;
                for a in input::collect(&inp)? {
                    println!(
                        "{:<15} {:<24} {}",
                        serde_json::to_string(&a.kind)?.trim_matches('"'),
                        a.format,
                        a.id
                    );
                }
            }
            Ok(())
        }
        Cmd::Setup => {
            let jar = tlc::locate_jar(true)?;
            println!("tla2tools {} at {}", tlc::TLA2TOOLS_VERSION, jar.display());
            Ok(())
        }
        Cmd::Discover { op: Some(op), .. } => discover_op(op),
        Cmd::Discover {
            op: None,
            scopes,
            due,
            dry_run,
            keyword,
            roots,
            owners,
            no_github,
            max_age_days,
            min_score,
            limit,
            max_api_calls,
            json,
            explain,
        } => {
            let opts = discover::Options {
                github: !no_github,
                max_api_calls,
                max_age_days,
                min_score,
                limit,
                home: store::home(),
                record: !dry_run,
            };
            if let Some(repo) = explain {
                print!("{}", discover::explain(&repo, &opts));
                return Ok(());
            }
            let store = store::Store::open_default()?;
            let mut targets: Vec<discover::Target> = Vec::new();
            for r in &roots {
                targets.push(discover::Target {
                    id: None,
                    kind: "path".into(),
                    value: r.display().to_string(),
                });
            }
            for o in &owners {
                targets.push(discover::Target {
                    id: None,
                    kind: "org".into(),
                    value: o.clone(),
                });
            }
            if let Some(k) = &keyword {
                let (_, v) = scope::parse(&format!("keyword:{k}"))?;
                targets.push(discover::Target {
                    id: None,
                    kind: "keyword".into(),
                    value: v,
                });
            }
            let adhoc = !targets.is_empty();
            if !adhoc || !scopes.is_empty() {
                let cfg = scope::load()?;
                if !dry_run {
                    store.scope_sync(&cfg.scopes)?;
                }
                let mut chosen: Vec<&scope::Scope> = Vec::new();
                for key in &scopes {
                    chosen.push(find_scope(&cfg, key).ok_or_else(|| {
                        anyhow::anyhow!(
                            "no scope {key} in {} (parsentry scope ls)",
                            cfg.path.display()
                        )
                    })?);
                }
                if scopes.is_empty() {
                    chosen = cfg.scopes.iter().collect();
                }
                if due {
                    let at = store.scope_discovered_at()?;
                    let now = scan::now_rfc3339();
                    chosen.retain(|s| {
                        at.get(&s.id).is_none_or(|t| {
                            seconds_between(t, &now).is_none_or(|d| d >= cfg.interval)
                        })
                    });
                    if chosen.is_empty() {
                        eprintln!("discover: nothing due ({} scopes)", cfg.scopes.len());
                        return Ok(());
                    }
                }
                targets.extend(chosen.into_iter().map(Into::into));
            }
            if targets.is_empty() {
                bail!(
                    "nothing to discover: add scopes to {} (parsentry scope init)",
                    scope::config_path().display()
                );
            }
            run_discovery(&store, &targets, &opts, json)
        }
        Cmd::Scope { op } => scope_cmd(op),
        Cmd::Frameworks { json } => {
            let all = frameworks::builtin();
            if json {
                println!("{}", serde_json::to_string(&all)?);
            } else {
                for f in all {
                    println!(
                        "framework:{:<14} {} ({} criteria)",
                        f.id,
                        f.title,
                        f.criteria.len()
                    );
                }
            }
            Ok(())
        }
        Cmd::Harness { json } => {
            let store = store::Store::open_default()?;
            let profiles = harness::profiles(None).unwrap_or_default();
            let warnings: std::collections::HashMap<_, _> = profiles
                .iter()
                .filter_map(|p| Some((p.name.clone(), harness::command_problem(p)?)))
                .collect();
            let srt = sandbox::locate();
            let sandbox_json = match &srt {
                Ok(p) => {
                    serde_json::json!({ "srt": p, "version": sandbox::version(p), "egress": harness::configured_egress().unwrap_or_default() })
                }
                Err(e) => serde_json::json!({ "srt": null, "error": format!("{e:#}") }),
            };
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "config": harness::config_path(), "configured": harness::config_path().is_file(), "language": harness::configured_language().unwrap_or_else(|| "en".into()), "profiles": profiles, "warnings": warnings, "sandbox": sandbox_json })
                );
                return Ok(());
            }
            println!("config: {}", harness::config_path().display());
            match &srt {
                Ok(p) => println!(
                    "sandbox: srt {} at {}",
                    sandbox::version(p).unwrap_or_else(|| "?".into()),
                    p.display()
                ),
                Err(e) => println!("sandbox: missing — {e:#}"),
            }
            for p in profiles {
                if let Some(w) = warnings.get(&p.name) {
                    println!("warning: {w}");
                }
                let open = store.profile_open_until(&p.name)?;
                println!(
                    "{:<10} prio={} max={} {}  {}",
                    p.name,
                    p.priority,
                    p.max_concurrent,
                    if open > 0 {
                        format!("tripped until {open}")
                    } else {
                        "healthy".into()
                    },
                    p.command
                );
            }
            Ok(())
        }
        Cmd::Scans { json } => {
            use std::io::Write;
            let mut o = std::io::stdout().lock();
            let rows = store::Store::open_default()?.scans()?;
            if json {
                let v: Vec<_> = rows
                    .iter()
                    .map(|r| serde_json::json!({"id": r.0, "workdir": r.1, "inputs": serde_json::from_str::<serde_json::Value>(&r.2).unwrap_or_default(), "status": r.3, "result": r.4, "findings": r.5, "errors": r.6, "updated": r.7}))
                    .collect();
                writeln!(o, "{}", serde_json::to_string(&v)?)?;
            } else {
                for r in rows {
                    let inputs: Vec<String> = serde_json::from_str(&r.2).unwrap_or_default();
                    writeln!(
                        o,
                        "{:<32} {:<9} {:<13} {:>4} findings ({} errors)  {}  {}",
                        r.0,
                        r.3,
                        r.4.unwrap_or_else(|| "—".into()),
                        r.5.unwrap_or(0),
                        r.6.unwrap_or(0),
                        r.7,
                        inputs.join(", ")
                    )?;
                }
            }
            Ok(())
        }
        Cmd::Broadcast {
            scan,
            task,
            kind,
            text,
        } => {
            if !BROADCAST_KINDS.contains(&kind.as_str()) {
                bail!("unknown kind {kind}: use {}", BROADCAST_KINDS.join(", "));
            }
            let text = text.join(" ");
            if text.trim().is_empty() {
                bail!("nothing to broadcast");
            }
            let st = store::Store::open_default()?;
            let id = scan_of(&st, scan)?;
            record(
                &st,
                &id,
                task.as_deref(),
                "broadcast",
                &kind,
                text.trim().to_string(),
            )
        }
        Cmd::Path { op } => {
            let st = store::Store::open_default()?;
            match op {
                PathOp::Add {
                    scan,
                    task,
                    id,
                    kind,
                    label,
                    from,
                    rel,
                    state,
                    note,
                } => {
                    if !NODE_KINDS.contains(&kind.as_str()) {
                        bail!("unknown kind {kind}: use {}", NODE_KINDS.join(", "));
                    }
                    if !RELS.contains(&rel.as_str()) {
                        bail!("unknown rel {rel}: use {}", RELS.join(", "));
                    }
                    let sid = scan_of(&st, scan)?;
                    let (nodes, _) = st.path(&sid)?;
                    let has = |n: &str| nodes.iter().any(|x| x.0 == n);
                    let from = match from {
                        Some(f) if has(&f) => Some(f),
                        Some(f) => bail!("no node {f}: see `parsentry path show`"),
                        None => task
                            .as_ref()
                            .map(|t| format!("task:{t}"))
                            .filter(|n| has(n))
                            .or(st.path_last_phase(&sid)?),
                    };
                    let fresh = st.path_node(
                        &sid,
                        &id,
                        &kind,
                        &label,
                        state.as_deref(),
                        task.as_deref(),
                        note.as_deref(),
                    )?;
                    if let Some(f) = &from {
                        st.path_edge(&sid, f, &id, &rel)?;
                    }
                    let what = if fresh { "+" } else { "~" };
                    record(
                        &st,
                        &sid,
                        task.as_deref(),
                        "path",
                        &kind,
                        format!(
                            "{what} {id} {label}{}{}",
                            state.map(|s| format!(" [{s}]")).unwrap_or_default(),
                            from.map(|f| format!(" ← {f}")).unwrap_or_default()
                        ),
                    )?;
                    println!("{id}");
                    Ok(())
                }
                PathOp::Link {
                    scan,
                    from,
                    to,
                    rel,
                } => {
                    if !RELS.contains(&rel.as_str()) {
                        bail!("unknown rel {rel}: use {}", RELS.join(", "));
                    }
                    let sid = scan_of(&st, scan)?;
                    let (nodes, _) = st.path(&sid)?;
                    for n in [&from, &to] {
                        if !nodes.iter().any(|x| &x.0 == n) {
                            bail!("no node {n}: see `parsentry path show`");
                        }
                    }
                    st.path_edge(&sid, &from, &to, &rel)?;
                    record(
                        &st,
                        &sid,
                        None,
                        "path",
                        "link",
                        format!("{from} —{rel}→ {to}"),
                    )
                }
                PathOp::Show { scan, json } => {
                    let sid = scan_of(&st, scan)?;
                    let (nodes, edges) = st.path(&sid)?;
                    if json {
                        let n: Vec<_> = nodes.iter().map(|(id, k, l, s, t)| serde_json::json!({"id": id, "kind": k, "label": l, "state": s, "task": t})).collect();
                        let e: Vec<_> = edges
                            .iter()
                            .map(|(a, b, r)| serde_json::json!({"from": a, "to": b, "rel": r}))
                            .collect();
                        println!("{}", serde_json::json!({"nodes": n, "edges": e}));
                        return Ok(());
                    }
                    for (id, k, l, s, _) in &nodes {
                        let from: Vec<_> = edges
                            .iter()
                            .filter(|e| &e.1 == id)
                            .map(|e| format!("{}({})", e.0, e.2))
                            .collect();
                        println!(
                            "{id:<28} {k:<8} {s:<10} {l}{}",
                            if from.is_empty() {
                                String::new()
                            } else {
                                format!("  ← {}", from.join(", "))
                            }
                        );
                    }
                    Ok(())
                }
            }
        }
        Cmd::Results {
            scan,
            level,
            rule,
            lang,
            json,
            baseline,
            all,
        } => {
            if all {
                return results_all_json(level.as_deref(), rule.as_deref());
            }
            let lang = lang
                .or_else(harness::configured_language)
                .unwrap_or_else(|| "en".into());
            if json {
                return results_json(
                    &scan,
                    level.as_deref(),
                    rule.as_deref(),
                    baseline.as_deref(),
                );
            }
            results(&scan, level.as_deref(), rule.as_deref(), &lang)
        }
        Cmd::Report { workdir, lang, pdf } => {
            let langs: Vec<String> = match lang {
                Some(l) if l == "en" || l == "ja" => vec![l],
                Some(l) => bail!("unknown language {l}: use en or ja"),
                None => vec!["en".into(), "ja".into()],
            };
            let generated = scan::now_rfc3339();
            for l in langs {
                let html = audit::html(&workdir, &l, env!("CARGO_PKG_VERSION"), &generated)?;
                let hp = workdir.join(format!("audit-report.{l}.html"));
                std::fs::write(&hp, html)?;
                println!("{}", hp.display());
                if pdf {
                    let pp = workdir.join(format!("audit-report.{l}.pdf"));
                    audit::pdf(&hp, &pp)?;
                    println!("{}", pp.display());
                }
            }
            Ok(())
        }
        Cmd::Reply {
            scan,
            task,
            message,
        } => reply(&scan, &task, &message),
        Cmd::Probe {
            expect_refusal,
            method,
            url,
        } => {
            print!("{}", active::client(&method, &url, expect_refusal)?);
            Ok(())
        }
        Cmd::McpGuard { scope } => {
            let mut raw = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw)?;
            let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
            let tool = v["tool_name"].as_str().unwrap_or("");
            if let Err(why) = mcp::guard(tool, &v["tool_input"], &scope) {
                // Exit 2: Claude Code blocks the call and shows the reason to the agent.
                eprintln!("parsentry: {why}");
                std::process::exit(2);
            }
            Ok(())
        }
        Cmd::Workdir { inputs } => {
            println!("{}", scan::default_workdir(&inputs).display());
            Ok(())
        }
    }
}

fn reply(scan: &str, task: &str, message: &str) -> Result<()> {
    let message = if message == "-" {
        let mut m = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut m)?;
        m
    } else {
        message.to_string()
    };
    if message.trim().is_empty() {
        anyhow::bail!("empty message");
    }
    let store = std::sync::Arc::new(store::Store::open_default()?);
    let scan_id = store.scan_id(scan)?;
    let (_, workdir, inputs, status, ..) = store
        .scans()?
        .into_iter()
        .find(|r| r.0 == scan_id)
        .context("no such scan")?;
    if status == "running" {
        anyhow::bail!("the scan is running");
    }
    let (phase, file, profile, session) = store
        .task_session(&scan_id, task)?
        .context("the task has no harness session to continue")?;
    if !session
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        anyhow::bail!("bad session id");
    }
    let mut p = harness::profiles(None)?
        .into_iter()
        .find(|p| p.name == profile)
        .with_context(|| format!("profile `{profile}` is no longer configured"))?;
    if sandbox::agent_of(&harness::shell_words(&p.command)[0]) != sandbox::Agent::Claude {
        anyhow::bail!("only Claude sessions can be continued");
    }
    p.command = format!("{} --resume {session}", p.command);
    let workdir = PathBuf::from(workdir);
    let inputs: Vec<String> = serde_json::from_str(&inputs)?;
    let (_, corpus_inputs) = frameworks::from_inputs(&inputs)?;
    store.upsert_scan(&scan_id, &workdir, &inputs)?;
    let events = events::Events::new(Some(store.clone()), scan_id.clone(), false);
    let result = harness::configured_egress()
        .and_then(|egress| sandbox::Sandbox::prepare(&corpus_inputs, &workdir, &egress))
        .and_then(|sb| {
            if let Some(h) = &sb.honey {
                store.set_honeytokens(&scan_id, &h.tokens)?;
            }
            let pool = harness::Pool {
                profiles: vec![p],
                events: &events,
                workdir: workdir.clone(),
                jobs: 1,
                sandbox: Some(sb),
            };
            pool.run(
                &phase,
                &[scan::Task {
                    id: task.to_string(),
                    prompt: message,
                    file,
                }],
            )
        });
    store.scan_state(
        &scan_id,
        &status,
        None,
        result
            .as_ref()
            .err()
            .map(|e| format!("reply: {e:#}"))
            .as_deref(),
    )?;
    result
}

/// A scan's work directory from an id, a unique id prefix, `latest`, or a path.
fn resolve_scan(scan: &str) -> Result<PathBuf> {
    let p = PathBuf::from(scan);
    if p.join("findings.json").is_file() || p.join("report.md").is_file() {
        return Ok(p);
    }
    let rows = store::Store::open_default()?.scans()?;
    let hit: Vec<_> = if scan == "latest" {
        rows.iter().filter(|r| r.3 == "complete").take(1).collect()
    } else if let Some(r) = rows.iter().find(|r| r.0 == scan) {
        vec![r]
    } else {
        rows.iter().filter(|r| r.0.starts_with(scan)).collect()
    };
    match hit.as_slice() {
        [r] => Ok(PathBuf::from(&r.1)),
        [] => bail!("no scan {scan}: see `parsentry scans`"),
        _ => bail!(
            "{scan} matches {} scans: {}",
            hit.len(),
            hit.iter()
                .map(|r| r.0.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Findings at `level` or above, of `rule`.
fn filtered_findings(
    dir: &std::path::Path,
    level: Option<&str>,
    rule: Option<&str>,
) -> Result<Vec<serde_json::Value>> {
    let rank = |l: &str| match l {
        "error" => 0,
        "warning" => 1,
        _ => 2,
    };
    let max = match level {
        None => 2,
        Some(l @ ("error" | "warning" | "note")) => rank(l),
        Some(l) => bail!("unknown level {l}: use error, warning or note"),
    };
    Ok(read_json(&dir.join("findings.json"))
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| rank(f["level"].as_str().unwrap_or("note")) <= max)
        .filter(|f| rule.is_none_or(|r| f["rule"] == r))
        .collect())
}

fn read_json(p: &std::path::Path) -> serde_json::Value {
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// requirement id → result, from `results --json` output or an evaluation.json.
fn evaluation_of(v: &serde_json::Value) -> Option<std::collections::BTreeMap<String, String>> {
    let rows = v["requirements"].as_array().or(v.as_array())?;
    Some(
        rows.iter()
            .filter_map(|r| {
                Some((
                    r["requirement"].as_str()?.to_string(),
                    r["result"].as_str()?.to_string(),
                ))
            })
            .collect(),
    )
}

/// The machine contract for CI: stable for the same state (no times, sorted by id), so a
/// consumer can file, notify and record from it on its own side.
fn results_json(
    scan: &str,
    level: Option<&str>,
    rule: Option<&str>,
    baseline: Option<&std::path::Path>,
) -> Result<()> {
    use serde_json::json;
    let dir = resolve_scan(scan)?;
    let mut reqs: Vec<serde_json::Value> = read_json(&dir.join("evaluation.json"))
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            json!({
                "requirement": r["requirement"],
                "text": r["text"],
                "result": r["result"],
                "reasons": r["reasons"],
                "findings": r["findings"],
            })
        })
        .collect();
    reqs.sort_by(|a, b| a["requirement"].as_str().cmp(&b["requirement"].as_str()));
    let now: std::collections::BTreeMap<String, String> =
        evaluation_of(&serde_json::Value::Array(reqs.clone())).unwrap_or_default();
    let failing: Vec<&serde_json::Value> =
        reqs.iter().filter(|r| r["result"] != "Passed").collect();
    let (base_src, base) = match baseline {
        Some(p) => {
            let v = read_json(p);
            let b = evaluation_of(&v).ok_or_else(|| {
                anyhow::anyhow!(
                    "--baseline {}: neither results --json output nor an evaluation.json",
                    p.display()
                )
            })?;
            (Some(p.display().to_string()), Some(b))
        }
        None => {
            let p = dir.join("evaluation.previous.json");
            match evaluation_of(&read_json(&p)) {
                Some(b) => (Some("evaluation.previous.json".to_string()), Some(b)),
                None => (None, None),
            }
        }
    };
    let changes = base.map(|base| {
        let bad = |r: Option<&String>| r.is_some_and(|r| r != "Passed");
        let ids: std::collections::BTreeSet<&String> = now.keys().chain(base.keys()).collect();
        let (mut new, mut resolved, mut changed) = (vec![], vec![], vec![]);
        for id in ids {
            let (was, is) = (base.get(id), now.get(id));
            if bad(is) && !bad(was) {
                new.push(id.clone());
            }
            if bad(was) && !bad(is) {
                resolved.push(id.clone());
            }
            if was != is {
                changed.push(json!({ "requirement": id, "from": was, "to": is }));
            }
        }
        json!({ "new": new, "resolved": resolved, "changed": changed })
    });
    let out = json!({
        "scan": scan::scan_id(&dir),
        "result": report::worst_of(now.values().map(String::as_str)),
        "requirements": reqs,
        "failing": failing,
        "baseline": base_src,
        "changes": changes,
        "findings": filtered_findings(&dir, level, rule)?,
    });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

/// `results --all --json`: the results of every finished scan in the store, across scans.
fn results_all_json(level: Option<&str>, rule: Option<&str>) -> Result<()> {
    let st = store::Store::open_default()?;
    let mut scans = vec![];
    for (id, workdir, inputs, _status, _, _, _, updated) in st.scans()? {
        let dir = PathBuf::from(&workdir);
        if !dir.join("findings.json").is_file() {
            continue;
        }
        scans.push(across::ScanResults {
            target: inputs,
            at: updated,
            findings: serde_json::Value::Array(filtered_findings(&dir, level, rule)?),
            evaluation: read_json(&dir.join("evaluation.json")),
            verdicts: st
                .verdicts(&id)?
                .into_iter()
                .map(|(k, (v, _))| (k, v))
                .collect(),
            id,
        });
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&across::cross_scan(&scans))?
    );
    Ok(())
}

fn results(scan: &str, level: Option<&str>, rule: Option<&str>, lang: &str) -> Result<()> {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let dir = resolve_scan(scan)?;
    let read = |f: &str| read_json(&dir.join(f));
    let ja = lang == "ja";
    let text = |f: &serde_json::Value, k: &str| -> String {
        let local = if ja { f["ja"][k].as_str() } else { None };
        local.or(f[k].as_str()).unwrap_or("").to_string()
    };
    let findings = filtered_findings(&dir, level, rule)?;
    let eval = read("evaluation.json");
    let reqs = eval.as_array().cloned().unwrap_or_default();
    writeln!(
        o,
        "{}  {}",
        if ja { "スキャン" } else { "scan" },
        dir.display()
    )?;
    writeln!(o, "\n{}", if ja { "要件" } else { "Requirements" })?;
    for r in &reqs {
        writeln!(
            o,
            "  {:<13} {}  {}",
            r["result"].as_str().unwrap_or(""),
            r["requirement"].as_str().unwrap_or(""),
            r["text"].as_str().unwrap_or("")
        )?;
    }
    writeln!(
        o,
        "\n{} ({})",
        if ja { "検出事項" } else { "Findings" },
        findings.len()
    )?;
    for f in &findings {
        let loc =
            f["location"]["artifact"]
                .as_str()
                .map(|a| match f["location"]["line"].as_u64() {
                    Some(l) => format!("{a}:{l}"),
                    None => a.to_string(),
                });
        writeln!(
            o,
            "  [{}] {}  {}  {}",
            f["level"].as_str().unwrap_or(""),
            f["id"].as_str().unwrap_or(""),
            f["rule"].as_str().unwrap_or(""),
            text(f, "title")
        )?;
        if let Some(l) = loc {
            writeln!(o, "      {l}")?;
        }
        let reqs: Vec<&str> = f["requirements"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        if !reqs.is_empty() {
            writeln!(
                o,
                "      {}: {}",
                if ja { "要件" } else { "requirements" },
                reqs.join(", ")
            )?;
        }
    }
    Ok(())
}

fn rerun_command(
    inputs: &[String],
    model: Option<&std::path::Path>,
    check_results: &[PathBuf],
    workdir: &std::path::Path,
) -> String {
    let q = |s: &str| {
        if s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:@".contains(c))
        {
            s.to_string()
        } else {
            format!("'{}'", s.replace('\'', "'\\''"))
        }
    };
    let mut c = format!(
        "parsentry scan --workdir {}",
        q(&workdir.display().to_string())
    );
    if let Some(m) = model {
        c.push_str(" --model ");
        c.push_str(&q(&m.display().to_string()));
    }
    for f in check_results {
        c.push_str(" --check-results ");
        c.push_str(&q(&f.display().to_string()));
    }
    for i in inputs {
        c.push(' ');
        c.push_str(&q(i));
    }
    c
}

fn drive_scan(
    s: &scan::Scan,
    pool: &harness::Pool,
    drive: bool,
    max_rounds: u32,
    json: bool,
    fail_on_error: bool,
) -> Result<()> {
    let store = s.events.store.as_ref().expect("store");
    let mut rounds = 0;
    loop {
        match s.step()? {
            scan::Step::Complete(sum) => {
                store.scan_result(
                    &s.events.scan,
                    &sum.result,
                    sum.requirements,
                    sum.findings,
                    sum.errors,
                )?;
                if !json {
                    println!("{}", std::fs::read_to_string(&sum.report)?);
                    println!(
                        "Evaluation: {} · {} findings ({} error) · {}",
                        sum.result,
                        sum.findings,
                        sum.errors,
                        s.workdir.display()
                    );
                    println!("{}", scan::COMPLETE);
                }
                if fail_on_error && sum.result == "Failed" {
                    std::process::exit(1);
                }
                return Ok(());
            }
            scan::Step::Agent { phase, .. } if s.no_agent => {
                bail!("phase {phase} needs an agent, and --no-agent is set");
            }
            scan::Step::Agent { phase, prompts } => {
                if !drive {
                    // Agent-skill mode: the caller is the agent; record the tasks so the UI shows them.
                    store.open_tasks(
                        &s.events.scan,
                        phase,
                        &prompts
                            .iter()
                            .map(|t| (t.id.clone(), t.file.clone()))
                            .collect::<Vec<_>>(),
                    )?;
                    store.scan_state(&s.events.scan, "waiting", Some(phase), None)?;
                    if prompts.len() == 1 {
                        println!("{}", prompts[0].prompt);
                    } else {
                        let list: Vec<_> = prompts
                            .iter()
                            .map(|t| (t.id.clone(), t.file.clone()))
                            .collect();
                        println!("{}", prompt::orchestrator(&list, &s.rerun));
                    }
                    return Ok(());
                }
                rounds += 1;
                if rounds > max_rounds {
                    bail!("gave up after {max_rounds} agent rounds in phase {phase}");
                }
                store.scan_state(&s.events.scan, "running", Some(phase), None)?;
                pool.run(phase, &prompts)?;
            }
        }
    }
}
