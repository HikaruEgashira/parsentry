//! Running TLC and reading its `-tool` output.
//!
//! TLC's tool mode wraps every message in `@!@!@STARTMSG code:severity @!@!@` /
//! `@!@!@ENDMSG code @!@!@`. We read the codes instead of scraping prose, so the
//! parser survives wording changes between TLC releases.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// Pinned TLA+ tools release and its SHA-256, verified before use.
pub const TLA2TOOLS_VERSION: &str = "1.7.4";
pub const TLA2TOOLS_URL: &str =
    "https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar";
pub const TLA2TOOLS_SHA256: &str =
    "936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88";

const MSG_INVARIANT: u32 = 2110;
const MSG_ACTION_PROPERTY: u32 = 2112;
const MSG_DEADLOCK: u32 = 2114;
const MSG_TEMPORAL: u32 = 2116;
const MSG_STATE: u32 = 2217;
const MSG_BACK_TO_STATE: u32 = 2122;
const MSG_STUTTERING: u32 = 2218;
const MSG_STATES_FOUND: u32 = 2199;
const MSG_SUCCESS: u32 = 2193;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// Every invariant and property held over the full state space.
    Pass,
    /// TLC found a behaviour that violates a property.
    Violation,
    /// The spec or config is broken (parse error, undefined symbol, …).
    Error,
    /// TLC could not run at all (no Java, no jar, timeout).
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct State {
    pub index: u32,
    /// The action that produced this state, e.g. `Merge line 83, col 5 …`.
    pub action: String,
    pub vars: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CheckResult {
    pub outcome: Outcome,
    /// Name of the violated invariant/property when TLC reports one.
    pub violated: Option<String>,
    /// `invariant` | `temporal` | `action` | `deadlock`
    pub violation_kind: Option<String>,
    pub trace: Vec<State>,
    /// Liveness counterexamples end in a loop back to this state index.
    pub loops_to: Option<u32>,
    pub errors: Vec<String>,
    pub distinct_states: Option<u64>,
    pub seconds: f64,
}

/// Locate tla2tools.jar: `$PARSENTRY_TLA2TOOLS`, then the cache, optionally
/// downloading the pinned release.
pub fn locate_jar(fetch: bool) -> Result<PathBuf> {
    if let Ok(p) = std::env::var("PARSENTRY_TLA2TOOLS") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Ok(p);
        }
        bail!("PARSENTRY_TLA2TOOLS={} does not exist", p.display());
    }
    let cached = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("parsentry")
        .join("tla2tools.jar");
    if cached.is_file() && verify_jar(&cached)? {
        return Ok(cached);
    }
    if !fetch {
        bail!("tla2tools.jar not found; set PARSENTRY_TLA2TOOLS or run `parsentry setup`");
    }
    std::fs::create_dir_all(cached.parent().unwrap())?;
    // A per-process name: concurrent `setup` runs must not write into the file another one is
    // about to rename into the cache, or a scan can read a half-written jar.
    let tmp = cached.with_extension(format!("part-{}-{}", std::process::id(), unique()));
    let st = Command::new("curl")
        .args(["-fsSL", "--proto", "=https", "-o"])
        .arg(&tmp)
        .arg(TLA2TOOLS_URL)
        .status()
        .context("curl")?;
    if !st.success() {
        bail!("download failed: {TLA2TOOLS_URL}");
    }
    if !verify_jar(&tmp)? {
        let _ = std::fs::remove_file(&tmp);
        bail!("tla2tools.jar checksum mismatch (expected {TLA2TOOLS_SHA256})");
    }
    std::fs::rename(&tmp, &cached)?;
    Ok(cached)
}

/// A number unique within this process, for temporary paths.
fn unique() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn verify_jar(p: &Path) -> Result<bool> {
    Ok(crate::input::sha256(&std::fs::read(p)?) == TLA2TOOLS_SHA256)
}

