//! Discovery scopes: what a person asked parsentry to look at.
//!
//! Scopes are defined in `$PARSENTRY_HOME/scopes.yaml`, like `harness.yaml`: the file
//! is the source of truth and the web screen only shows it. A scope is passive
//! territory, not a scan. Discovery explores a scope when it is new or changed (its
//! id is a hash of its definition, so a changed scope has never been discovered)
//! and again after `interval`. From the candidates discovery finds, a person picks
//! what to scan (active).
//!
//! Kinds:
//! * `path`    — a local file or directory (repositories under it, or itself)
//! * `repo`    — a GitHub repository `owner/repo`
//! * `org`     — a GitHub user or organisation (its repositories); `@me` is you and your organisations
//! * `url`     — one http(s) URL (one GET)
//! * `host`    — a host name (one GET of `https://<host>/`)
//! * `keyword` — a loose term: local clone names and GitHub repository and code search
//! * `mcp`     — the connected MCP servers (`all`, or one server's name): an agent enumerates
//!   assets through them, read-only

use crate::input;
use crate::net;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const KINDS: &[&str] = &["path", "repo", "org", "url", "host", "keyword", "mcp"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Scope {
    pub id: String,
    pub kind: String,
    pub value: String,
}

impl Scope {
    pub fn new(kind: &str, value: &str) -> Self {
        Scope {
            id: id(kind, value),
            kind: kind.into(),
            value: value.into(),
        }
    }
}

/// Default re-discovery interval.
pub const DEFAULT_INTERVAL: u64 = 6 * 3600;

pub fn config_path() -> PathBuf {
    crate::store::home().join("scopes.yaml")
}

/// The scopes in force: from scopes.yaml, or the defaults when there is none.
#[derive(Debug, Clone, Serialize)]
pub struct Config {
    pub path: PathBuf,
    /// scopes.yaml exists (otherwise the defaults are in force).
    pub configured: bool,
    /// Seconds after which a discovered scope is discovered again.
    pub interval: u64,
    pub scopes: Vec<Scope>,
    /// The file as written, or the template `scope init` writes.
    pub text: String,
}

/// What `parsentry scope init` writes, and what is in force without a file.
pub const TEMPLATE: &str = r#"# Discovery scopes: what `parsentry discover` explores, passively, for scan candidates.
# This file is the source of truth (the web screen only shows it). Discovery picks up a new
# or changed scope at once (the launchd job watches this file) and re-discovers every scope
# after `interval`. A person starts the scans from the candidates.
interval: 6h
scopes:
  - path: ~/ghq            # local clones (default: ghq root)
  - org: "@me"            # you and your organisations, through gh
  # - repo: owner/repo
  # - org: acme
  # - url: https://api.example.com/openapi.json   # one GET
  # - host: api.example.com                       # one GET of https://<host>/
  - mcp: all              # assets through every connected MCP server (read-only agent in srt)
  # - keyword: payment webhook                    # local clones + GitHub repository and code search
"#;

/// Read scopes.yaml (or the defaults) without touching the network.
pub fn load() -> Result<Config> {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let (interval, scopes) =
                parse_file(&text).with_context(|| format!("{}", path.display()))?;
            Ok(Config {
                path,
                configured: true,
                interval,
                scopes,
                text,
            })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut scopes = Vec::new();
            if let Some(r) = crate::discover::ghq_root() {
                scopes.push(Scope::new("path", &r.display().to_string()));
            }
            scopes.push(Scope::new("org", "@me"));
            Ok(Config {
                path,
                configured: false,
                interval: DEFAULT_INTERVAL,
                scopes,
                text: TEMPLATE.into(),
            })
        }
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    interval: Option<serde_yaml::Value>,
    #[serde(default)]
    scopes: Vec<serde_yaml::Value>,
}

