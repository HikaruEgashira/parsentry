//! Asset enumeration through the connected MCP servers (scope `mcp:`).
//!
//! Strictly passive and strictly enumeration: one agent session, inside srt like every
//! agent, with the user's MCP servers loaded (scans keep `--strict-mcp-config`), reads what
//! those servers know and records security/governance assets (the kinds of
//! [`crate::inventory::KINDS`]) as ontology entities and relations with
//! `parsentry discover add | link`. Nothing else.
//!
//! Read-only is enforced, not asked for: a PreToolUse hook (`parsentry mcp-guard`) refuses
//! MCP tools whose names say they change something, any server outside the scope, and every
//! shell command other than `parsentry discover add | link | tag`. The network is the
//! model API plus the remote MCP servers' hosts, for that run only.

use crate::{events, harness, sandbox, scan, store};
use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use std::sync::Arc;

/// A connected MCP server from `claude mcp list`.
#[derive(Debug, Clone, PartialEq)]
pub struct Server {
    pub name: String,
    /// Remote servers' URL; stdio servers run locally (inside srt).
    pub url: Option<String>,
}

/// Connected servers in `claude mcp list` output (`<name>: <target> - ✔ Connected`).
pub fn parse_list(out: &str) -> Vec<Server> {
    out.lines()
        .filter_map(|l| {
            let (head, status) = l.rsplit_once(" - ")?;
            if !status.contains("Connected") || status.contains('!') {
                return None;
            }
            let (name, target) = head.split_once(": ")?;
            let target = target
                .trim()
                .trim_end_matches(" (HTTP)")
                .trim_end_matches(" (SSE)");
            Some(Server {
                name: name.trim().to_string(),
                url: (target.starts_with("https://") || target.starts_with("http://")).then(|| {
                    target
                        .split_whitespace()
                        .next()
                        .unwrap_or(target)
                        .to_string()
                }),
            })
        })
        .collect()
}

/// Verbs that change something: a tool whose name holds one is refused.
const WRITE_VERBS: &[&str] = &[
    "send",
    "create",
    "update",
    "delete",
    "remove",
    "post",
    "add",
    "edit",
    "transition",
    "upload",
    "schedule",
    "rollback",
    "register",
    "put",
    "write",
    "join",
    "react",
    "set",
    "patch",
    "insert",
    "invite",
    "archive",
    "move",
    "commit",
    "complete",
    "begin",
    "append",
    "publish",
    "call",
    "run",
    "exec",
    "execute",
    "invoke",
    "start",
    "stop",
    "kill",
    "approve",
    "merge",
    "assign",
    "share",
    "grant",
    "revoke",
    "rename",
    "replace",
    "save",
    "submit",
    "trigger",
    "restore",
    "reset",
    "authenticate",
    "authorize",
    "login",
];

