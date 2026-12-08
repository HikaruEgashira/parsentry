//! The scan state machine. Each call to [`step`] inspects the work directory,
//! runs every deterministic phase it can (ingest, model check, report), and
//! stops at the first phase that needs the agent, returning its prompt(s).
//!
//! ```text
//! ingest ─▶ model ─▶ check ─┬▶ fix (spec errors, ≤3 attempts) ─▶ check
//!  (det.)  (agent)  (TLC)   └▶ conformance (agent, per threat) ─▶ report (det.)
//! ```
//!
//! State lives in files, so the agent can be any CLI and a scan can resume
//! after a crash. Keys (content hashes) decide what is stale.

use crate::events::Events;
use crate::findings::{self, Finding, ModelRun, Review};
use crate::input::{self, Artifact, Kind};
use crate::inventory::{self, AssetReview, Inventory};
use crate::model::ThreatModel;
use crate::{prompt, report, tlc};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const COMPLETE: &str = "PARSENTRY_SCAN_COMPLETE";
const MAX_FIX_ATTEMPTS: u32 = 3;

pub struct Scan {
    pub inputs: Vec<String>,
    pub workdir: PathBuf,
    pub rerun: String,
    /// `en` | `ja`: language of agent-written text and the report.
    pub lang: String,
    /// Frameworks the evaluation is mapped onto.
    pub frameworks: Vec<crate::frameworks::Framework>,
    pub fetch_tlc: bool,
    pub tlc_timeout: Duration,
    pub events: Events,
    /// A hand-written model (`--model <dir>`: `threat-model.json` and its specs). It is
    /// the fixed input: validated and checked, never written or repaired by an agent.
    pub fixed_model: Option<PathBuf>,
    /// `--check-results`: CI results for deterministic checks (terraform test -json, or
    /// `{ "<check id>": "pass" | "fail" }`).
    pub check_results: Vec<PathBuf>,
    /// Checks run once per process: later steps of the same run reuse `verify.json`.
    pub verified: std::sync::atomic::AtomicBool,
    /// `--no-agent`: never stop for an agent. Phases that need one are skipped; the verdict
    /// comes from TLC and the deterministic checks alone (headless CI).
    pub no_agent: bool,
}

#[derive(Debug)]
pub enum Step {
    /// The agent must act; `prompts` run in parallel, then `step` again.
    Agent {
        phase: &'static str,
        prompts: Vec<Task>,
    },
    Complete(Summary),
}

/// Assets per asset-review task.
const ASSET_BATCH: usize = 10;
enum AuditStep {
    Done,
    Again,
    Agent(Task),
}

