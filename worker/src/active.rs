//! Active scanning, opt-in per scan: only the targets a person selected when the scan
//! started, only at the level they chose, and only through parsentry.
//!
//! A scan is passive unless its inputs carry `active:<level>:<target>`. The selection is
//! written to `<workdir>/active.json`. Agents never reach a target themselves: their
//! egress stays the model API. They call `parsentry probe`, which asks the run's proxy
//! (outside the sandbox) at the reserved host [`BROKER_HOST`]; the proxy checks the target,
//! method and rate here, sends one request without credentials, and logs it.
//!
//! Levels: `read` — GET / HEAD / OPTIONS; `probe-unauth` — the same requests, also to
//! confirm that protected endpoints refuse a request without credentials (401 / 403).
//! No write methods, no credentials, no payloads, no path enumeration beyond what the
//! agent names one request at a time, under a per-run rate and count limit.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The host `parsentry probe` asks through the proxy (`.invalid` never resolves).
pub const BROKER_HOST: &str = "probe.parsentry.invalid";
/// Requests per minute, and in all, per scan process.
pub const PER_MINUTE: usize = 30;
pub const PER_RUN: usize = 200;
/// Largest body kept from a probe response.
const EXCERPT: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Read,
    ProbeUnauth,
}

impl Level {
    pub fn parse(s: &str) -> Option<Level> {
        match s {
            "read" => Some(Level::Read),
            "probe-unauth" => Some(Level::ProbeUnauth),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::ProbeUnauth => "probe-unauth",
        }
    }
}

/// One selected target: a host (`api.example.com`, `api.example.com:8443`), every
/// subdomain (`*.example.com`), or a URL prefix (`https://api.example.com/v1/`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub target: String,
    pub level: Level,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scope {
    pub targets: Vec<Target>,
}

/// `scheme`, `host`, `port`, the URL without fragment.
fn url_parts(url: &str) -> Option<(&str, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme {
        "https" => 443,
        "http" => 80,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None; // no credentials in URLs
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (authority, default),
    };
    if host.is_empty() {
        return None;
    }
    Some((scheme, host.to_ascii_lowercase(), port))
}

impl Target {
    /// Parse `active:<level>:<target>`.
    pub fn from_input(input: &str) -> Result<Option<Target>> {
        let Some(rest) = input.strip_prefix("active:") else {
            return Ok(None);
        };
        let Some((level, target)) = rest.split_once(':') else {
            bail!(
                "active input {input:?}: expected active:<read|probe-unauth>:<host|*.domain|url>"
            );
        };
        let Some(level) = Level::parse(level) else {
            bail!("active input {input:?}: level must be read or probe-unauth");
        };
        let t = Target {
            target: target.to_string(),
            level,
        };
        if !t.valid() {
            bail!("active input {input:?}: not a host, *.domain or http(s) URL");
        }
        Ok(Some(t))
    }

    fn valid(&self) -> bool {
        let t = &self.target;
        if t.starts_with('-') || t.len() > 512 {
            return false;
        }
        if t.contains("://") {
            return crate::net::valid_url(t) && url_parts(t).is_some();
        }
        let name = t.strip_prefix("*.").unwrap_or(t);
        crate::net::valid_host(name)
    }

    /// Whether `url` (already split) falls in this target.
    fn covers(&self, url: &str, host: &str, port: u16) -> bool {
        let t = self.target.to_ascii_lowercase();
        if t.contains("://") {
            return url.starts_with(&self.target);
        }
        let (name, tport) = match t.rsplit_once(':') {
            Some((n, p)) => (n.to_string(), p.parse::<u16>().ok()),
            None => (t.clone(), None),
        };
        if tport.is_some_and(|p| p != port) {
            return false;
        }
        match name.strip_prefix("*.") {
            Some(domain) => host.ends_with(&format!(".{domain}")),
            None => host == name,
        }
    }
}