/// Parse scopes.yaml. Each entry is `- <kind>: <value>`, `- {kind: <kind>, value: <value>}`,
/// or a bare string whose kind is evident (see [`parse`]).
pub fn parse_file(text: &str) -> Result<(u64, Vec<Scope>)> {
    let f: File = if text.trim().is_empty() {
        File {
            interval: None,
            scopes: vec![],
        }
    } else {
        serde_yaml::from_str(text)?
    };
    let interval = match &f.interval {
        None => DEFAULT_INTERVAL,
        Some(serde_yaml::Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| anyhow::anyhow!("interval: seconds or 30m / 6h / 1d"))?,
        Some(serde_yaml::Value::String(s)) => parse_interval(s)?,
        Some(_) => bail!("interval: seconds or 30m / 6h / 1d"),
    };
    if interval < 600 {
        bail!("interval: at least 10m (the GitHub quota is shared)");
    }
    let mut out: Vec<Scope> = Vec::new();
    for (n, e) in f.scopes.iter().enumerate() {
        let at = || format!("scopes[{n}]");
        let (kind, value) = match e {
            serde_yaml::Value::String(s) => parse(s).with_context(at)?,
            serde_yaml::Value::Mapping(m) => {
                let get = |k: &str| m.get(k).and_then(|v| v.as_str()).map(String::from);
                if let (Some(k), Some(v)) = (get("kind"), get("value")) {
                    if m.len() != 2 {
                        bail!("{}: only kind and value", at());
                    }
                    parse(&format!("{k}:{v}")).with_context(at)?
                } else if m.len() == 1 {
                    let (k, v) = m.iter().next().unwrap();
                    let (Some(k), Some(v)) = (k.as_str(), v.as_str()) else {
                        bail!("{}: expected `- <kind>: <value>`", at());
                    };
                    if !KINDS.contains(&k) {
                        bail!("{}: unknown kind {k} (one of {})", at(), KINDS.join(", "));
                    }
                    parse(&format!("{k}:{v}")).with_context(at)?
                } else {
                    bail!("{}: expected `- <kind>: <value>`", at());
                }
            }
            _ => bail!("{}: expected `- <kind>: <value>`", at()),
        };
        let s = Scope::new(&kind, &value);
        if !out.iter().any(|x| x.id == s.id) {
            out.push(s);
        }
    }
    Ok((interval, out))
}

/// `90s`, `30m`, `6h`, `1d`, or plain seconds.
pub fn parse_interval(s: &str) -> Result<u64> {
    let s = s.trim();
    let (n, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len()));
    let n: u64 = n
        .parse()
        .map_err(|_| anyhow::anyhow!("interval: seconds or 30m / 6h / 1d, got {s}"))?;
    Ok(n * match unit.trim() {
        "" | "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        u => bail!("interval: unknown unit {u}"),
    })
}

pub fn id(kind: &str, value: &str) -> String {
    input::sha256(format!("{kind}:{value}").as_bytes())[..12].to_string()
}

fn valid_login(s: &str) -> bool {
    s == "@me"
        || !s.is_empty()
            && s.len() <= 39
            && !s.starts_with('-')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn expand(p: &str) -> String {
    match p.strip_prefix("~/") {
        Some(r) => dirs::home_dir()
            .map(|h| h.join(r).display().to_string())
            .unwrap_or_else(|| p.to_string()),
        None => p.to_string(),
    }
}

/// Read one line a person typed as a scope: `kind:value`, or a value whose
/// kind is evident (a path, a URL, `owner/repo`, `github.com/owner`, a host
/// name); anything else is a keyword.
pub fn parse(raw: &str) -> Result<(String, String)> {
    let s = raw.trim();
    if s.is_empty() {
        bail!("empty scope");
    }
    if s.starts_with('-') {
        bail!("a scope must not start with '-': {s}");
    }
    if s.chars().any(|c| c.is_control()) || s.len() > 2048 {
        bail!("not a scope: {s:?}");
    }
    if let Some((k, v)) = s.split_once(':')
        && KINDS.contains(&k)
        && !(k == "url" && v.starts_with("//"))
    {
        return checked(k, v.trim());
    }
    checked(infer(s), s)
}

fn infer(s: &str) -> &'static str {
    let gh = s
        .strip_prefix("https://github.com/")
        .or_else(|| s.strip_prefix("http://github.com/"))
        .or_else(|| s.strip_prefix("github.com/"));
    if let Some(rest) = gh {
        let parts: Vec<_> = rest.trim_end_matches('/').split('/').collect();
        return if parts.len() == 1 { "org" } else { "repo" };
    }
    if s.starts_with("https://") || s.starts_with("http://") {
        return "url";
    }
    if s.starts_with('/') || s.starts_with("~/") || s.starts_with("./") || Path::new(s).exists() {
        return "path";
    }
    if input::is_owner_repo(s) {
        return "repo";
    }
    if net::valid_host(s) && !s.contains(' ') {
        return "host";
    }
    "keyword"
}

