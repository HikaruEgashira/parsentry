//! parsentry v4 — spec-driven threat modeling scanner.

mod events;
mod findings;
mod input;
mod model;
mod prompt;
mod report;
mod runtime;
mod scan;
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
    /// Run the next phase of a scan. Without --agent, print the prompt for the
    /// calling agent and exit; with --agent, drive that CLI until complete.
    Scan {
        /// Inputs: paths (files or directories), owner/repo, or git URLs. Mix freely.
        #[arg(required = true)]
        inputs: Vec<String>,
        /// Work directory holding the scan state (default: user cache dir).
        #[arg(long, env = "PARSENTRY_WORKDIR")]
        workdir: Option<PathBuf>,
        /// Agent command that reads a prompt on stdin, e.g. "claude -p --permission-mode acceptEdits".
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
    /// Print the default work directory for the given inputs.
    Workdir { inputs: Vec<String> },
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
            agent,
            jobs,
            max_rounds,
            fetch_tlc,
            tlc_timeout,
            json,
            fail_on_error,
        } => {
            let workdir = workdir.unwrap_or_else(|| scan::default_workdir(&inputs));
            let rerun = if agent.is_some() {
                String::new()
            } else {
                rerun_command(&inputs, &workdir)
            };
            let s = scan::Scan {
                inputs,
                events: events::Events::new(Some(workdir.join("events.jsonl")), json),
                workdir,
                rerun,
                fetch_tlc: fetch_tlc || agent.is_some(),
                tlc_timeout: Duration::from_secs(tlc_timeout),
            };
            let mut rounds = 0;
            loop {
                match s.step()? {
                    scan::Step::Complete(sum) => {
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
                        let Some(agent) = &agent else {
                            // Agent-skill mode: the caller is the agent.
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
                        };
                        rounds += 1;
                        if rounds > max_rounds {
                            bail!("gave up after {max_rounds} agent rounds in phase {phase}");
                        }
                        runtime::run(agent, &prompts, jobs, &s.events)?;
                    }
                }
            }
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