impl Scope {
    /// Split `active:` inputs out of a scan's inputs.
    pub fn from_inputs(inputs: &[String]) -> Result<(Scope, Vec<String>)> {
        let mut scope = Scope::default();
        let mut rest = Vec::new();
        for i in inputs {
            match Target::from_input(i)? {
                Some(t) => scope.targets.push(t),
                None => rest.push(i.clone()),
            }
        }
        Ok((scope, rest))
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    pub fn path(workdir: &Path) -> std::path::PathBuf {
        workdir.join("active.json")
    }

    /// Write the selection beside the scan (or remove it: the scan is passive).
    pub fn save(&self, workdir: &Path) -> Result<()> {
        let p = Self::path(workdir);
        if self.is_empty() {
            let _ = std::fs::remove_file(p);
            return Ok(());
        }
        std::fs::write(p, serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    pub fn load(workdir: &Path) -> Option<Scope> {
        let s: Scope =
            serde_json::from_str(&std::fs::read_to_string(Self::path(workdir)).ok()?).ok()?;
        (!s.is_empty() && s.targets.iter().all(Target::valid)).then_some(s)
    }

    /// The level granted to `method url`, or why it is refused.
    pub fn check(&self, method: &str, url: &str) -> std::result::Result<Level, String> {
        if !matches!(method, "GET" | "HEAD" | "OPTIONS") {
            return Err(format!(
                "method {method} is not allowed (GET, HEAD, OPTIONS only)"
            ));
        }
        if !crate::net::valid_url(url) {
            return Err("not an http(s) URL".into());
        }
        let Some((_, host, port)) = url_parts(url) else {
            return Err("URL without a host, or with credentials".into());
        };
        self.targets
            .iter()
            .filter(|t| t.covers(url, &host, port))
            .map(|t| t.level)
            .max()
            .ok_or_else(|| format!("{host}:{port} is not a selected target of this scan"))
    }

    /// For the agents' prompts.
    pub fn prompt(&self) -> String {
        let mut s = String::from(
            "\n## Active verification (selected for this scan)\n\n\
You may send requests to the real system, only to these targets and only through \
`parsentry probe <GET|HEAD|OPTIONS> <url>` (add `--expect-refusal` to confirm that a protected \
endpoint refuses a request without credentials; that needs `probe-unauth`). Your own network \
reaches nothing else. One request per call, no credentials, no payloads; do not enumerate paths. \
A probe's result is evidence: cite it as `PROBE <METHOD> <url> → <status>`.\n\n",
        );
        for t in &self.targets {
            s.push_str(&format!("- `{}` — {}\n", t.target, t.level.as_str()));
        }
        s
    }
}

/// What one probe found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Probe {
    pub method: String,
    pub url: String,
    pub level: Level,
    pub status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub content_type: String,
    pub bytes: usize,
    pub excerpt: String,
    /// With `--expect-refusal`: whether it answered 401 or 403.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<bool>,
}

/// The broker for one scan process: its selection and its rate limit.
#[derive(Debug)]
pub struct Broker {
    pub scope: Scope,
    sent: Mutex<(usize, VecDeque<Instant>)>,
}

impl Broker {
    pub fn new(scope: Scope) -> Broker {
        Broker {
            scope,
            sent: Mutex::new((0, VecDeque::new())),
        }
    }

    /// Check scope, level and rate, then send one request.
    pub fn probe(
        &self,
        method: &str,
        url: &str,
        expect_refusal: bool,
    ) -> std::result::Result<Probe, String> {
        let level = self.scope.check(method, url)?;
        if expect_refusal && level < Level::ProbeUnauth {
            return Err("--expect-refusal needs the probe-unauth level for this target".into());
        }
        {
            let mut g = self.sent.lock().unwrap();
            let now = Instant::now();
            while g
                .1
                .front()
                .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
            {
                g.1.pop_front();
            }
            if g.0 >= PER_RUN {
                return Err(format!("this run has sent its {PER_RUN} requests"));
            }
            if g.1.len() >= PER_MINUTE {
                return Err(format!("rate limit: {PER_MINUTE} requests per minute"));
            }
            g.0 += 1;
            g.1.push_back(now);
        }
        let mut p = send(method, url).map_err(|e| format!("{e:#}"))?;
        p.level = level;
        if expect_refusal {
            p.refused = Some(matches!(p.status, 401 | 403));
        }
        Ok(p)
    }
}

const MARK: &[u8] = b"\n__PARSENTRY_PROBE__ ";

/// One request through the local curl: no config file, no cookies, no redirects followed
/// (a redirect is reported with its Location, which may be out of scope).
fn send(method: &str, url: &str) -> Result<Probe> {
    let mut c = Command::new("curl");
    c.arg("-q");
    if method == "HEAD" {
        c.arg("-I");
    } else {
        c.args(["-X", method]);
    }
    let o = c
        .args([
            "-sS",
            "--noproxy",
            "127.0.0.1,localhost,::1",
            "--max-time",
            "20",
            "--proto",
            "=http,https",
            "--max-filesize",
            &crate::net::MAX_BYTES.to_string(),
            "-A",
            "parsentry (active; selected target; one request)",
            "-w",
            "\n__PARSENTRY_PROBE__ %{http_code}\t%{content_type}\t%{redirect_url}",
            "--",
            url,
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| anyhow::anyhow!("curl: {e}"))?;
    if !o.status.success() {
        bail!(
            "{method} {url} failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    let out = &o.stdout;
    let at = out
        .windows(MARK.len())
        .rposition(|w| w == MARK)
        .ok_or_else(|| anyhow::anyhow!("{method} {url}: unreadable response"))?;
    let tail = String::from_utf8_lossy(&out[at + MARK.len()..]).into_owned();
    let f: Vec<&str> = tail.split('\t').map(str::trim).collect();
    let body = &out[..at];
    Ok(Probe {
        method: method.to_string(),
        url: url.to_string(),
        level: Level::Read,
        status: f.first().and_then(|s| s.parse().ok()).unwrap_or(0),
        location: f.get(2).filter(|s| !s.is_empty()).map(|s| s.to_string()),
        content_type: f.get(1).unwrap_or(&"").to_lowercase(),
        bytes: body.len(),
        excerpt: String::from_utf8_lossy(&body[..body.len().min(EXCERPT)]).into_owned(),
        refused: None,
    })
}

/// Percent-encode a query value.
pub fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Decode a query value.
pub fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' => {
                let h = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(h, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// `m`, `u`, `e` from the broker request's query.
pub fn broker_query(path: &str) -> Option<(String, String, bool)> {
    let q = path.split_once('?')?.1;
    let (mut m, mut u, mut e) = (None, None, false);
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        match k {
            "m" => m = decode(v),
            "u" => u = decode(v),
            "e" => e = v == "1",
            _ => {}
        }
    }
    Some((m?, u?, e))
}

/// `parsentry probe`: ask the run's proxy. Only works inside a scan's sandbox.
pub fn client(method: &str, url: &str, expect_refusal: bool) -> Result<String> {
    let proxy = std::env::var("http_proxy")
        .or_else(|_| std::env::var("HTTP_PROXY"))
        .map_err(|_| {
            anyhow::anyhow!("parsentry probe runs inside a scan's sandbox (no proxy here)")
        })?;
    let q = format!(
        "http://{BROKER_HOST}/?m={}&u={}&e={}",
        encode(&method.to_ascii_uppercase()),
        encode(url),
        if expect_refusal { 1 } else { 0 }
    );
    let o = Command::new("curl")
        .args(["-q", "-sS", "--max-time", "40", "-x", &proxy, "--", &q])
        .stdin(std::process::Stdio::null())
        .output()?;
    if !o.status.success() {
        bail!("probe: {}", String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(v: &[&str]) -> Scope {
        Scope::from_inputs(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .unwrap()
            .0
    }

    #[test]
    fn inputs_split_and_validate() {
        let (s, rest) = Scope::from_inputs(&[
            "/repo".into(),
            "active:read:api.example.com".into(),
            "framework:SOC2".into(),
        ])
        .unwrap();
        assert_eq!(rest, vec!["/repo", "framework:SOC2"]);
        assert_eq!(s.targets[0].level, Level::Read);
        for bad in [
            "active:write:api.example.com",
            "active:read:-x.example.com",
            "active:read:localhost",
            "active:read:ftp://example.com/",
            "active:read",
        ] {
            assert!(Scope::from_inputs(&[bad.into()]).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_selected_hosts_and_safe_methods() {
        let s = scope(&[
            "active:read:api.example.com",
            "active:probe-unauth:*.internal.example.org",
            "active:read:https://docs.example.net/v1/",
        ]);
        assert_eq!(s.check("GET", "https://api.example.com/x"), Ok(Level::Read));
        assert_eq!(
            s.check("HEAD", "http://api.example.com:80/"),
            Ok(Level::Read)
        );
        assert_eq!(
            s.check("OPTIONS", "https://a.internal.example.org/"),
            Ok(Level::ProbeUnauth)
        );
        assert!(s.check("GET", "https://internal.example.org/").is_err());
        assert!(s.check("GET", "https://evil.example.com/").is_err());
        assert!(s.check("GET", "https://api.example.com.evil.io/").is_err());
        assert!(s.check("GET", "https://docs.example.net/v1/a").is_ok());
        assert!(s.check("GET", "https://docs.example.net/v2/a").is_err());
        assert!(s.check("GET", "https://user:pw@api.example.com/").is_err());
        for m in ["POST", "PUT", "PATCH", "DELETE", "CONNECT", "TRACE"] {
            assert!(s.check(m, "https://api.example.com/").is_err(), "{m}");
        }
        assert!(
            scope(&["active:read:api.example.com:8443"])
                .check("GET", "https://api.example.com/")
                .is_err()
        );
    }

    #[test]
    fn expect_refusal_needs_probe_unauth() {
        let b = Broker::new(scope(&["active:read:api.example.com"]));
        let e = b
            .probe("GET", "https://api.example.com/", true)
            .unwrap_err();
        assert!(e.contains("probe-unauth"));
        // out of scope: refused before any request
        assert!(b.probe("GET", "https://other.example.com/", false).is_err());
        assert!(b.probe("POST", "https://api.example.com/", false).is_err());
    }

    #[test]
    fn query_round_trip() {
        let u = "https://api.example.com/a?b=c&d=é";
        let q = format!("/?m=GET&u={}&e=1", encode(u));
        assert_eq!(broker_query(&q), Some(("GET".into(), u.into(), true)));
    }
}