/// The words of a tool's own name (after `mcp__<server>__`), split on separators and case.
fn words(tool: &str) -> Vec<String> {
    let own = tool.rsplit("__").next().unwrap_or(tool);
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in own.chars() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        cur.push(c.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether an MCP tool may change something (refused): any word is a write verb.
pub fn is_write_tool(tool: &str) -> bool {
    words(tool)
        .iter()
        .any(|w| WRITE_VERBS.contains(&w.as_str()))
}

fn slug(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// The ontology source for a server: `mcp:<slug>`.
pub fn source_of(server: &str) -> String {
    format!("mcp:{}", slug(server))
}

/// The hook's decision for one tool call: `Err(reason)` refuses it.
pub fn guard(tool: &str, input: &serde_json::Value, scope: &str) -> Result<(), String> {
    if let Some(rest) = tool.strip_prefix("mcp__") {
        if scope != "all" {
            let server = rest.split("__").next().unwrap_or("");
            if slug(server) != slug(scope) && !slug(server).ends_with(&slug(scope)) {
                return Err(format!("{tool}: outside the scope mcp:{scope}"));
            }
        }
        if is_write_tool(tool) {
            return Err(format!(
                "{tool}: enumeration is read-only; this tool may change something"
            ));
        }
        return Ok(());
    }
    match tool {
        // Reading and searching tool results the session spilled to files.
        "Read"
        | "Glob"
        | "Grep"
        | "ToolSearch"
        | "ListMcpResourcesTool"
        | "ReadMcpResourceTool" => Ok(()),
        "Bash" => {
            let cmd = input["command"].as_str().unwrap_or("").trim();
            if cmd.chars().any(|c| ";|&`$<>\n\\".contains(c)) {
                return Err("one plain `parsentry discover add|link|tag` per call".into());
            }
            let w: Vec<&str> = cmd.split_whitespace().collect();
            let ok = w.len() > 2
                && (w[0] == "parsentry" || w[0].ends_with("/parsentry"))
                && w[1] == "discover"
                && ["add", "link", "tag"].contains(&w[2]);
            ok.then_some(())
                .ok_or_else(|| "only `parsentry discover add|link|tag` may run".into())
        }
        _ => Err(format!("{tool}: not used for enumeration")),
    }
}

fn prompt(scope: &str, servers: &[Server]) -> String {
    let list = servers
        .iter()
        .map(|s| format!("- {} → source `{}`", s.name, source_of(&s.name)))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "# Parsentry: asset enumeration through MCP (scope mcp:{scope})\n\n\
Enumerate the security and governance assets the connected MCP servers know about, exhaustively and \
read-only. Use only tools that list, search, get or read. Record identity and place only: no \
judgements, no content beyond what names an asset and where it was seen.\n\n\
## Servers\n\n{list}\n\n\
## Asset kinds\n\n{kinds}\n\n\
## Record\n\n\
For each asset run one command (no pipes, no chaining):\n\n\
`parsentry discover add --type <kind> --name \"<name>\" --source <source of its server>` \
(add `--input <url or owner/repo>` when it is a repository or URL that could be scanned).\n\n\
For each relation you saw (service→endpoint `exposes`, domain→service `hosts`, datasource→table \
`contains`, group→identity `has-member`, role→identity `granted-to`, role→datasource `can-access`, \
service→datasource `uses`, identity→service `operates`):\n\n\
`parsentry discover link <id or name> <rel> <id or name> --evidence \"<tool and record where seen>\" \
--source <source>`\n\n\
Work server by server; page through listings until they end. Stop when every server is covered.\n",
        kinds = crate::prompt::kind_list(),
    )
}

/// The Claude command for the enumeration session: the profile's own command with the user's
/// MCP servers and settings loaded, the guard hook, and a spending cap.
fn command(base: &str, guard_cmd: &str, budget_usd: f64) -> Result<String> {
    let settings = serde_json::json!({
        "sandbox": { "enabled": false },
        "permissions": { "allow": ["Read", "Glob", "Grep", "Bash(parsentry discover:*)", "mcp__*"] },
        "hooks": { "PreToolUse": [ { "matcher": "*", "hooks": [ { "type": "command", "command": guard_cmd } ] } ] }
    })
    .to_string();
    if settings.contains('\'') {
        bail!("the guard command must not contain a single quote");
    }
    let Some(i) = base.find(" --settings '") else {
        bail!("the profile's command is not parsentry's Claude command");
    };
    let head = base[..i]
        .replace(" --setting-sources ''", "")
        .replace(" --strict-mcp-config", "");
    let rest = &base[i + " --settings '".len()..];
    let end = rest.find('\'').context("unterminated --settings")?;
    Ok(format!(
        "{head} --settings '{settings}'{} --max-budget-usd {budget_usd}",
        &rest[end + 1..]
    ))
}

/// Run the enumeration session for an `mcp:` scope. Returns the number of entities recorded.
pub fn enumerate(scope: &str, budget_usd: f64, log: &mut dyn FnMut(&str)) -> Result<usize> {
    let profiles: Vec<harness::Profile> = harness::profiles(None)?
        .into_iter()
        .filter(|p| {
            sandbox::agent_of(&harness::shell_words(&p.command)[0]) == sandbox::Agent::Claude
        })
        .collect();
    let first = profiles
        .first()
        .context("MCP enumeration needs a Claude harness profile")?;
    // The servers this user has connected (outside srt, with the profile's sign-in).
    let out = harness::run_with_profile_env(first, &["claude", "mcp", "list"])?;
    let mut servers = parse_list(&out);
    if scope != "all" {
        servers.retain(|s| slug(&s.name) == slug(scope) || slug(&s.name).ends_with(&slug(scope)));
    }
    if servers.is_empty() {
        bail!("no connected MCP server for mcp:{scope} (claude mcp list)");
    }
    log(&format!("mcp:{scope}: {} connected servers", servers.len()));
    let bin = std::env::current_exe()?;
    let guard_cmd = format!(
        "\"{}\" mcp-guard --scope \"{}\"",
        bin.display(),
        scope.replace('"', "")
    );
    let profiles = profiles
        .into_iter()
        .map(|mut p| -> Result<harness::Profile> {
            p.command = command(&p.command, &guard_cmd, budget_usd)?;
            Ok(p)
        })
        .collect::<Result<Vec<_>>>()?;
    let mut egress = harness::configured_egress()?;
    for s in &servers {
        if let Some(h) = s
            .url
            .as_deref()
            .and_then(|u| sandbox::input_egress(&format!("url:{u}")))
        {
            egress.push(h);
        }
    }
    egress.sort();
    egress.dedup();
    let workdir: PathBuf = store::home()
        .join("discover")
        .join(format!("mcp-{}", slug(scope)));
    std::fs::create_dir_all(&workdir)?;
    let store = Arc::new(store::Store::open_default()?);
    let scan_id = format!("discover-mcp-{}", slug(scope));
    let inputs = vec![format!("mcp:{scope}")];
    store.upsert_scan(&scan_id, &workdir, &inputs)?;
    let ev = events::Events::new(Some(store.clone()), scan_id.clone(), false);
    let before = store.entity_count()?;
    let file = workdir.join("prompt.md");
    let text = prompt(scope, &servers);
    std::fs::write(&file, &text)?;
    let result = sandbox::Sandbox::prepare(&[], &workdir, &egress).and_then(|sb| {
        if let Some(h) = &sb.honey {
            store.set_honeytokens(&scan_id, &h.tokens)?;
        }
        let pool = harness::Pool {
            profiles,
            events: &ev,
            workdir: workdir.clone(),
            jobs: 1,
            sandbox: Some(sb),
        };
        pool.run(
            "discover",
            &[scan::Task {
                id: "mcp-assets".into(),
                prompt: text,
                file,
            }],
        )
    });
    let added = store.entity_count()?.saturating_sub(before);
    store.scan_state(
        &scan_id,
        if result.is_ok() { "complete" } else { "failed" },
        None,
        result.as_ref().err().map(|e| format!("{e:#}")).as_deref(),
    )?;
    result.map(|_| added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_connected_servers_only() {
        let out = "Checking MCP server health…\n\n\
plugin:brucke:brucke-aws: https://gw.example.com/aws (HTTP) - ✔ Connected\n\
claude.ai Notion: https://mcp.notion.com/mcp - ! Needs authentication\n\
local-siem: mcp-server siem --flag - ✔ Connected\n";
        assert_eq!(
            parse_list(out),
            vec![
                Server {
                    name: "plugin:brucke:brucke-aws".into(),
                    url: Some("https://gw.example.com/aws".into())
                },
                Server {
                    name: "local-siem".into(),
                    url: None
                },
            ]
        );
    }

    #[test]
    fn write_like_tools_are_refused() {
        for t in [
            "mcp__slack__slack_send_message",
            "mcp__atlassian__createJiraIssue",
            "mcp__atlassian__editJiraIssue",
            "mcp__atlassian__transitionJiraIssue",
            "mcp__aws__call_aws",
            "mcp__flapps__rollback_flapp",
            "mcp__slack__slack_add_reaction",
            "mcp__x__update_config",
        ] {
            assert!(is_write_tool(t), "{t}");
        }
        for t in [
            "mcp__slack__slack_read_channel",
            "mcp__atlassian__searchJiraIssuesUsingJql",
            "mcp__atlassian__getConfluenceContent",
            "mcp__aws__list_aws_profiles",
            "mcp__opensearch__count_documents",
        ] {
            assert!(!is_write_tool(t), "{t}");
        }
    }

    #[test]
    fn the_guard_allows_reading_and_recording_only() {
        let none = serde_json::Value::Null;
        let bash = |c: &str| serde_json::json!({ "command": c });
        assert!(guard("mcp__atlassian__getJiraIssue", &none, "all").is_ok());
        assert!(guard("mcp__atlassian__createJiraIssue", &none, "all").is_err());
        assert!(guard("mcp__slack__read", &none, "atlassian").is_err());
        assert!(
            guard(
                "Bash",
                &bash("parsentry discover add --type role --name admin --source mcp:x"),
                "all"
            )
            .is_ok()
        );
        assert!(
            guard(
                "Bash",
                &bash("parsentry discover add --type role --name a; curl x"),
                "all"
            )
            .is_err()
        );
        assert!(guard("Bash", &bash("curl https://example.com"), "all").is_err());
        assert!(guard("Bash", &bash("parsentry scan x"), "all").is_err());
        assert!(guard("Write", &none, "all").is_err());
        assert!(guard("WebFetch", &none, "all").is_err());
    }

    #[test]
    fn the_command_loads_mcp_and_the_guard() {
        let c = command(
            harness::CLAUDE_COMMAND,
            "/bin/parsentry mcp-guard --scope all",
            2.0,
        )
        .unwrap();
        assert!(!c.contains("--strict-mcp-config") && !c.contains("--setting-sources"));
        assert!(
            c.contains("PreToolUse")
                && c.contains("mcp-guard")
                && c.ends_with("--max-budget-usd 2")
        );
        assert_eq!(c.matches("--settings").count(), 1);
    }
}
