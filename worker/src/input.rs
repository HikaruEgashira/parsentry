//! Input resolution and classification.
//!
//! Parsentry accepts any mix of inputs: a GitHub `owner/repo`, a git URL, a local
//! directory, or individual files (controls catalogs, specification documents,
//! formal specs, IaC, API definitions, CI workflows, source code, Office documents).
//! Every input is reduced to a list of [`Artifact`]s with a stable content hash, so
//! later phases can decide what changed without knowing where the bytes came from.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Upper bound on the text kept per artifact. The agent reads the original file
/// for anything longer; the corpus only needs enough to classify and summarise.
const MAX_TEXT: usize = 256 * 1024;
const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Governance controls: Gemara / OSCAL catalogs, control descriptions.
    Controls,
    /// Natural-language specifications, design docs, RFCs, ADRs.
    Specification,
    /// Formal specifications (TLA+, Alloy, P, Quint).
    FormalSpec,
    /// Infrastructure as code (Terraform, CloudFormation, Kubernetes, Helm, Nix).
    Infrastructure,
    /// Interface definitions (OpenAPI, GraphQL, protobuf, AsyncAPI).
    Interface,
    /// CI/CD workflows (GitHub Actions, GitLab CI, Buildkite).
    Pipeline,
    /// Package manifests and lockfiles.
    Manifest,
    /// Application source code.
    Source,
    /// Anything else with readable text.
    Document,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Artifact {
    /// Path relative to the input root, prefixed by the input label.
    pub id: String,
    /// Absolute path on disk the agent can read.
    pub path: PathBuf,
    pub kind: Kind,
    pub sha256: String,
    pub bytes: u64,
    /// Format detail, e.g. `gemara-control-catalog`, `openapi`, `tla+`, `rust`.
    pub format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Input {
    pub label: String,
    pub origin: String,
    pub root: PathBuf,
}

/// Resolve a user-supplied input into a local root. Remote repositories are
/// shallow-cloned into `work/` once and fetched on subsequent runs.
pub fn resolve(spec: &str, work: &Path) -> Result<Input> {
    if let Some(url) = spec.strip_prefix("url:") {
        return resolve_url(url, work);
    }
    let p = Path::new(spec);
    if p.exists() {
        let root = p.canonicalize()?;
        let label = root
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "input".into());
        return Ok(Input {
            label,
            origin: root.display().to_string(),
            root,
        });
    }
    let url = if spec.starts_with("https://") || spec.starts_with("git@") {
        spec.to_string()
    } else if is_owner_repo(spec) {
        format!("https://github.com/{spec}.git")
    } else {
        bail!(
            "input not found: {spec} (expected a path, owner/repo, git URL, or url:<http(s) URL>)"
        );
    };
    let label = url
        .trim_end_matches(".git")
        .rsplit('/')
        .take(2)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("-");
    let dest = work.join("repos").join(&label);
    if dest.join(".git").exists() {
        run_git(&dest, &["fetch", "--depth", "1", "origin", "HEAD"])?;
        run_git(&dest, &["reset", "--hard", "FETCH_HEAD"])?;
    } else {
        std::fs::create_dir_all(dest.parent().unwrap())?;
        let st = Command::new("git")
            .args(["clone", "--depth", "1", "--quiet", &url])
            .arg(&dest)
            .status()
            .context("git clone")?;
        if !st.success() {
            bail!("git clone failed: {url}");
        }
    }
    Ok(Input {
        label,
        origin: url,
        root: dest,
    })
}

/// A network target: one GET of exactly this URL, kept as the input's only artifact
/// (an OpenAPI document as `openapi.json|yaml`, a page as `page.html`). Passive: no
/// probing, crawling or follow-up requests.
fn resolve_url(url: &str, work: &Path) -> Result<Input> {
    let f = crate::net::fetch(url)?;
    if f.status >= 400 {
        bail!("GET {url}: HTTP {}", f.status);
    }
    let (ext, what) = crate::net::describe(&f);
    let label: String = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let dest = work.join("urls").join(&label);
    if dest.exists() {
        std::fs::remove_dir_all(&dest)?;
    }
    std::fs::create_dir_all(&dest)?;
    let name = match what.as_str() {
        "openapi" => format!("openapi.{ext}"),
        "response" => format!("response.{ext}"),
        _ => format!("page.{ext}"),
    };
    std::fs::write(dest.join(name), &f.body)?;
    Ok(Input {
        label,
        origin: url.to_string(),
        root: dest,
    })
}

