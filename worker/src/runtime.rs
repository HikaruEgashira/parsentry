//! Driving an agent CLI. The agent command receives the prompt on stdin, e.g.
//! `claude -p --permission-mode acceptEdits` or `codex exec -`. Conformance
//! prompts run as parallel processes, bounded by `jobs`.

use crate::events::Events;
use crate::scan::Task;
use anyhow::{Result, bail};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

pub fn run(agent: &str, tasks: &[Task], jobs: usize, events: &Events) -> Result<()> {
    let argv = shell_words(agent);
    if argv.is_empty() {
        bail!("empty --agent command");
    }
    let queue = Arc::new(Mutex::new(tasks.to_vec()));
    let failures = Arc::new(Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1).min(tasks.len().max(1)) {
            let queue = queue.clone();
            let failures = failures.clone();
            let argv = argv.clone();
            s.spawn(move || {
                loop {
                    let Some(t) = queue.lock().unwrap().pop() else { break };
                    events.emit("agent", serde_json::json!({ "task": t.id, "status": "started" }));
                    let ok = spawn(&argv, &t, events);
                    events.emit("agent", serde_json::json!({ "task": t.id, "status": if ok { "finished" } else { "failed" } }));
                    if !ok {
                        failures.lock().unwrap().push(t.id.clone());
                    }
                }
            });
        }
    });
    let f = failures.lock().unwrap();
    if !f.is_empty() {
        bail!("agent failed for: {}", f.join(", "));
    }
    Ok(())
}

fn spawn(argv: &[String], t: &Task, events: &Events) -> bool {
    let child = Command::new(&argv[0])
        .args(&argv[1..])
        .env("PARSENTRY_TASK", &t.id)
        .env("PARSENTRY_PROMPT_FILE", &t.file)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn();
    let Ok(mut child) = child else {
        events.emit(
            "log",
            serde_json::json!({ "task": t.id, "line": format!("cannot start {}", argv[0]) }),
        );
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(t.prompt.as_bytes());
    }
    if let Some(out) = child.stdout.take() {
        use std::io::BufRead;
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            events.emit("log", serde_json::json!({ "task": t.id, "line": line }));
        }
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Minimal POSIX-ish word splitting with single and double quotes.
pub fn shell_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_words() {
        assert_eq!(
            shell_words("claude -p --x 'a b' \"c\""),
            vec!["claude", "-p", "--x", "a b", "c"]
        );
        assert_eq!(shell_words("  "), Vec::<String>::new());
    }
}