/// Run TLC on `module` with `config`, both relative to `dir`.
pub fn check(jar: &Path, dir: &Path, module: &str, config: &str, timeout: Duration) -> CheckResult {
    let started = Instant::now();
    // Private to this run. TLC unpacks the standard modules (Naturals.tla, ...) into
    // java.io.tmpdir under fixed names and deletes them when it exits, so runs sharing that
    // directory read each other's half-written or deleted modules and report a broken spec.
    let scratch = match tempfile::Builder::new().prefix("parsentry-tlc-").tempdir() {
        Ok(d) => d,
        Err(e) => return unavailable(format!("cannot create a temp directory: {e}"), started),
    };
    let mut tmpdir = std::ffi::OsString::from("-Djava.io.tmpdir=");
    tmpdir.push(scratch.path());
    let child = Command::new(std::env::var("PARSENTRY_JAVA").unwrap_or_else(|_| "java".into()))
        .current_dir(dir)
        .arg(tmpdir)
        .args(["-XX:+UseParallelGC", "-Xss16m", "-cp"])
        .arg(jar)
        .args([
            "tlc2.TLC", "-tool", "-workers", "auto", "-cleanup", "-metadir",
        ])
        .arg(scratch.path().join("states"))
        .args(["-config", config, module])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return unavailable(format!("cannot start java: {e}"), started),
    };
    // Read output on a thread so a chatty TLC cannot fill the pipe and block.
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out_t = std::thread::spawn(move || {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut s).ok();
        s
    });
    let err_t = std::thread::spawn(move || {
        let mut s = String::new();
        std::io::Read::read_to_string(&mut stderr, &mut s).ok();
        s
    });
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return unavailable(
                    format!(
                        "TLC timed out after {}s; shrink the model's constants",
                        timeout.as_secs()
                    ),
                    started,
                );
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return unavailable(e.to_string(), started),
        }
    }
    let out = out_t.join().unwrap_or_default();
    let err = err_t.join().unwrap_or_default();
    let mut r = parse(&out);
    if r.outcome == Outcome::Error && r.errors.is_empty() && !err.trim().is_empty() {
        r.errors.push(err.trim().chars().take(2000).collect());
    }
    r.seconds = started.elapsed().as_secs_f64();
    r
}

fn unavailable(msg: String, started: Instant) -> CheckResult {
    CheckResult {
        outcome: Outcome::Unavailable,
        violated: None,
        violation_kind: None,
        trace: vec![],
        loops_to: None,
        errors: vec![msg],
        distinct_states: None,
        seconds: started.elapsed().as_secs_f64(),
    }
}

/// Parse TLC `-tool` output.
pub fn parse(out: &str) -> CheckResult {
    let mut r = CheckResult {
        outcome: Outcome::Error,
        violated: None,
        violation_kind: None,
        trace: vec![],
        loops_to: None,
        errors: vec![],
        distinct_states: None,
        seconds: 0.0,
    };
    let mut success = false;
    for (code, severity, body) in messages(out) {
        match code {
            MSG_INVARIANT | MSG_ACTION_PROPERTY | MSG_DEADLOCK | MSG_TEMPORAL => {
                r.outcome = Outcome::Violation;
                r.violation_kind = Some(
                    match code {
                        MSG_INVARIANT => "invariant",
                        MSG_ACTION_PROPERTY => "action",
                        MSG_DEADLOCK => "deadlock",
                        _ => "temporal",
                    }
                    .into(),
                );
                r.violated = violated_name(code, &body);
            }
            MSG_STATE => {
                if let Some(s) = parse_state(&body) {
                    r.trace.push(s);
                }
            }
            MSG_BACK_TO_STATE => {
                r.loops_to = body
                    .split_whitespace()
                    .find_map(|w| w.trim_end_matches(':').parse().ok());
            }
            MSG_STUTTERING => r.loops_to = r.trace.last().map(|s| s.index),
            MSG_STATES_FOUND => {
                // "N states generated, M distinct states found, …"
                let words: Vec<_> = body.split_whitespace().collect();
                r.distinct_states = words
                    .windows(2)
                    .find(|w| w[1] == "distinct")
                    .and_then(|w| w[0].trim_end_matches(',').replace(',', "").parse().ok());
            }
            MSG_SUCCESS => success = true,
            _ if severity == 1 && r.outcome != Outcome::Violation => {
                r.errors.push(body.trim().to_string());
            }
            _ => {}
        }
    }
    // Some errors are emitted as plain text by SANY outside tool messages.
    if r.outcome != Outcome::Violation && !success {
        for line in out.lines() {
            let l = line.trim();
            if (l.starts_with("***") || l.contains("Parse Error") || l.contains("Semantic error"))
                && !r.errors.iter().any(|e| e.contains(l))
            {
                r.errors.push(l.to_string());
            }
        }
    }
    if r.outcome != Outcome::Violation {
        r.outcome = if success && r.errors.is_empty() {
            Outcome::Pass
        } else {
            Outcome::Error
        };
    }
    r
}

