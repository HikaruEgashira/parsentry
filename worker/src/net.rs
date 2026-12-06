//! Network targets: a URL or host is read with one passive HTTP GET.
//!
//! Discovery and ingest never probe, crawl, enumerate paths or send payloads.
//! One request to exactly the URL a person put in scope (redirects followed, at
//! most 3), with a size and time limit, through the local `curl`. Discovery makes
//! it conditional (ETag / Last-Modified), so an unchanged target sends no body.

use anyhow::{Result, bail};
use std::process::Command;

/// Largest body read from a network target.
pub const MAX_BYTES: u64 = 5_000_000;
const MARK: &[u8] = b"\n__PARSENTRY_HTTP__ ";

#[derive(Debug, Clone)]
pub struct Fetched {
    pub status: u16,
    pub content_type: String,
    pub final_url: String,
    pub body: Vec<u8>,
    /// Validators for the next, conditional, request.
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// A header value the server sent, safe to send back (no CR/LF or other controls).
fn header_value(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty() && v.len() < 512 && !v.chars().any(|c| c.is_control())).then(|| v.to_string())
}

/// An http(s) URL with nothing a shell or curl could read as something else.
pub fn valid_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://"))
        && u.len() < 2048
        && u.len() > "http://".len()
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A DNS name or IP address, optionally with a port.
pub fn valid_host(h: &str) -> bool {
    let (name, port) = match h.rsplit_once(':') {
        Some((n, p)) => (n, Some(p)),
        None => (h, None),
    };
    port.is_none_or(|p| !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_digit()))
        && name.contains('.')
        && name.len() <= 253
        && name.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
}

/// One GET of `url`.
pub fn fetch(url: &str) -> Result<Fetched> {
    fetch_if_changed(url, None, None)
}

/// One conditional GET: with the validators of the last response, an unchanged
/// target answers 304 with no body.
pub fn fetch_if_changed(
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<Fetched> {
    if !valid_url(url) {
        bail!("not an http(s) URL: {url}");
    }
    let mut conditional: Vec<String> = Vec::new();
    if let Some(e) = etag.and_then(header_value) {
        conditional.extend(["-H".into(), format!("If-None-Match: {e}")]);
    }
    if let Some(m) = last_modified.and_then(header_value) {
        conditional.extend(["-H".into(), format!("If-Modified-Since: {m}")]);
    }
    let o = Command::new("curl")
        .args(&conditional)
        .args([
            "-sS",
            "-L",
            "--max-redirs",
            "3",
            "--max-time",
            "20",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-filesize",
            &MAX_BYTES.to_string(),
            "-A",
            "parsentry (passive; one request)",
            "-w",
            "\n__PARSENTRY_HTTP__ %{http_code}\t%{content_type}\t%{url_effective}\t%header{etag}\t%header{last-modified}",
            "--",
            url,
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| anyhow::anyhow!("curl: {e}"))?;
    if !o.status.success() {
        bail!(
            "GET {url} failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    parse(&o.stdout).ok_or_else(|| anyhow::anyhow!("GET {url}: unreadable response"))
}

fn parse(out: &[u8]) -> Option<Fetched> {
    let at = out.windows(MARK.len()).rposition(|w| w == MARK)?;
    let tail = String::from_utf8_lossy(&out[at + MARK.len()..]).into_owned();
    let f: Vec<&str> = tail.split('\t').collect();
    let field = |i: usize| f.get(i).map(|s| s.trim()).unwrap_or("");
    Some(Fetched {
        status: field(0).parse().ok()?,
        content_type: field(1).to_lowercase(),
        final_url: field(2).to_string(),
        body: out[..at].to_vec(),
        etag: header_value(field(3)),
        last_modified: header_value(field(4)),
    })
}

/// What a response is, for naming the artifact and scoring the target.
pub fn describe(f: &Fetched) -> (&'static str, String) {
    let text = String::from_utf8_lossy(&f.body[..f.body.len().min(200_000)]);
    let head = text.trim_start();
    let api = head.contains("\"openapi\"")
        || head.contains("\"swagger\"")
        || head.starts_with("openapi:")
        || head.starts_with("swagger:")
        || head.contains("\nopenapi:");
    let ct = &f.content_type;
    let json = ct.contains("json") || head.starts_with('{') || head.starts_with('[');
    let yaml = ct.contains("yaml") || head.starts_with("openapi:") || head.starts_with("swagger:");
    let (ext, kind) = if api {
        (if json { "json" } else { "yaml" }, "openapi")
    } else if ct.contains("html") || head.to_lowercase().starts_with("<!doctype html") {
        ("html", "page")
    } else if json {
        ("json", "response")
    } else if yaml {
        ("yaml", "response")
    } else if ct.contains("markdown") {
        ("md", "page")
    } else {
        ("txt", "page")
    };
    let title = if ext == "html" {
        let l = text.to_lowercase();
        l.find("<title")
            .and_then(|s| l[s..].find('>').map(|e| s + e + 1))
            .and_then(|s| {
                l[s..]
                    .find("</title>")
                    .map(|e| text[s..s + e].trim().to_string())
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    (
        ext,
        if kind == "openapi" {
            "openapi".into()
        } else if title.is_empty() {
            kind.into()
        } else {
            format!("{kind}: {}", title.chars().take(80).collect::<String>())
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_and_hosts() {
        assert!(valid_url("https://api.example.com/openapi.json"));
        assert!(!valid_url("file:///etc/passwd"));
        assert!(!valid_url("https://x y"));
        assert!(!valid_url("-https://x"));
        assert!(valid_host("api.example.com"));
        assert!(valid_host("10.0.0.1:8443"));
        assert!(!valid_host("localhost"));
        assert!(!valid_host("a..b"));
        assert!(!valid_host("-x.com"));
    }

    #[test]
    fn parses_curl_output() {
        let mut out = b"{\"openapi\": \"3.1.0\"}".to_vec();
        out.extend_from_slice(
            b"\n__PARSENTRY_HTTP__ 200\tapplication/json; charset=utf-8\thttps://e.x/o.json\tW/\"abc\"\t",
        );
        let f = parse(&out).unwrap();
        assert_eq!(f.status, 200);
        assert_eq!(f.content_type, "application/json; charset=utf-8");
        assert_eq!(f.final_url, "https://e.x/o.json");
        assert_eq!(f.etag.as_deref(), Some("W/\"abc\""));
        assert_eq!(f.last_modified, None);
        assert_eq!(header_value("a\r\nX-Evil: 1"), None);
        assert_eq!(describe(&f), ("json", "openapi".into()));
        let page = Fetched {
            status: 200,
            content_type: "text/html".into(),
            final_url: String::new(),
            body: b"<html><head><TITLE> Acme Pay </TITLE></head></html>".to_vec(),
            etag: None,
            last_modified: None,
        };
        assert_eq!(describe(&page), ("html", "page: Acme Pay".into()));
    }
}