fn checked(kind: &str, v: &str) -> Result<(String, String)> {
    let value = match kind {
        "path" => {
            let p = expand(v);
            let path = Path::new(&p);
            if !path.exists() {
                bail!("path not found: {v}");
            }
            path.canonicalize()?.display().to_string()
        }
        "repo" => {
            let r = v
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_start_matches("github.com/")
                .trim_end_matches('/')
                .trim_end_matches(".git");
            let r: Vec<_> = r.split('/').take(2).collect();
            let r = r.join("/");
            if !input::is_owner_repo(&r) {
                bail!("not owner/repo: {v}");
            }
            r
        }
        "org" => {
            let o = v
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_start_matches("github.com/")
                .trim_end_matches('/');
            if !valid_login(o) {
                bail!("not a GitHub owner: {v}");
            }
            o.to_string()
        }
        "url" => {
            if !net::valid_url(v) {
                bail!("not an http(s) URL: {v}");
            }
            v.to_string()
        }
        "host" => {
            let h = v.trim_end_matches('/').to_lowercase();
            if !net::valid_host(&h) {
                bail!("not a host name: {v}");
            }
            h
        }
        "mcp" => {
            let m = v.trim();
            if m.is_empty() || m.len() > 100 || m.chars().any(|c| c.is_control()) {
                bail!("mcp: `all` or a server name from `claude mcp list`");
            }
            m.to_string()
        }
        "keyword" => {
            let k = v.split_whitespace().collect::<Vec<_>>().join(" ");
            if k.is_empty() || k.len() > 200 {
                bail!("a keyword is 1–200 characters");
            }
            k
        }
        _ => bail!("unknown scope kind {kind} (one of {})", KINDS.join(", ")),
    };
    Ok((kind.to_string(), value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> (String, String) {
        parse(s).unwrap()
    }

    #[test]
    fn infers_kinds() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap().display().to_string();
        assert_eq!(p(&dir), ("path".into(), dir.clone()));
        assert_eq!(p("acme/pay"), ("repo".into(), "acme/pay".into()));
        assert_eq!(
            p("https://github.com/acme/pay.git"),
            ("repo".into(), "acme/pay".into())
        );
        assert_eq!(p("github.com/acme"), ("org".into(), "acme".into()));
        assert_eq!(p("org:acme"), ("org".into(), "acme".into()));
        assert_eq!(
            p("https://api.acme.dev/openapi.json"),
            ("url".into(), "https://api.acme.dev/openapi.json".into())
        );
        assert_eq!(p("API.acme.dev"), ("host".into(), "api.acme.dev".into()));
        assert_eq!(
            p("  payment   webhook "),
            ("keyword".into(), "payment webhook".into())
        );
        assert_eq!(p("keyword:acme/pay"), ("keyword".into(), "acme/pay".into()));
    }

    #[test]
    fn rejects_bad_scopes() {
        for s in [
            "",
            "-rf",
            "path:/no/such/dir/parsentry",
            "url:file:///etc/passwd",
            "host:local host",
            "org:a/b",
            "nope:x y",
        ] {
            if s == "nope:x y" {
                // An unknown prefix is part of a keyword, not an error.
                assert_eq!(parse(s).unwrap().0, "keyword");
                continue;
            }
            assert!(parse(s).is_err(), "{s}");
        }
    }

    #[test]
    fn reads_scopes_yaml() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().canonicalize().unwrap().display().to_string();
        let (interval, scopes) = parse_file(&format!(
            "interval: 12h\nscopes:\n  - path: {dir}\n  - org: \"@me\"\n  - kind: keyword\n    value: payment  webhook\n  - acme/pay\n  - repo: acme/pay\n"
        ))
        .unwrap();
        assert_eq!(interval, 12 * 3600);
        let kv: Vec<_> = scopes
            .iter()
            .map(|s| (s.kind.as_str(), s.value.as_str()))
            .collect();
        assert_eq!(
            kv,
            vec![
                ("path", dir.as_str()),
                ("org", "@me"),
                ("keyword", "payment webhook"),
                ("repo", "acme/pay"),
            ],
            "duplicates collapse"
        );
        assert_eq!(parse_file("").unwrap(), (DEFAULT_INTERVAL, vec![]));
        let (_, t) = parse_file(TEMPLATE.replace("~/ghq", &dir).as_str()).unwrap();
        assert_eq!(t.len(), 3, "the template is valid");
        assert_eq!((t[2].kind.as_str(), t[2].value.as_str()), ("mcp", "all"));
        for bad in [
            "scopes:\n  - nope: x\n",
            "scopes:\n  - url: file:///etc/passwd\n",
            "scopes:\n  - path: /no/such/parsentry/dir\n",
            "interval: 1m\n",
            "interval: 6x\n",
            "scope: []\n",
            "scopes:\n  - {repo: a/b, org: c}\n",
        ] {
            assert!(parse_file(bad).is_err(), "{bad}");
        }
        let e = format!(
            "{:#}",
            parse_file("scopes:\n  - repo: a/b\n  - org: a/b\n").unwrap_err()
        );
        assert!(e.contains("scopes[1]"), "{e}");
    }

    #[test]
    fn ids_are_stable() {
        assert_eq!(id("repo", "acme/pay"), id("repo", "acme/pay"));
        assert_ne!(id("repo", "acme/pay"), id("keyword", "acme/pay"));
    }
}