/// The audit session's output.
#[derive(Debug, Clone, Deserialize, Default)]
struct AuditResult {
    #[serde(default)]
    sessions: Vec<AuditVerdict>,
    /// New scope notes, or uses of existing ones (`same_as`).
    #[serde(default)]
    lessons: Vec<NewLesson>,
    /// Mark: which of the shown notes the sessions applied, broke, or did not need.
    #[serde(default)]
    memory: Vec<MemoryUse>,
    #[serde(default)]
    harness: Vec<HarnessChange>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum NewLesson {
    Text(String),
    Note {
        #[serde(default)]
        text: String,
        /// `target` (this system) or `global` (any scan).
        #[serde(default)]
        scope: String,
        /// The id of a shown note this one repeats: counted as its use instead.
        same_as: Option<i64>,
    },
}

#[derive(Debug, Clone, Deserialize)]
struct MemoryUse {
    id: i64,
    /// applied | violated | irrelevant
    #[serde(rename = "use")]
    used: String,
}

/// Capacity of a target's notes and of the global ones.
const TARGET_NOTES: usize = 7;
const GLOBAL_NOTES: usize = 5;

/// The scan's targets: its inputs without frameworks and active scopes, sorted.
fn targets_of(inputs: &[String]) -> Vec<String> {
    let mut v: Vec<String> = inputs
        .iter()
        .filter(|i| !i.starts_with("framework:") && !i.starts_with("active:"))
        .cloned()
        .collect();
    v.sort();
    v
}

/// A change to a harness profile the audit asks for (model / effort only).
#[derive(Debug, Clone, Deserialize)]
struct HarnessChange {
    profile: String,
    model: Option<String>,
    effort: Option<String>,
    #[serde(default)]
    reason: String,
}

#[derive(Debug, Clone, Deserialize)]
struct AuditVerdict {
    task: String,
    /// ok | deepen | reexplore
    action: String,
    #[serde(default)]
    reasons: Vec<String>,
    #[serde(default)]
    instructions: String,
}

/// The configured profiles as the audit sees them: name, model, effort.
fn harness_profiles() -> String {
    crate::harness::profiles(None)
        .map(|ps| {
            ps.iter()
                .map(|p| {
                    format!(
                        "- `{}`: model {}, effort {}",
                        p.name,
                        p.model.as_deref().unwrap_or("default"),
                        p.effort.as_deref().unwrap_or("default")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

/// The audit's instructions for a task, while newer than its result.
fn audit_feedback(dir: &Path) -> Option<String> {
    let f = dir.join("audit.feedback");
    (f.is_file() && newer(&f, &dir.join("result.json")))
        .then(|| read(&f))
        .flatten()
}

/// Follow-up rounds after reviewing an exploration's result and transcript.
/// Scope notes carried into every prompt: few, so they do not blur the task.
const MAX_LESSONS: usize = 7;
const REVIEW_ROUNDS: u32 = 2;

/// Gaps in an asset review: pairs without a verdict, verdicts without a cited line, assets whose
/// defining file the agent never opened, and unknowns to dig into.
fn audit_asset_review(
    items: &[(&inventory::Asset, Vec<&crate::model::Requirement>)],
    review: &AssetReview,
    paths: &[(String, String)],
    opened: &[String],
) -> Vec<String> {
    let mut gaps = Vec::new();
    for (a, reqs) in items {
        for q in reqs {
            match review
                .verdicts
                .iter()
                .find(|v| v.asset == a.id && v.requirement == q.id)
            {
                None => gaps.push(format!("{} × {}: no verdict", a.id, q.id)),
                Some(v) if v.verdict == "unknown" => gaps.push(format!(
                    "{} × {}: unknown — dig further (callers, filters, models, config) or name the missing input",
                    a.id, q.id
                )),
                Some(v) if v.artifact.is_none() || v.line.is_none() => gaps.push(format!(
                    "{} × {}: {} without artifact and line",
                    a.id, q.id, v.verdict
                )),
                _ => {}
            }
        }
        let file = a.location.as_ref().and_then(|l| {
            paths
                .iter()
                .find(|(id, _)| id == &l.artifact)
                .map(|(_, p)| p.clone())
        });
        if let Some(f) = file {
            let parts: Vec<&str> = f.rsplit('/').take(2).collect();
            let tail = match parts.as_slice() {
                [name, dir] => format!("{dir}/{name}"),
                _ => f.clone(),
            };
            if !opened.iter().any(|o| o.contains(&tail)) {
                gaps.push(format!("{}: its file {f} was never opened", a.id));
            }
        }
    }
    gaps
}

#[derive(Debug, Clone)]
pub struct Task {
    pub id: String,
    pub prompt: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Summary {
    pub result: String,
    pub requirements: usize,
    pub findings: usize,
    pub errors: usize,
    pub report: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct VerifyFile {
    key: String,
    outcomes: Vec<crate::verify::Outcome>,
}

#[derive(Serialize, Deserialize)]
struct CheckFile {
    key: String,
    runs: Vec<ModelRun>,
    #[serde(default)]
    fix_attempts: u32,
}

impl Scan {
    fn p(&self, rel: &str) -> PathBuf {
        self.workdir.join(rel)
    }
    /// A new work directory starts from the latest complete scan of the same targets (the
    /// frameworks may differ): its model and findings become `previous/`, the baseline.
    fn seed_from_past(&self) -> Result<()> {
        let Some(store) = &self.events.store else {
            return Ok(());
        };
        let targets = targets_of;
        let ours = targets(&self.inputs);
        if ours.is_empty() {
            return Ok(());
        }
        let here = self.workdir.canonicalize().unwrap_or(self.workdir.clone());
        for (id, workdir, inputs, status, ..) in store.scans()? {
            let wd = PathBuf::from(&workdir);
            if status != "complete" || wd.canonicalize().ok().as_ref() == Some(&here) {
                continue;
            }
            let theirs: Vec<String> = serde_json::from_str(&inputs).unwrap_or_default();
            let model = wd.join("model");
            if targets(&theirs) != ours || !model.join("threat-model.json").is_file() {
                continue;
            }
            let prev = self.p("previous");
            copy_dir(&model, &prev.join("model"))?;
            if wd.join("findings.json").is_file() {
                std::fs::copy(wd.join("findings.json"), prev.join("findings.json"))?;
            }
            self.events.emit(
                "phase",
                serde_json::json!({ "phase": "model-diff", "seeded_from": id }),
            );
            break;
        }
        Ok(())
    }

    fn model_dir(&self) -> PathBuf {
        self.p("model")
    }

    /// Keep the previous result, count the round, and say what to fix.
    fn follow_up(&self, dir: &Path, result: &Path, gaps: &[String]) -> Result<String> {
        let round: u32 = read(&dir.join("review.round"))
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        std::fs::copy(result, dir.join("previous.json"))?;
        std::fs::write(dir.join("review.round"), (round + 1).to_string())?;
        let _ = std::fs::remove_file(dir.join("audit.feedback"));
        let _ = std::fs::remove_file(result);
        let text = prompt::follow_up(round + 1, &dir.join("previous.json"), gaps);
        // The prompt file is rewritten by the caller's text through Task.file; keep it current.
        Ok(text)
    }

    /// The audit session: `None` when its result covers the current explorations.
    fn audit(&self, audited: &[(String, PathBuf)]) -> Result<AuditStep> {
        let dir = self.p("audit");
        std::fs::create_dir_all(&dir)?;
        let k = key_of(audited.iter().map(|(id, d)| {
            format!(
                "{id} {}",
                read(&d.join("result.json"))
                    .map(|s| key_of(std::iter::once(s)))
                    .unwrap_or_default()
            )
        }));
        let result = dir.join("result.json");
        if read(&dir.join("prompt.key")).as_deref() == Some(&k)
            && let Some(a) =
                read(&result).and_then(|s| serde_json::from_str::<AuditResult>(&s).ok())
            && newer(&result, &dir.join("prompt.md"))
        {
            // Applied once per result: re-entering the step must not count its marks or send-backs again.
            if read(&dir.join("applied.key")).as_deref() == Some(&k) {
                return Ok(AuditStep::Done);
            }
            let sent = self.apply_audit(&a, audited)?;
            std::fs::write(dir.join("applied.key"), &k)?;
            return Ok(if sent > 0 {
                AuditStep::Again
            } else {
                AuditStep::Done
            });
        }
        let rounds: u32 = read(&dir.join("audit.round"))
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        if rounds > REVIEW_ROUNDS {
            return Ok(AuditStep::Done);
        }
        std::fs::write(dir.join("audit.round"), (rounds + 1).to_string())?;
        // What each session did: its runs, tool calls, sandbox log and result.
        let store = self.events.store.as_ref();
        let mut sessions = Vec::new();
        for (id, d) in audited {
            let (tools, guard) = match store {
                Some(s) => (
                    s.tool_inputs(&self.events.scan, id)?,
                    s.guard_log(&self.events.scan, id)?,
                ),
                None => (vec![], vec![]),
            };
            let cut = |v: Vec<String>| -> Vec<String> {
                v.into_iter()
                    .map(|x| x.chars().take(400).collect())
                    .take(200)
                    .collect()
            };
            sessions.push(serde_json::json!({
                "task": id,
                "prompt": d.join("prompt.md"),
                "result": d.join("result.json"),
                "round": read(&d.join("review.round")).unwrap_or_else(|| "0".into()).trim(),
                "tool_calls": cut(tools),
                "sandbox_log": cut(guard),
            }));
        }
        std::fs::write(
            dir.join("sessions.json"),
            serde_json::to_vec_pretty(&sessions)?,
        )?;
        let shown = self.memories(MAX_LESSONS);
        std::fs::write(dir.join("memory.json"), serde_json::to_vec_pretty(&shown)?)?;
        let text = prompt::audit(
            &dir.join("sessions.json"),
            &result,
            &harness_profiles(),
            &shown,
        ) + &self.context();
        std::fs::write(dir.join("prompt.md"), &text)?;
        std::fs::write(dir.join("prompt.key"), &k)?;
        let _ = std::fs::remove_file(&result);
        Ok(AuditStep::Agent(Task {
            id: "audit".into(),
            prompt: text,
            file: dir.join("prompt.md"),
        }))
    }

    /// Lessons to memory; sessions to send back get their instructions as feedback.
    fn apply_audit(&self, a: &AuditResult, audited: &[(String, PathBuf)]) -> Result<usize> {
        let memory = self.collect_memory(a)?;
        for h in &a.harness {
            let r = crate::harness::tune(&h.profile, h.model.as_deref(), h.effort.as_deref());
            self.events.emit(
                "review",
                serde_json::json!({ "task": "audit", "harness": h.profile, "model": h.model, "effort": h.effort,
                    "reason": h.reason, "applied": r.is_ok(), "error": r.err().map(|e| format!("{e:#}")) }),
            );
        }
        let mut sent = 0;
        for v in a.sessions.iter().filter(|v| v.action != "ok") {
            let Some((_, d)) = audited.iter().find(|(id, _)| id == &v.task) else {
                continue;
            };
            let round: u32 = read(&d.join("review.round"))
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0);
            if round >= REVIEW_ROUNDS {
                continue;
            }
            std::fs::write(
                d.join("audit.feedback"),
                format!(
                    "audit ({}): {} — {}",
                    v.action,
                    v.reasons.join("; "),
                    v.instructions
                ),
            )?;
            sent += 1;
        }
        self.events.emit(
            "review",
            serde_json::json!({ "task": "audit", "sessions": a.sessions.len(), "sent_back": sent, "memory": memory }),
        );
        Ok(sent)
    }

    /// Scopes of the agents' memory this scan reads: global and its target.
    fn memory_scopes(&self) -> Vec<String> {
        let t = targets_of(&self.inputs);
        let mut v = vec!["global".to_string()];
        if !t.is_empty() {
            v.push(format!("target:{}", &key_of(t.into_iter())[..12]));
        }
        v
    }

    fn memories(&self, limit: usize) -> Vec<crate::store::Memory> {
        self.events
            .store
            .as_ref()
            .and_then(|s| s.memories(&self.memory_scopes(), limit).ok())
            .unwrap_or_default()
    }

    /// Mark the shown notes from the audit's verdicts, allocate its new ones, then sweep each scope.
    fn collect_memory(&self, a: &AuditResult) -> Result<serde_json::Value> {
        let Some(s) = &self.events.store else {
            return Ok(serde_json::Value::Null);
        };
        let shown: Vec<crate::store::Memory> = read(&self.p("audit").join("memory.json"))
            .and_then(|t| serde_json::from_str::<Vec<serde_json::Value>>(&t).ok())
            .map(|v| {
                v.into_iter()
                    .filter_map(|m| {
                        Some(crate::store::Memory {
                            id: m["id"].as_i64()?,
                            scope: m["scope"].as_str()?.into(),
                            lesson: String::new(),
                            generation: String::new(),
                            hits: 0,
                            idle: 0,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let scopes = self.memory_scopes();
        let target = scopes.get(1).cloned().unwrap_or_else(|| "global".into());
        let mut used: Vec<i64> = a
            .memory
            .iter()
            .filter(|m| m.used == "applied" || m.used == "violated")
            .map(|m| m.id)
            .collect();
        let mut added = 0;
        for l in &a.lessons {
            match l {
                NewLesson::Note {
                    same_as: Some(id), ..
                } => used.push(*id),
                NewLesson::Text(t) => {
                    s.add_memory(&target, t, &self.events.scan)?;
                    added += 1;
                }
                NewLesson::Note { text, scope, .. } => {
                    s.add_memory(
                        if scope == "global" { "global" } else { &target },
                        text,
                        &self.events.scan,
                    )?;
                    added += 1;
                }
            }
        }
        for m in &shown {
            s.mark_memory(m.id, used.contains(&m.id), &self.events.scan)?;
        }
        let mut swept = 0;
        for sc in &scopes {
            swept += s.sweep_memory(
                sc,
                if sc == "global" {
                    GLOBAL_NOTES
                } else {
                    TARGET_NOTES
                },
            )?;
        }
        Ok(
            serde_json::json!({ "shown": shown.len(), "used": used.len(), "added": added, "swept": swept }),
        )
    }

    /// Context shared by every prompt: language, human triage of this target's scans, active scope.
    fn context(&self) -> String {
        let same: Vec<String> = self
            .events
            .store
            .as_ref()
            .and_then(|s| s.scans().ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|r| {
                targets_of(&serde_json::from_str::<Vec<String>>(&r.2).unwrap_or_default())
                    == targets_of(&self.inputs)
            })
            .map(|r| r.0)
            .chain(std::iter::once(self.events.scan.clone()))
            .collect();
        let lessons = self
            .events
            .store
            .as_ref()
            .and_then(|s| s.lessons(&same, 30).ok())
            .unwrap_or_default();
        prompt::context(&self.lang, &lessons, &self.workdir)
            + &crate::active::Scope::load(&self.workdir)
                .map(|s| s.prompt())
                .unwrap_or_default()
    }

    /// Context plus the memory's notes for this scan's scopes.
    fn extra(&self) -> String {
        let notes: Vec<String> = self
            .memories(MAX_LESSONS)
            .into_iter()
            .map(|m| m.lesson)
            .collect();
        self.context() + &prompt::agent_lessons(&notes)
    }

    pub fn step(&self) -> Result<Step> {
        std::fs::create_dir_all(&self.workdir)?;
        let corpus = self.ingest()?;
        // Input ControlCatalogs must conform to Gemara's #ControlCatalog.
        let catalogs = self.catalogs(&corpus)?;
        let corpus_key = key_of(corpus.iter().map(|a| format!("{} {}", a.id, a.sha256)));

        let (inventory, model) = if let Some(src) = &self.fixed_model {
            (None, self.fixed(src)?)
        } else {
            // ---- inventory ---------------------------------------------------
            // Enumerate assets (services, endpoints, tables, …) from code, IaC and
            // interface definitions, with how each handles personal data.
            let has_code = corpus.iter().any(|a| {
                matches!(
                    a.kind,
                    Kind::Source | Kind::Infrastructure | Kind::Interface | Kind::Manifest
                )
            });
            // Without an agent there is no inventory: it only feeds the model and asset reviews.
            let inventory: Option<Inventory> = if has_code && !self.no_agent {
                let path = self.p("inventory.json");
                let loaded = path.is_file().then(|| {
                    std::fs::read_to_string(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|t| Ok(serde_json::from_str::<Inventory>(&t)?))
                });
                let errors: Vec<String> = match &loaded {
                    None => vec![],
                    Some(Err(e)) => vec![format!("inventory.json does not parse: {e}")],
                    Some(Ok(i)) => i.validate(),
                };
                let ok_key = |k: &str| read(&self.p(k)).as_deref() == Some(&corpus_key);
                match loaded {
                    Some(Ok(i))
                        if errors.is_empty()
                            && (ok_key("inventory.key") || ok_key("inventory.pending_key")) =>
                    {
                        std::fs::write(self.p("inventory.key"), &corpus_key)?;
                        Some(i)
                    }
                    _ => {
                        std::fs::write(self.p("inventory.pending_key"), &corpus_key)?;
                        let text = prompt::inventory(
                            &self.workdir,
                            &prompt::corpus_table(&corpus, &self.p("text")),
                            &path,
                            &errors,
                            &self.rerun,
                        ) + &self.extra();
                        self.events.emit(
                            "phase",
                            serde_json::json!({ "phase": "inventory", "errors": errors }),
                        );
                        return Ok(Step::Agent {
                            phase: "inventory",
                            prompts: vec![self.task("inventory", text, "inventory.prompt.md")?],
                        });
                    }
                }
            } else {
                None
            };
            // The model depends on the inventory too.
            let corpus_key = match &inventory {
                Some(i) => key_of([corpus_key, serde_json::to_string(i)?].into_iter()),
                None => corpus_key,
            };

            // ---- model -------------------------------------------------------
            let model_path = self.model_dir().join("threat-model.json");
            let accepted = read(&self.p("model.key"));
            if accepted.is_none() && !self.p("previous").exists() {
                self.seed_from_past()?;
            }
            if accepted.is_some()
                && accepted.as_deref() != Some(&corpus_key)
                && read(&self.p("model.pending_key")).as_deref() != Some(&corpus_key)
            {
                // Inputs changed: keep the old model and findings as the baseline.
                self.events
                    .emit("phase", serde_json::json!({ "phase": "model-diff" }));
                let prev = self.p("previous");
                let _ = std::fs::remove_dir_all(&prev);
                std::fs::create_dir_all(&prev)?;
                copy_dir(&self.model_dir(), &prev.join("model"))?;
                if self.p("findings.json").is_file() {
                    std::fs::copy(self.p("findings.json"), prev.join("findings.json"))?;
                }
            }
            let loaded = model_path.is_file().then(|| ThreatModel::load(&model_path));
            let errors: Vec<String> = match &loaded {
                None => vec![],
                Some(Err(e)) => vec![format!("threat-model.json does not parse: {e}")],
                Some(Ok(m)) => {
                    let code: Vec<String> = corpus
                        .iter()
                        .filter(|a| {
                            matches!(a.kind, Kind::Source | Kind::Infrastructure | Kind::Pipeline)
                        })
                        .map(|a| a.id.clone())
                        .collect();
                    let mut e = m.validate_with(&self.model_dir(), &code);
                    // Checks run commands: only a model a person wrote may define them.
                    for t in m.traceability.iter().filter(|t| !t.checks.is_empty()) {
                        e.push(format!(
                            "traceability {}: checks are taken only from a hand-written model (--model); remove them",
                            t.requirement
                        ));
                    }
                    e
                }
            };
            let model = match loaded {
                Some(Ok(m))
                    if errors.is_empty()
                        && (accepted.as_deref() == Some(&corpus_key)
                            || read(&self.p("model.pending_key")).as_deref()
                                == Some(&corpus_key)) =>
                {
                    std::fs::write(self.p("model.key"), &corpus_key)?;
                    m
                }
                _ if self.no_agent => {
                    anyhow::bail!(
                        "no threat model for these inputs, and --no-agent cannot have one written{}; give a hand-written model with --model <dir>",
                        if errors.is_empty() {
                            String::new()
                        } else {
                            format!(
                                " (the one in the work directory is invalid: {})",
                                errors.join("; ")
                            )
                        }
                    );
                }
                _ => {
                    std::fs::write(self.p("model.pending_key"), &corpus_key)?;
                    std::fs::create_dir_all(self.model_dir().join("spec"))?;
                    let prev = self.p("previous/model/threat-model.json");
                    let text = prompt::model(&prompt::ModelCtx {
                        workdir: &self.workdir,
                        model_dir: &self.model_dir(),
                        corpus: &prompt::corpus_table(&corpus, &self.p("text")),
                        errors: &errors,
                        previous: prev.is_file().then_some(prev.as_path()),
                        rerun: &self.rerun,
                    }) + &prompt::inventory_note(
                        inventory
                            .as_ref()
                            .map(|_| self.p("inventory.json"))
                            .as_deref(),
                    ) + &crate::frameworks::prompt_section(&self.frameworks)
                        + &self.extra();
                    self.events.emit(
                        "phase",
                        serde_json::json!({ "phase": "model", "errors": errors }),
                    );
                    return Ok(Step::Agent {
                        phase: "model",
                        prompts: vec![self.task("model", text, "model.prompt.md")?],
                    });
                }
            };
            (inventory, model)
        };

        // ---- verify ------------------------------------------------------
        // Deterministic checks (no LLM): scripts, terraform tests, workflow runs.
        let outcomes = self.verify(&model)?;

        // ---- check -------------------------------------------------------
        let spec_key = key_of(
            model
                .specs
                .iter()
                .flat_map(|s| {
                    std::iter::once(s.module.clone())
                        .chain(s.models.iter().map(|m| m.config.clone()))
                })
                .map(|rel| {
                    format!(
                        "{rel} {}",
                        read(&self.model_dir().join(&rel))
                            .map(|c| input::sha256(c.as_bytes()))
                            .unwrap_or_default()
                    )
                })
                .chain(std::iter::once(serde_json::to_string(&model.specs)?)),
        );
        let prev_check: Option<CheckFile> =
            read(&self.p("check.json")).and_then(|s| serde_json::from_str(&s).ok());
        let check = match prev_check {
            Some(c) if c.key == spec_key => c,
            prev => {
                let runs = self.model_check(&model)?;
                let attempts = prev.map(|p| p.fix_attempts).unwrap_or(0);
                let c = CheckFile {
                    key: spec_key,
                    runs,
                    fix_attempts: attempts,
                };
                std::fs::write(self.p("check.json"), serde_json::to_string_pretty(&c)?)?;
                c
            }
        };
        // No Java or jar: a scan without model checking is not a result. Fail instead of reporting it.
        if let Some(r) = check
            .runs
            .iter()
            .find(|r| r.result.outcome == tlc::Outcome::Unavailable)
        {
            let _ = std::fs::remove_file(self.p("check.json"));
            anyhow::bail!(
                "TLC could not run ({}): install Java and run `parsentry setup`",
                r.result.errors.join("; ")
            );
        }
        let broken: Vec<(String, String, String)> = check
            .runs
            .iter()
            // A timeout is a model too large to explore: the fix phase shrinks it like a broken one.
            .filter(|r| {
                matches!(
                    r.result.outcome,
                    tlc::Outcome::Error | tlc::Outcome::Timeout
                )
            })
            .map(|r| {
                (
                    r.module.clone(),
                    r.config.clone(),
                    r.result.errors.join("\n"),
                )
            })
            .collect();
        // A hand-written model is not repaired: its errors are findings.
        if !broken.is_empty()
            && self.fixed_model.is_none()
            && !self.no_agent
            && check.fix_attempts < MAX_FIX_ATTEMPTS
        {
            let attempt = check.fix_attempts + 1;
            let c = CheckFile {
                fix_attempts: attempt,
                ..check
            };
            std::fs::write(self.p("check.json"), serde_json::to_string_pretty(&c)?)?;
            let text =
                prompt::fix(&self.model_dir(), &broken, attempt, &self.rerun) + &self.extra();
            self.events.emit(
                "phase",
                serde_json::json!({ "phase": "fix", "attempt": attempt }),
            );
            return Ok(Step::Agent {
                phase: "fix",
                prompts: vec![self.task("fix", text, "fix.prompt.md")?],
            });
        }

        // ---- conformance -------------------------------------------------
        let mut pending = Vec::new();
        let mut audited: Vec<(String, PathBuf)> = Vec::new();
        let mut reviews: Vec<(String, Review)> = Vec::new();
        // Threats whose review was skipped (--no-agent): neither run nor read from an earlier
        // run, so no LLM judgement enters the verdict.
        let mut unreviewed: Vec<&crate::model::Threat> = Vec::new();
        for t in &model.threats {
            let paths: Vec<(String, String)> = t
                .locations
                .iter()
                .filter_map(|l| corpus.iter().find(|a| a.id == l.artifact))
                .filter(|a| a.kind != Kind::FormalSpec)
                .map(|a| (a.id.clone(), a.path.display().to_string()))
                .collect();
            if paths.is_empty() {
                continue;
            }
            if self.no_agent {
                unreviewed.push(t);
                continue;
            }
            let dir = self.p(&format!("conformance/{}", sanitize(&t.id)));
            std::fs::create_dir_all(&dir)?;
            let k = key_of(
                std::iter::once(serde_json::to_string(t)?).chain(
                    paths
                        .iter()
                        .filter_map(|(id, _)| corpus.iter().find(|a| &a.id == id))
                        .map(|a| a.sha256.clone()),
                ),
            );
            let result = dir.join("result.json");
            let done = read(&dir.join("prompt.key")).as_deref() == Some(&k)
                && read(&result)
                    .and_then(|s| serde_json::from_str::<Review>(&s).ok())
                    .is_some()
                && newer(&result, &dir.join("prompt.md"));
            if done {
                if let Some(fb) = audit_feedback(&dir) {
                    let text = prompt::conformance(&model, t, &self.model_dir(), &result, &paths)
                        + &self.follow_up(&dir, &result, &[fb])?
                        + &self.extra();
                    std::fs::write(dir.join("prompt.md"), &text)?;
                    pending.push(Task {
                        id: t.id.clone(),
                        prompt: text,
                        file: dir.join("prompt.md"),
                    });
                    continue;
                }
                audited.push((t.id.clone(), dir.clone()));
                reviews.push((t.id.clone(), serde_json::from_str(&read(&result).unwrap())?));
                continue;
            }
            let _ = std::fs::remove_file(dir.join("review.round"));
            let text =
                prompt::conformance(&model, t, &self.model_dir(), &result, &paths) + &self.extra();
            std::fs::write(dir.join("prompt.md"), &text)?;
            std::fs::write(dir.join("prompt.key"), &k)?;
            let _ = std::fs::remove_file(&result);
            pending.push(Task {
                id: t.id.clone(),
                prompt: text,
                file: dir.join("prompt.md"),
            });
        }
        // Asset reviews: per service, does each asset comply with each requirement
        // that applies to it? Runs in the same parallel round as conformance.
        let mut asset_reviews: Vec<AssetReview> = Vec::new();
        // Model checking decides where to explore: only requirements the design checks did not
        // settle (violated, needs review, not run) send their assets to the agents.
        let explore: std::collections::HashSet<String> = {
            let tlc = findings::from_checks(&model, &check.runs);
            findings::evaluate(&model, &check.runs, &tlc, &outcomes)
                .into_iter()
                .filter(|r| r.result != "Passed")
                .map(|r| r.requirement)
                .collect()
        };
        if let Some(inv) = &inventory {
            for (group, assets) in inv.groups() {
                let items: Vec<(&inventory::Asset, Vec<&crate::model::Requirement>)> = assets
                    .iter()
                    .map(|a| {
                        let mut r = inventory::applicable(&model, a);
                        r.retain(|q| explore.contains(&q.id));
                        (*a, r)
                    })
                    .filter(|(_, r)| !r.is_empty())
                    .collect();
                if items.is_empty() {
                    continue;
                }
                // Small batches, kept together by defining file: each task can open every
                // asset's code, and the batches run in parallel.
                let mut items = items;
                items.sort_by(|(a, _), (b, _)| {
                    let at = |x: &inventory::Asset| x.location.as_ref().map(|l| l.artifact.clone());
                    at(a).cmp(&at(b)).then_with(|| a.id.cmp(&b.id))
                });
                let batches: Vec<_> = items.chunks(ASSET_BATCH).collect();
                for (n, items) in batches.iter().enumerate() {
                    let group = if batches.len() > 1 {
                        format!("{group}-{:02}", n + 1)
                    } else {
                        group.clone()
                    };
                    let dir = self.p(&format!("assets/{}", sanitize(&group)));
                    std::fs::create_dir_all(&dir)?;
                    let locs: Vec<&str> = items
                        .iter()
                        .filter_map(|(a, _)| a.location.as_ref().map(|l| l.artifact.as_str()))
                        .collect();
                    let k = key_of(
                        std::iter::once(serde_json::to_string(
                            &items
                                .iter()
                                .map(|(a, r)| {
                                    (a, r.iter().map(|x| (&x.id, &x.text)).collect::<Vec<_>>())
                                })
                                .collect::<Vec<_>>(),
                        )?)
                        .chain(
                            corpus
                                .iter()
                                .filter(|a| locs.contains(&a.id.as_str()))
                                .map(|a| a.sha256.clone()),
                        ),
                    );
                    let result = dir.join("result.json");
                    let task_id = format!("assets-{}", sanitize(&group));
                    let paths: Vec<(String, String)> = corpus
                        .iter()
                        .filter(|a| locs.contains(&a.id.as_str()))
                        .map(|a| (a.id.clone(), a.path.display().to_string()))
                        .collect();
                    let same_key = read(&dir.join("prompt.key")).as_deref() == Some(&k);
                    let written = read(&result)
                        .and_then(|s| serde_json::from_str::<AssetReview>(&s).ok())
                        .filter(|_| newer(&result, &dir.join("prompt.md")));
                    if let (true, Some(review)) = (same_key, written) {
                        // Review the exploration: its result against the assets, and its transcript
                        // against their code. Gaps send the task back with them, up to a limit.
                        let opened = self
                            .events
                            .store
                            .as_ref()
                            .map(|s| s.tool_inputs(&self.events.scan, &task_id))
                            .transpose()?
                            .unwrap_or_default();
                        let mut gaps = audit_asset_review(items, &review, &paths, &opened);
                        gaps.extend(audit_feedback(&dir));
                        let round: u32 = read(&dir.join("review.round"))
                            .and_then(|s| s.trim().parse().ok())
                            .unwrap_or(0);
                        self.events.emit(
                            "review",
                            serde_json::json!({ "task": task_id, "round": round, "gaps": gaps.len() }),
                        );
                        if gaps.is_empty() || round >= REVIEW_ROUNDS {
                            let _ = std::fs::remove_file(dir.join("audit.feedback"));
                            audited.push((task_id.clone(), dir.clone()));
                            asset_reviews.push(review);
                            continue;
                        }
                        let text = prompt::asset_review(&group, items, &paths, &result)
                            + &self.follow_up(&dir, &result, &gaps)?
                            + &self.extra();
                        std::fs::write(dir.join("prompt.md"), &text)?;
                        pending.push(Task {
                            id: task_id,
                            prompt: text,
                            file: dir.join("prompt.md"),
                        });
                        continue;
                    }
                    let text = prompt::asset_review(&group, items, &paths, &result) + &self.extra();
                    std::fs::write(dir.join("prompt.md"), &text)?;
                    std::fs::write(dir.join("prompt.key"), &k)?;
                    let _ = std::fs::remove_file(dir.join("review.round"));
                    let _ = std::fs::remove_file(&result);
                    pending.push(Task {
                        id: task_id,
                        prompt: text,
                        file: dir.join("prompt.md"),
                    });
                }
            }
        }
        if !pending.is_empty() {
            let mut explore: Vec<&String> = explore.iter().collect();
            explore.sort();
            self.events.emit("phase", serde_json::json!({ "phase": "conformance", "pending": pending.iter().map(|t| &t.id).collect::<Vec<_>>(), "explore": explore }));
            return Ok(Step::Agent {
                phase: "conformance",
                prompts: pending,
            });
        }

        // ---- audit -------------------------------------------------------
        // An agent session reviews the explorations: their transcripts, results and the
        // sandbox's file and network log. Misaligned or shallow sessions go back with its
        // instructions; its lessons are kept for later scans.
        if !self.no_agent && !audited.is_empty() {
            match self.audit(&audited)? {
                AuditStep::Agent(task) => {
                    return Ok(Step::Agent {
                        phase: "audit",
                        prompts: vec![task],
                    });
                }
                // Sessions sent back: their follow-ups are the next round.
                AuditStep::Again => return self.step(),
                AuditStep::Done => {}
            }
        }

        // ---- report ------------------------------------------------------
        self.events
            .emit("phase", serde_json::json!({ "phase": "report" }));
        let mut all = findings::from_checks(&model, &check.runs);
        all.extend(findings::from_verify(&outcomes));
        for (id, r) in &reviews {
            all.extend(findings::from_review(&model, id, r));
        }
        let mut assets = inventory
            .as_ref()
            .map(|inv| findings::assets(&model, inv, &asset_reviews, &mut all));
        // People's triage wins: a finding marked false positive no longer counts.
        if let Some(store) = &self.events.store {
            let verdicts = store.verdicts(&self.events.scan)?;
            for f in &mut all {
                if let Some((v, note)) = verdicts.get(&f.id)
                    && v == "false_positive"
                {
                    f.level = "note".into();
                    f.title = format!("[false positive] {}", f.title);
                    if !note.is_empty() {
                        f.message = format!("{}\n\nTriage: {note}", f.message);
                    }
                }
            }
        }
        let mut results = findings::evaluate(&model, &check.runs, &all, &outcomes);

        // ---- flows -------------------------------------------------------
        // A model without data flows gets them in flows.json, for its DFD.
        if !self.no_agent
            && self.fixed_model.is_none()
            && model.flows.is_empty()
            && !(model.actors.is_empty() && model.assets.is_empty())
        {
            let fk = crate::dfd::key(&model);
            if read(&self.p("flows.key")).as_deref() != Some(&fk) {
                let pf = self.p("flows.prompt.md");
                let out = self.p("flows.result.json");
                if read(&self.p("flows.prompt.key")).as_deref() == Some(&fk)
                    && out.is_file()
                    && newer(&out, &pf)
                {
                    let f = crate::dfd::load(&model, &out);
                    std::fs::write(self.p("flows.json"), serde_json::to_string_pretty(&f)?)?;
                    std::fs::write(self.p("flows.key"), &fk)?;
                } else {
                    let text = crate::dfd::prompt(&model, &out);
                    std::fs::write(&pf, &text)?;
                    std::fs::write(self.p("flows.prompt.key"), &fk)?;
                    let _ = std::fs::remove_file(&out);
                    return Ok(Step::Agent {
                        phase: "flows",
                        prompts: vec![Task {
                            id: "flows".into(),
                            prompt: text,
                            file: pf,
                        }],
                    });
                }
            }
        }

        // ---- attack ------------------------------------------------------
        // Each threat mapped to MITRE ATT&CK techniques once per threat set; findings inherit them.
        let attack_path = self.p("attack.json");
        let ak = crate::attack::key(&model);
        if !self.no_agent
            && self.fixed_model.is_none()
            && !model.threats.is_empty()
            && read(&self.p("attack.key")).as_deref() != Some(&ak)
        {
            let pf = self.p("attack.prompt.md");
            let out = self.p("attack.result.json");
            if read(&self.p("attack.prompt.key")).as_deref() == Some(&ak)
                && out.is_file()
                && newer(&out, &pf)
            {
                let m = crate::attack::load(&out);
                std::fs::write(&attack_path, serde_json::to_string_pretty(&m)?)?;
                std::fs::write(self.p("attack.key"), &ak)?;
            } else {
                let text = crate::attack::prompt(&model, &out);
                std::fs::write(&pf, &text)?;
                std::fs::write(self.p("attack.prompt.key"), &ak)?;
                let _ = std::fs::remove_file(&out);
                self.events.emit(
                    "phase",
                    serde_json::json!({ "phase": "attack", "threats": model.threats.len() }),
                );
                return Ok(Step::Agent {
                    phase: "attack",
                    prompts: vec![Task {
                        id: "attack".into(),
                        prompt: text,
                        file: pf,
                    }],
                });
            }
        }
        crate::attack::apply(&mut all, &model, &crate::attack::load(&attack_path));

        // ---- translate ---------------------------------------------------
        // Every artifact is bilingual: whatever still lacks Japanese is
        // translated in one task before the report is written.
        let tr_path = self.p("translations.json");
        let mut tr = crate::translate::load(&tr_path);
        let evidence: Vec<&str> = assets
            .iter()
            .flatten()
            .flat_map(|a| a.verdicts.iter().map(|v| v.evidence.as_str()))
            .collect();
        let need = crate::translate::needed(&model, &all, &results, &evidence, &tr);
        // A hand-written model is not reinterpreted: Japanese appears where it gives `ja`.
        if !need.is_empty() && self.fixed_model.is_none() && !self.no_agent {
            let k = key_of(need.iter().cloned());
            let pf = self.p("translate.prompt.md");
            let attempted = read(&self.p("translate.key")).as_deref() == Some(&k)
                && self.p("translate.result.json").is_file()
                && newer(&self.p("translate.result.json"), &pf);
            if attempted {
                // Take what the agent wrote, even if partial; English stays where it gave none.
                for (en, ja) in crate::translate::load(&self.p("translate.result.json")) {
                    tr.insert(en, ja);
                }
                std::fs::write(&tr_path, serde_json::to_string_pretty(&tr)?)?;
            } else {
                let text = crate::translate::prompt(&need, &self.p("translate.result.json"))
                    + &self.extra();
                std::fs::write(&pf, &text)?;
                std::fs::write(self.p("translate.key"), &k)?;
                let _ = std::fs::remove_file(self.p("translate.result.json"));
                self.events.emit(
                    "phase",
                    serde_json::json!({ "phase": "translate", "strings": need.len() }),
                );
                return Ok(Step::Agent {
                    phase: "translate",
                    prompts: vec![Task {
                        id: "translate".into(),
                        prompt: text,
                        file: pf,
                    }],
                });
            }
        }
        crate::translate::apply_findings(&mut all, &tr);
        crate::translate::apply_results(&mut results, &model, &all, &tr);
        for r in &mut results {
            let skipped: Vec<&str> = unreviewed
                .iter()
                .filter(|t| t.requirements.contains(&r.requirement))
                .map(|t| t.id.as_str())
                .collect();
            if !skipped.is_empty() {
                let ids = skipped.join(", ");
                r.reasons
                    .push(format!("conformance review not run (--no-agent): {ids}"));
                r.reasons_ja.push(format!(
                    "適合性レビューは実行していない (--no-agent): {ids}"
                ));
            }
        }
        if let Some(a) = &mut assets {
            for v in a.iter_mut().flat_map(|a| a.verdicts.iter_mut()) {
                v.evidence_ja = crate::translate::get(&tr, &v.evidence);
            }
            std::fs::write(self.p("assets.json"), serde_json::to_string_pretty(a)?)?;
        }
        let fw = crate::frameworks::evaluate(&self.frameworks, &model, &results);
        std::fs::write(
            self.p("frameworks.json"),
            serde_json::to_string_pretty(&fw)?,
        )?;
        let version = env!("CARGO_PKG_VERSION");
        let now = now_rfc3339();
        let previous: Option<Vec<Finding>> =
            read(&self.p("previous/findings.json")).and_then(|s| serde_json::from_str(&s).ok());
        std::fs::write(self.p("findings.json"), serde_json::to_string_pretty(&all)?)?;
        // Keep the last different evaluation, so `results --json` can tell what changed.
        let evaluation = serde_json::to_string_pretty(&results)?;
        if let Some(old) = read(&self.p("evaluation.json"))
            && old != evaluation
        {
            std::fs::write(self.p("evaluation.previous.json"), old)?;
        }
        std::fs::write(self.p("evaluation.json"), evaluation)?;
        std::fs::write(
            self.p("findings.sarif.json"),
            serde_json::to_string_pretty(&report::sarif(&all, version))?,
        )?;
        let model_files: std::collections::BTreeMap<String, String> =
            walkdir::WalkDir::new(self.model_dir())
                .into_iter()
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_file())
                .filter_map(|e| {
                    let rel = e.path().strip_prefix(self.model_dir()).ok()?;
                    let bytes = std::fs::read(e.path()).ok()?;
                    Some((
                        rel.to_string_lossy().replace('\\', "/"),
                        input::sha256(&bytes),
                    ))
                })
                .collect();
        let models = self
            .events
            .store
            .as_ref()
            .and_then(|s| s.task_models(&self.events.scan).ok())
            .unwrap_or_default();
        let review_log: std::collections::BTreeMap<String, (String, Option<String>)> = reviews
            .iter()
            .map(|(id, r)| (id.clone(), (r.verdict.clone(), models.get(id).cloned())))
            .collect();
        let evidence: std::collections::BTreeMap<String, String> = outcomes
            .iter()
            .filter_map(|o| o.evidence.clone())
            .filter_map(|e| Some((e.clone(), input::sha256(&std::fs::read(&e).ok()?))))
            .collect();
        let log = report::evaluation_log(
            &model,
            &results,
            &report::LogCtx {
                runs: &check.runs,
                checks: &outcomes,
                reviews: &review_log,
                catalogs: &catalogs,
                model_files: &model_files,
                inputs: &corpus
                    .iter()
                    .map(|a| (a.id.clone(), a.sha256.clone()))
                    .collect(),
                model_key: &read(&self.p("model.key")).unwrap_or_default(),
                evidence: &evidence,
            },
            version,
            &now,
        );
        // Validate before it replaces the last one: a log that does not conform is a bug.
        let pending = self.p("evaluation-log.pending.yaml");
        std::fs::write(&pending, serde_yaml::to_string(&log)?)?;
        if let Err(e) = self.vet("#EvaluationLog", &pending) {
            let _ = std::fs::remove_file(&pending);
            return Err(e.context("the EvaluationLog parsentry wrote does not conform to Gemara"));
        }
        std::fs::rename(&pending, self.p("evaluation-log.yaml"))?;
        // Every report is written in both languages; report.md is the reader's.
        for lang in ["en", "ja"] {
            let md = report::markdown(
                &model,
                &results,
                &all,
                previous.as_deref(),
                &fw,
                assets.as_deref(),
                lang,
                &tr,
            );
            std::fs::write(self.p(&format!("report.{lang}.md")), &md)?;
            if lang == self.lang {
                std::fs::write(self.p("report.md"), &md)?;
            }
        }
        for lang in ["en", "ja"] {
            let h = crate::audit::html(&self.workdir, lang, version, &now)?;
            std::fs::write(self.p(&format!("audit-report.{lang}.html")), h)?;
        }
        for f in &all {
            self.events.emit("finding", serde_json::to_value(f)?);
        }
        let worst = log["result"].as_str().unwrap_or("").to_string();
        let summary = Summary {
            result: worst,
            requirements: results.len(),
            findings: all.len(),
            errors: all.iter().filter(|f| f.level == "error").count(),
            report: self.p("report.md"),
        };
        self.events
            .emit("complete", serde_json::to_value(&summary)?);
        Ok(Step::Complete(summary))
    }

    /// Take the hand-written model in `src` as the model: copy it into the work directory,
    /// validate it, and fail with every problem rather than asking an agent to fix it.
    fn fixed(&self, src: &Path) -> Result<ThreatModel> {
        let key = dir_key(src)?;
        let accepted = read(&self.p("model.key"));
        let dest = self.model_dir();
        let same = src.canonicalize().ok() == dest.canonicalize().ok();
        if accepted.is_some() && accepted.as_deref() != Some(&key) {
            // The model changed: keep the old one and its findings as the baseline.
            self.events
                .emit("phase", serde_json::json!({ "phase": "model-diff" }));
            let prev = self.p("previous");
            let _ = std::fs::remove_dir_all(&prev);
            std::fs::create_dir_all(&prev)?;
            copy_dir(&dest, &prev.join("model"))?;
            if self.p("findings.json").is_file() {
                std::fs::copy(self.p("findings.json"), prev.join("findings.json"))?;
            }
        }
        if !same {
            let _ = std::fs::remove_dir_all(&dest);
            copy_dir(src, &dest)?;
        }
        let path = dest.join("threat-model.json");
        let m = ThreatModel::load(&path)
            .with_context(|| format!("{}", src.join("threat-model.json").display()))?;
        // The coverage rule for code inputs guides agent-written models; a hand-written
        // model's scope is its author's.
        let errors = m.validate_with(&dest, &[]);
        if !errors.is_empty() {
            anyhow::bail!(
                "the model in {} is invalid:\n  - {}",
                src.display(),
                errors.join("\n  - ")
            );
        }
        std::fs::write(self.p("model.key"), &key)?;
        let _ = std::fs::remove_file(self.p("model.pending_key"));
        self.events.emit(
            "phase",
            serde_json::json!({ "phase": "model", "fixed": src, "key": key }),
        );
        Ok(m)
    }

    /// Run the model's deterministic checks, once per process; `verify.json` keeps the result.
    fn verify(&self, model: &ThreatModel) -> Result<Vec<crate::verify::Outcome>> {
        use std::sync::atomic::Ordering;
        let path = self.p("verify.json");
        if !model.has_checks() {
            let _ = std::fs::remove_file(&path);
            return Ok(vec![]);
        }
        let mut parts = vec![serde_json::to_string(&model.traceability)?];
        for f in &self.check_results {
            parts.push(input::sha256(&std::fs::read(f)?));
        }
        let key = key_of(parts.into_iter());
        if self.verified.load(Ordering::SeqCst)
            && let Some(v) = read(&path).and_then(|s| serde_json::from_str::<VerifyFile>(&s).ok())
            && v.key == key
        {
            return Ok(v.outcomes);
        }
        self.events
            .emit("phase", serde_json::json!({ "phase": "verify" }));
        let results = crate::verify::load_results(&self.check_results)?;
        let now = now_rfc3339();
        let base = self.fixed_model.clone().unwrap_or_else(|| self.model_dir());
        let ctx = crate::verify::Ctx {
            base: &base,
            results: &results,
            now: crate::verify::parse_rfc3339(&now).unwrap_or(0),
            at: &now,
            gh_token: crate::verify::gh_token_in_env(),
        };
        let outcomes = crate::verify::run_all(model, &ctx, |o| {
            self.events
                .emit("verify", serde_json::to_value(o).unwrap_or_default());
        });
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&VerifyFile {
                key,
                outcomes: outcomes.clone(),
            })?,
        )?;
        self.verified.store(true, Ordering::SeqCst);
        Ok(outcomes)
    }

    /// The input ControlCatalogs, each validated against `#ControlCatalog`.
    fn catalogs(&self, corpus: &[Artifact]) -> Result<Vec<crate::gemara::Catalog>> {
        let mut out = Vec::new();
        for a in corpus
            .iter()
            .filter(|a| a.format == "gemara-control-catalog")
        {
            let Some(mut c) = crate::gemara::catalog(&a.path) else {
                continue;
            };
            c.artifact = a.id.clone();
            c.sha256 = a.sha256.clone();
            self.vet("#ControlCatalog", &a.path)
                .with_context(|| format!("input {}", a.id))?;
            out.push(c);
        }
        Ok(out)
    }

    /// Validate a document with the bundled Gemara schema. Without `cue` the document is
    /// not validated: said on stderr, or an error under --no-agent, where CI must prove it.
    fn vet(&self, definition: &str, file: &Path) -> Result<()> {
        match crate::gemara::vet(definition, file) {
            crate::gemara::Vet::Valid => Ok(()),
            crate::gemara::Vet::Invalid(e) => anyhow::bail!(
                "{} does not conform to Gemara {} {definition}:\n  {}",
                file.display(),
                crate::gemara::VERSION,
                e.join("\n  ")
            ),
            crate::gemara::Vet::Unavailable(why) if self.no_agent => anyhow::bail!(
                "cannot validate {} against Gemara {definition}: {why} (install cue or set PARSENTRY_CUE)",
                file.display()
            ),
            crate::gemara::Vet::Unavailable(why) => {
                self.events.emit(
                    "schema",
                    serde_json::json!({ "definition": definition, "validated": false, "reason": why }),
                );
                eprintln!(
                    "parsentry: {} was not validated against Gemara {definition}: {why}",
                    file.display()
                );
                Ok(())
            }
        }
    }

    fn task(&self, id: &str, prompt: String, file: &str) -> Result<Task> {
        let f = self.p(file);
        std::fs::write(&f, &prompt)?;
        Ok(Task {
            id: id.into(),
            prompt,
            file: f,
        })
    }

    fn ingest(&self) -> Result<Vec<Artifact>> {
        let mut all = Vec::new();
        let mut inputs = Vec::new();
        for spec in &self.inputs {
            let inp =
                input::resolve(spec, &self.workdir).with_context(|| format!("input {spec}"))?;
            all.extend(input::collect(&inp)?);
            inputs.push(inp);
        }
        // Make Office documents readable as plain text.
        let text_dir = self.p("text");
        std::fs::create_dir_all(&text_dir)?;
        for a in &all {
            let out = text_dir.join(format!("{}.txt", &a.sha256[..16]));
            if out.is_file() {
                continue;
            }
            let text = match a.format.as_str() {
                "docx" | "pptx" | "xlsx" => input::office_text(&a.path),
                "pdf" => std::process::Command::new("pdftotext")
                    .arg("-layout")
                    .arg(&a.path)
                    .arg("-")
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned()),
                _ => None,
            };
            if let Some(t) = text {
                std::fs::write(&out, t)?;
            }
        }
        std::fs::write(
            self.p("inputs.json"),
            serde_json::to_string_pretty(&inputs)?,
        )?;
        std::fs::write(self.p("corpus.json"), serde_json::to_string_pretty(&all)?)?;
        let mut counts = std::collections::BTreeMap::new();
        for a in &all {
            *counts
                .entry(
                    serde_json::to_string(&a.kind)?
                        .trim_matches('"')
                        .to_string(),
                )
                .or_insert(0) += 1;
        }
        self.events.emit(
            "ingest",
            serde_json::json!({ "artifacts": all.len(), "kinds": counts }),
        );
        Ok(all)
    }

    fn model_check(&self, m: &ThreatModel) -> Result<Vec<ModelRun>> {
        let jar = tlc::locate_jar(self.fetch_tlc);
        let mut runs = Vec::new();
        for s in &m.specs {
            for mc in &s.models {
                let cfg = read(&self.model_dir().join(&mc.config)).unwrap_or_default();
                self.events.emit("check", serde_json::json!({ "module": s.module, "config": mc.config, "status": "running" }));
                let result = match &jar {
                    Ok(jar) => {
                        // Run from the module's directory so EXTENDS of sibling modules resolve.
                        let module = self.model_dir().join(&s.module);
                        let dir = module.parent().unwrap();
                        let cfg_abs = self.model_dir().join(&mc.config);
                        tlc::check(
                            jar,
                            dir,
                            module.file_name().unwrap().to_str().unwrap(),
                            cfg_abs.to_str().unwrap(),
                            self.tlc_timeout,
                        )
                    }
                    Err(e) => tlc::CheckResult {
                        outcome: tlc::Outcome::Unavailable,
                        violated: None,
                        violation_kind: None,
                        trace: vec![],
                        loops_to: None,
                        errors: vec![e.to_string()],
                        distinct_states: None,
                        seconds: 0.0,
                    },
                };
                self.events.emit(
                    "check",
                    serde_json::json!({ "module": s.module, "config": mc.config, "status": result.outcome, "violated": result.violated, "expect": mc.expect, "states": result.distinct_states, "seconds": result.seconds }),
                );
                runs.push(ModelRun {
                    module: s.module.clone(),
                    level: s.level.clone(),
                    config: mc.config.clone(),
                    expect: mc.expect.clone(),
                    property: mc.property.clone(),
                    checks: tlc::config_properties(&cfg),
                    temporal: tlc::temporal_names(&cfg),
                    result,
                });
            }
        }
        Ok(runs)
    }
}

fn read(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

fn newer(a: &Path, b: &Path) -> bool {
    let m = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    match (m(a), m(b)) {
        (Some(a), Some(b)) => a >= b,
        _ => false,
    }
}

/// A key over every file under `dir`: its relative path and sha256.
pub fn dir_key(dir: &Path) -> Result<String> {
    if !dir.join("threat-model.json").is_file() {
        anyhow::bail!("{} has no threat-model.json", dir.display());
    }
    let mut parts = Vec::new();
    for e in walkdir::WalkDir::new(dir) {
        let e = e?;
        if e.file_type().is_file() {
            let rel = e
                .path()
                .strip_prefix(dir)?
                .to_string_lossy()
                .replace('\\', "/");
            parts.push(format!(
                "{rel} {}",
                input::sha256(&std::fs::read(e.path())?)
            ));
        }
    }
    Ok(key_of(parts.into_iter()))
}

pub fn key_of(parts: impl Iterator<Item = String>) -> String {
    let mut v: Vec<String> = parts.collect();
    v.sort();
    input::sha256(v.join("\n").as_bytes())
}

pub fn sanitize(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>()
        .trim_start_matches('.')
        .to_string()
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    for e in walkdir::WalkDir::new(from) {
        let e = e?;
        let rel = e.path().strip_prefix(from)?;
        let dest = to.join(rel);
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&dest)?;
        } else {
            std::fs::copy(e.path(), &dest)?;
        }
    }
    Ok(())
}

/// A scan's id is its work directory's name.
pub fn scan_id(workdir: &Path) -> String {
    workdir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "scan".into())
}

/// The default work directory for a set of inputs.
pub fn default_workdir(inputs: &[String]) -> PathBuf {
    let mut sorted = inputs.to_vec();
    sorted.sort();
    // Name the scan after what is scanned: not a framework, and an upload only
    // when nothing else was given (uploads sort before most paths).
    let uploads = crate::store::home().join("uploads");
    let what: Vec<&String> = sorted
        .iter()
        .filter(|s| !s.starts_with("framework:"))
        .collect();
    let label = what
        .iter()
        .find(|s| !Path::new(s.as_str()).starts_with(&uploads))
        .or(what.first())
        .map(|s| {
            s.trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("scan")
                .to_string()
        })
        .unwrap_or_else(|| "scan".into());
    let h = &input::sha256(sorted.join("\n").as_bytes())[..10];
    crate::store::home()
        .join("scans")
        .join(format!("{}-{h}", sanitize(&label)))
}

pub fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (d, s) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Civil-from-days (Howard Hinnant), UTC.
    let z = d + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_ids() {
        assert_eq!(sanitize("../T1"), "_T1");
        assert_eq!(sanitize("GHI-CM-01.01"), "GHI-CM-01.01");
        assert!(!sanitize("../../etc").contains('/'));
    }

    #[test]
    fn dir_key_follows_every_file() {
        let d = tempfile::tempdir().unwrap();
        assert!(
            dir_key(d.path()).is_err(),
            "a model directory needs threat-model.json"
        );
        std::fs::create_dir_all(d.path().join("spec")).unwrap();
        std::fs::write(d.path().join("threat-model.json"), "{}").unwrap();
        std::fs::write(d.path().join("spec/A.tla"), "a").unwrap();
        let k = dir_key(d.path()).unwrap();
        assert_eq!(k, dir_key(d.path()).unwrap());
        std::fs::write(d.path().join("spec/A.tla"), "b").unwrap();
        assert_ne!(k, dir_key(d.path()).unwrap());
    }

    #[test]
    fn rfc3339_shape() {
        let t = now_rfc3339();
        assert_eq!(t.len(), 20);
        assert!(t.ends_with('Z'));
    }
}