fn messages(out: &str) -> Vec<(u32, u32, String)> {
    let mut v = Vec::new();
    let mut cur: Option<(u32, u32, String)> = None;
    for line in out.lines() {
        if let Some(rest) = line.strip_prefix("@!@!@STARTMSG ") {
            let head = rest.trim_end_matches(" @!@!@");
            let (c, s) = head.split_once(':').unwrap_or((head, "0"));
            cur = Some((
                c.trim().parse().unwrap_or(0),
                s.trim().parse().unwrap_or(0),
                String::new(),
            ));
        } else if line.starts_with("@!@!@ENDMSG ") {
            if let Some(m) = cur.take() {
                v.push(m);
            }
        } else if let Some((_, _, body)) = cur.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    v
}

fn violated_name(code: u32, body: &str) -> Option<String> {
    match code {
        // "Invariant X is violated." / "Action property X is violated."
        MSG_INVARIANT => body.split_whitespace().nth(1).map(String::from),
        MSG_ACTION_PROPERTY => body.split_whitespace().nth(2).map(String::from),
        MSG_DEADLOCK => Some("Deadlock".into()),
        _ => None, // temporal: TLC does not name the property; resolved from the config
    }
}

fn parse_state(body: &str) -> Option<State> {
    let mut lines = body.lines();
    let head = lines.next()?;
    let (idx, action) = head.split_once(':')?;
    let index = idx.trim().parse().ok()?;
    let action = action
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .to_string();
    let mut vars: Vec<(String, String)> = Vec::new();
    for line in lines {
        if let Some((k, val)) = line.strip_prefix("/\\ ").and_then(|r| r.split_once(" = ")) {
            vars.push((k.trim().to_string(), val.trim().to_string()));
            continue;
        }
        // Continuation of a multi-line value.
        if let Some(last) = vars.last_mut() {
            if !line.trim().is_empty() {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
        } else if let Some(rest) = line.trim().split_once(" = ") {
            // Single-variable specs print `x = 1` without the conjunction.
            vars.push((rest.0.to_string(), rest.1.to_string()));
        }
    }
    vars.sort();
    Some(State {
        index,
        action,
        vars,
    })
}

/// Names checked by a TLC config: INVARIANT(S) and PROPERTY/PROPERTIES entries.
pub fn config_properties(cfg: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_list = false;
    for raw in cfg.lines() {
        let line = raw.split("\\*").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        let first = words.next().unwrap();
        if matches!(
            first,
            "INVARIANT" | "INVARIANTS" | "PROPERTY" | "PROPERTIES"
        ) {
            in_list = true;
            out.extend(words.map(String::from));
        } else if first.chars().all(|c| c.is_ascii_uppercase() || c == '_') && first.len() > 1 {
            in_list = false;
        } else if in_list {
            out.extend(line.split_whitespace().map(String::from));
        }
    }
    out
}

/// `cfg` checking only `property` (as INVARIANT, or as PROPERTY when `temporal`): every
/// other INVARIANT / PROPERTY list is dropped, the rest of the config is kept. TLC stops
/// at the first violation, so a property is only known to hold when checked on its own.
pub fn single_property(cfg: &str, property: &str, temporal: bool) -> String {
    let mut out = Vec::new();
    let mut in_list = false;
    for raw in cfg.lines() {
        let line = raw.split("\\*").next().unwrap_or("").trim();
        let first = line.split_whitespace().next().unwrap_or("");
        if matches!(
            first,
            "INVARIANT" | "INVARIANTS" | "PROPERTY" | "PROPERTIES"
        ) {
            in_list = true;
            continue;
        }
        if !first.is_empty()
            && first.chars().all(|c| c.is_ascii_uppercase() || c == '_')
            && first.len() > 1
        {
            in_list = false;
        }
        if in_list && !line.is_empty() {
            continue;
        }
        out.push(raw.to_string());
    }
    out.push(format!(
        "{} {property}",
        if temporal { "PROPERTY" } else { "INVARIANT" }
    ));
    out.join("\n") + "\n"
}

/// Temporal properties are unnamed in TLC output; if the config checks exactly
/// one PROPERTY, it is the violated one.
pub fn temporal_names(cfg: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_prop = false;
    for raw in cfg.lines() {
        let line = raw.split("\\*").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut w = line.split_whitespace();
        let first = w.next().unwrap();
        if matches!(first, "PROPERTY" | "PROPERTIES") {
            in_prop = true;
            out.extend(w.map(String::from));
        } else if first.chars().all(|c| c.is_ascii_uppercase() || c == '_') && first.len() > 1 {
            in_prop = false;
        } else if in_prop {
            out.extend(line.split_whitespace().map(String::from));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIOLATION: &str = "@!@!@STARTMSG 2262:0 @!@!@
TLC2 Version 2.19
@!@!@ENDMSG 2262 @!@!@
@!@!@STARTMSG 2110:1 @!@!@
Invariant NoBypass is violated.
@!@!@ENDMSG 2110 @!@!@
@!@!@STARTMSG 2121:1 @!@!@
The behavior up to this point is:
@!@!@ENDMSG 2121 @!@!@
@!@!@STARTMSG 2217:4 @!@!@
1: <Initial predicate>
/\\ deployed = {}
/\\ reviewed = (c1 :> FALSE @@
    c2 :> FALSE)

@!@!@ENDMSG 2217 @!@!@
@!@!@STARTMSG 2217:4 @!@!@
2: <Deploy line 10, col 5 to line 12, col 30 of module P>
/\\ deployed = {c1}
/\\ reviewed = (c1 :> FALSE @@ c2 :> FALSE)

@!@!@ENDMSG 2217 @!@!@
@!@!@STARTMSG 2199:0 @!@!@
12 states generated, 7 distinct states found, 2 states left on queue.
@!@!@ENDMSG 2199 @!@!@
";

    #[test]
    fn parses_invariant_violation() {
        let r = parse(VIOLATION);
        assert_eq!(r.outcome, Outcome::Violation);
        assert_eq!(r.violated.as_deref(), Some("NoBypass"));
        assert_eq!(r.trace.len(), 2);
        assert_eq!(
            r.trace[1].action,
            "Deploy line 10, col 5 to line 12, col 30 of module P"
        );
        assert_eq!(r.trace[0].vars[1].1, "(c1 :> FALSE @@ c2 :> FALSE)");
        assert_eq!(r.distinct_states, Some(7));
    }

    #[test]
    fn parses_success_and_errors() {
        let ok = "@!@!@STARTMSG 2193:0 @!@!@\nModel checking completed. No error has been found.\n@!@!@ENDMSG 2193 @!@!@\n";
        assert_eq!(parse(ok).outcome, Outcome::Pass);
        let bad = "@!@!@STARTMSG 1000:1 @!@!@\nUnknown operator: `Foo'.\n@!@!@ENDMSG 1000 @!@!@\n";
        let r = parse(bad);
        assert_eq!(r.outcome, Outcome::Error);
        assert!(r.errors[0].contains("Foo"));
    }

    #[test]
    fn parses_liveness_loop() {
        let s = "@!@!@STARTMSG 2116:1 @!@!@\nTemporal properties were violated.\n@!@!@ENDMSG 2116 @!@!@\n\
@!@!@STARTMSG 2217:4 @!@!@\n1: <Initial predicate>\nx = 0\n\n@!@!@ENDMSG 2217 @!@!@\n\
@!@!@STARTMSG 2122:4 @!@!@\n1: Back to state: <Next line 3>\n@!@!@ENDMSG 2122 @!@!@\n";
        let r = parse(s);
        assert_eq!(r.violation_kind.as_deref(), Some("temporal"));
        assert_eq!(r.loops_to, Some(1));
        assert_eq!(r.trace[0].vars, vec![("x".into(), "0".into())]);
    }

    #[test]
    fn keeps_one_property() {
        let cfg = "CONSTANTS N = 2\nSPECIFICATION Spec\nINVARIANTS\n    A\n    B\nPROPERTY L\nCHECK_DEADLOCK FALSE\n";
        let one = single_property(cfg, "B", false);
        assert_eq!(config_properties(&one), vec!["B"]);
        assert!(one.contains("CONSTANTS N = 2") && one.contains("CHECK_DEADLOCK FALSE"));
        let l = single_property(cfg, "L", true);
        assert_eq!(temporal_names(&l), vec!["L"]);
        assert_eq!(config_properties(&l), vec!["L"]);
    }

    #[test]
    fn reads_config_properties() {
        let cfg = "CONSTANTS\n  N = 2\nSPECIFICATION Spec\nINVARIANTS\n  TypeOK \\* types\n  Safe\nPROPERTY Live\nCHECK_DEADLOCK FALSE\n";
        assert_eq!(config_properties(cfg), vec!["TypeOK", "Safe", "Live"]);
        assert_eq!(temporal_names(cfg), vec!["Live"]);
    }
}