fn run_git(dir: &Path, args: &[&str]) -> Result<()> {
    let st = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .arg("--quiet")
        .status()?;
    if !st.success() {
        bail!("git {} failed in {}", args.join(" "), dir.display());
    }
    Ok(())
}

pub fn is_owner_repo(s: &str) -> bool {
    let parts: Vec<_> = s.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
        && !parts[0].starts_with('.')
}

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".terraform",
    ".next",
    "vendor",
    ".cache",
    ".direnv",
    "states",
];

/// Walk an input and classify every readable file.
pub fn collect(input: &Input) -> Result<Vec<Artifact>> {
    let mut out = Vec::new();
    let single = input.root.is_file();
    let walker = walkdir::WalkDir::new(&input.root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            !(e.file_type().is_dir()
                && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        });
    for entry in walker {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let meta = entry.metadata()?;
        if meta.len() == 0 || meta.len() > MAX_FILE {
            continue;
        }
        let rel = if single {
            path.file_name().unwrap().to_string_lossy().into_owned()
        } else {
            path.strip_prefix(&input.root)?
                .to_string_lossy()
                .replace('\\', "/")
        };
        let bytes = std::fs::read(path)?;
        let Some((kind, format)) = classify(&rel, &bytes) else {
            continue;
        };
        out.push(Artifact {
            id: format!("{}/{}", input.label, rel),
            path: path.to_path_buf(),
            kind,
            sha256: hex(&Sha256::digest(&bytes)),
            bytes: meta.len(),
            format,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Classify a file by name and content. Returns `None` for binaries we cannot
/// turn into text (images, archives) so they never reach the agent.
pub fn classify(rel: &str, bytes: &[u8]) -> Option<(Kind, String)> {
    let lower = rel.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let k = |kind: Kind, f: &str| Some((kind, f.to_string()));

    match ext {
        "docx" | "pptx" | "xlsx" => return k(Kind::Specification, ext),
        "pdf" => return k(Kind::Specification, "pdf"),
        _ => {}
    }
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return None;
    }
    let text = std::str::from_utf8(&bytes[..bytes.len().min(MAX_TEXT)])
        .ok()
        .or_else(|| {
            // A truncated multi-byte sequence at the cut is still text.
            std::str::from_utf8(&bytes[..bytes.len().min(MAX_TEXT).saturating_sub(4)]).ok()
        })?;

    match ext {
        "tla" | "cfg"
            if ext == "tla" || text.contains("INVARIANT") || text.contains("SPECIFICATION") =>
        {
            return k(Kind::FormalSpec, "tla+");
        }
        "als" => return k(Kind::FormalSpec, "alloy"),
        "qnt" => return k(Kind::FormalSpec, "quint"),
        "p" if text.contains("machine ") => return k(Kind::FormalSpec, "p"),
        "tf" | "hcl" => return k(Kind::Infrastructure, "terraform"),
        "nix" => return k(Kind::Infrastructure, "nix"),
        "proto" => return k(Kind::Interface, "protobuf"),
        "graphql" | "gql" => return k(Kind::Interface, "graphql"),
        "cue" => return k(Kind::Controls, "cue"),
        _ => {}
    }
    if lower.contains(".github/workflows/")
        || name == ".gitlab-ci.yml"
        || lower.contains(".buildkite/")
    {
        return k(Kind::Pipeline, "ci-workflow");
    }
    if matches!(name, "dockerfile" | "containerfile") || name.ends_with(".dockerfile") {
        return k(Kind::Infrastructure, "dockerfile");
    }
    const MANIFESTS: &[&str] = &[
        "cargo.toml",
        "cargo.lock",
        "package.json",
        "package-lock.json",
        "bun.lock",
        "go.mod",
        "go.sum",
        "pyproject.toml",
        "requirements.txt",
        "uv.lock",
        "gemfile",
        "gemfile.lock",
        "pom.xml",
        "build.gradle",
        "composer.json",
        "mix.exs",
    ];
    if MANIFESTS.contains(&name) {
        return k(Kind::Manifest, name);
    }
    if matches!(ext, "yaml" | "yml" | "json") {
        return Some(classify_structured(text, ext));
    }
    if let Some(lang) = source_language(ext) {
        return k(Kind::Source, lang);
    }
    if matches!(
        ext,
        "md" | "markdown" | "rst" | "adoc" | "txt" | "org" | "html"
    ) || ext.is_empty()
    {
        let controlish = [
            "統制",
            "管理策",
            "control objective",
            "assessment requirement",
            "soc 2",
            "iso 27001",
            "nist 800",
        ];
        let l = text
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if controlish.iter().filter(|w| l.contains(*w)).count() >= 2 {
            return k(Kind::Controls, "prose");
        }
        return k(
            Kind::Specification,
            if ext.is_empty() { "text" } else { ext },
        );
    }
    k(Kind::Document, ext)
}

fn classify_structured(text: &str, ext: &str) -> (Kind, String) {
    let head: String = text.chars().take(4096).collect();
    let has = |s: &str| head.contains(s);
    let f = |k: Kind, s: &str| (k, s.to_string());
    if has("type: ControlCatalog") || has("\"ControlCatalog\"") {
        return f(Kind::Controls, "gemara-control-catalog");
    }
    if has("type: ThreatCatalog")
        || has("type: RiskCatalog")
        || has("type: Policy")
        || has("gemara-version")
    {
        return f(Kind::Controls, "gemara");
    }
    if has("\"catalog\"") && has("\"oscal-version\"") || has("oscal-version:") {
        return f(Kind::Controls, "oscal");
    }
    if has("runs-on:") && (has("jobs:") || has("steps:")) {
        return f(Kind::Pipeline, "github-actions");
    }
    if has("openapi:") || has("\"openapi\"") || has("swagger:") || has("\"swagger\"") {
        return f(Kind::Interface, "openapi");
    }
    if has("asyncapi:") {
        return f(Kind::Interface, "asyncapi");
    }
    if has("apiVersion:") && has("kind:") {
        return f(Kind::Infrastructure, "kubernetes");
    }
    if has("AWSTemplateFormatVersion") || has("Resources:") && has("Type: AWS::") {
        return f(Kind::Infrastructure, "cloudformation");
    }
    f(Kind::Document, ext)
}

fn source_language(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "go" => "go",
        "py" => "python",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "tsx" | "mts" => "typescript",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "rb" => "ruby",
        "php" => "php",
        "cs" => "csharp",
        "c" | "h" => "c",
        "cc" | "cpp" | "hpp" | "cxx" => "cpp",
        "swift" => "swift",
        "scala" => "scala",
        "ex" | "exs" => "elixir",
        "sh" | "bash" | "zsh" => "shell",
        "sql" => "sql",
        "lua" => "lua",
        "dart" => "dart",
        "vue" | "svelte" => "javascript",
        "sol" => "solidity",
        "rego" => "rego",
        _ => return None,
    })
}

/// Extract readable text from Office documents so the agent can read controls
/// descriptions delivered as `.docx` / `.pptx`. Returns `None` if the archive is
/// not a recognised OOXML package.
pub fn office_text(path: &Path) -> Option<String> {
    let f = std::fs::File::open(path).ok()?;
    let mut z = zip::ZipArchive::new(f).ok()?;
    let mut names: Vec<String> = z
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .filter(|n| {
            n == "word/document.xml"
                || (n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
                || n == "xl/sharedStrings.xml"
        })
        .collect();
    names.sort_by_key(|n| {
        n.trim_start_matches("ppt/slides/slide")
            .trim_end_matches(".xml")
            .parse::<u32>()
            .unwrap_or(0)
    });
    let mut out = String::new();
    for n in names {
        let mut xml = String::new();
        z.by_name(&n).ok()?.read_to_string(&mut xml).ok()?;
        out.push_str(&xml_text(&xml));
        out.push_str("\n\n");
    }
    (!out.trim().is_empty()).then_some(out)
}

/// Strip XML tags, turning paragraph ends into newlines.
fn xml_text(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len() / 4);
    let mut in_tag = false;
    let mut tag = String::new();
    for c in xml.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' => {
                in_tag = false;
                if tag.starts_with("/w:p")
                    || tag.starts_with("/a:p")
                    || tag.starts_with("w:br")
                    || tag.starts_with("/si")
                {
                    out.push('\n');
                } else if tag.starts_with("w:tab") {
                    out.push('\t');
                }
            }
            _ if in_tag => tag.push(c),
            _ => out.push(c),
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn sha256(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_repo() {
        assert!(is_owner_repo("HikaruEgashira/parsentry"));
        assert!(!is_owner_repo("a/b/c"));
        assert!(!is_owner_repo("../x"));
        assert!(!is_owner_repo("./x"));
    }

    #[test]
    fn classifies_governance_and_specs() {
        let c = |p: &str, t: &str| classify(p, t.as_bytes()).unwrap();
        assert_eq!(
            c(
                "controls/catalog.yaml",
                "metadata:\n  type: ControlCatalog\n"
            )
            .1,
            "gemara-control-catalog"
        );
        assert_eq!(c("api.yaml", "openapi: 3.1.0\n").0, Kind::Interface);
        assert_eq!(c("spec/A.tla", "---- MODULE A ----").0, Kind::FormalSpec);
        assert_eq!(c("spec/A.cfg", "INVARIANT Safe").0, Kind::FormalSpec);
        assert_eq!(c(".github/workflows/ci.yml", "on: push").0, Kind::Pipeline);
        assert_eq!(
            c("main.tf", "resource \"x\" \"y\" {}").0,
            Kind::Infrastructure
        );
        assert_eq!(c("src/lib.rs", "fn main() {}").1, "rust");
        assert_eq!(c("docs/design.md", "# Design").0, Kind::Specification);
        assert_eq!(
            c("plan/controls.md", "# 統制記述書\n管理策 CC8.1").0,
            Kind::Controls
        );
        assert_eq!(
            c("k8s/dep.yaml", "apiVersion: v1\nkind: Pod").1,
            "kubernetes"
        );
        assert_eq!(c("Cargo.toml", "[package]").0, Kind::Manifest);
        assert_eq!(c("deck.pptx", "").0, Kind::Specification);
        assert_eq!(
            c("ci/deploy.yml", "on: push\njobs:\n  a:\n    runs-on: x").0,
            Kind::Pipeline
        );
        assert_eq!(
            c(
                "c.md",
                "Each assessment\nrequirement and control\nobjective"
            )
            .0,
            Kind::Controls
        );
    }

    #[test]
    fn rejects_binaries() {
        assert!(classify("logo.png", &[0x89, b'P', b'N', b'G', 0, 0, 1]).is_none());
    }

    #[test]
    fn xml_to_text() {
        let t = xml_text("<w:p><w:r><w:t>A &amp; B</w:t></w:r></w:p><w:p><w:t>C</w:t></w:p>");
        assert_eq!(t, "A & B\nC\n");
    }

    #[test]
    fn collect_walks_and_skips() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("node_modules/x")).unwrap();
        std::fs::write(d.path().join("node_modules/x/i.js"), "x").unwrap();
        std::fs::write(d.path().join("README.md"), "# r").unwrap();
        let input = Input {
            label: "t".into(),
            origin: "t".into(),
            root: d.path().to_path_buf(),
        };
        let a = collect(&input).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "t/README.md");
    }
}
