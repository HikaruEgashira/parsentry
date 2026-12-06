//! parsentry v4 — spec-driven threat modeling scanner.

mod audit;
mod discover;
mod events;
mod findings;
mod frameworks;
mod harness;
mod input;
mod inventory;
mod model;
mod prompt;
mod report;
mod scan;
mod store;
mod tlc;

use anyhow::{Result, bail};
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
enum Cmd {
    /// Run a scan. By default print the next phase's prompt for the calling agent
    /// (agent-skill mode). With --harness, drive the local harness pool until complete.
    Scan {
        /// Inputs: paths (files or directories), owner/repo, git URLs, and frameworks to
        /// evaluate against — `framework:SOC2` (built-ins: SOC2, ISO42001, FedRAMP, SLSA, SCS,
        /// NIST-800-207, METI-SMS, or `framework:all`) or a framework catalog YAML file. Mix freely.
        #[arg(required = true)]
        inputs: Vec<String>,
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
        /// Maximum agent rounds before giving up.
        #[arg(long, default_value_t = 12)]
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
    /// Print the default work directory for the given inputs.
    Workdir { inputs: Vec<String> },
    /// Find scan candidates (local repositories, your GitHub repositories) and record them as drafts.
    Discover {
        /// Directories to search for git repositories (default: `ghq root`).
        #[arg(long = "root")]
        roots: Vec<PathBuf>,
        /// GitHub owners to list (default: you and your organisations, via gh).
        #[arg(long = "owner")]
        owners: Vec<String>,
        /// Only local repositories.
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

fn main() {
    if let Err(e) = real_main() {
        eprintln!("parsentry: {e:#}");
        std::process::exit(2);
    }
}

fn real_main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Scan {
            inputs,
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
        } => {
            let lang = lang
                .or_else(harness::configured_language)
                .unwrap_or_else(|| "en".into());
            let workdir = workdir.unwrap_or_else(|| scan::default_workdir(&inputs));
            // Frameworks are inputs too: `framework:<id>` or a catalog file.
            let (fws, inputs_for_corpus) = frameworks::from_inputs(&inputs)?;
            std::fs::create_dir_all(&workdir)?;
            let drive = harness || agent.is_some();
            let profiles = if drive {
                harness::profiles(agent.as_deref())?
            } else {
                vec![]
            };
            let rerun = if drive {
                String::new()
            } else if lang == "en" {
                rerun_command(&inputs, &workdir)
            } else {
                rerun_command(&inputs, &workdir).replacen(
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
                fetch_tlc: fetch_tlc || drive,
                tlc_timeout: Duration::from_secs(tlc_timeout),
            };
            let pool = harness::Pool {
                profiles,
                events: &s.events,
                workdir: s.workdir.clone(),
                jobs,
            };
            let result = drive_scan(&s, &pool, drive, max_rounds, json, fail_on_error);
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
        Cmd::Discover {
            roots,
            owners,
            no_github,
            max_age_days,
            min_score,
            limit,
            max_api_calls,
            json,
        } => {
            let roots = if roots.is_empty() {
                discover::ghq_root().into_iter().collect()
            } else {
                roots
            };
            let opts = discover::Options {
                roots,
                owners,
                github: !no_github,
                max_api_calls,
                max_age_days,
                min_score,
                limit,
            };
            let store = store::Store::open_default()?;
            let found = discover::discover(&opts, &mut |l| eprintln!("{l}"));
            let (new, updated) = discover::save(&store, &found)?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "new": new, "updated": updated, "candidates": found })
                );
            } else {
                for c in &found {
                    println!(
                        "{:>4}  {:<7} {}  — {}",
                        c.score, c.source, c.title, c.reason
                    );
                }
                println!(
                    "{} candidates ({new} new drafts, {updated} refreshed)",
                    found.len()
                );
            }
            Ok(())
        }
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
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "config": harness::config_path(), "configured": harness::config_path().is_file(), "language": harness::configured_language().unwrap_or_else(|| "en".into()), "profiles": profiles })
                );
                return Ok(());
            }
            println!("config: {}", harness::config_path().display());
            for p in profiles {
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
        Cmd::Workdir { inputs } => {
            println!("{}", scan::default_workdir(&inputs).display());
            Ok(())
        }
    }
}

fn rerun_command(inputs: &[String], workdir: &std::path::Path) -> String {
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
