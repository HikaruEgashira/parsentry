//! Audit report: a self-contained, print-ready HTML rendering of a finished scan
//! (cover, scope, evidence inventory with digests, the report itself, attestation),
//! and its PDF through a locally installed Chromium-family browser.
//!
//! Agent-written text is never trusted as HTML: raw HTML in the Markdown is escaped,
//! except the `<details>` / `<summary>` wrappers parsentry itself emits.

use anyhow::{Context, Result, bail};
use pulldown_cmark::{Event, Options, Parser, html};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn md_to_html(md: &str) -> String {
    let safe = |h: &str| {
        let t = h.trim();
        match t {
            "<details>" => Some("<details open>".to_string()),
            "</details>" | "<summary>" | "</summary>" => Some(t.to_string()),
            _ => None,
        }
    };
    let events = Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH).map(
        |e| match e {
            Event::Html(h) | Event::InlineHtml(h) => {
                // a single line may carry several allowlisted tags, e.g. <details><summary>X</summary>
                let mut out = String::new();
                let mut rest: &str = &h;
                while let Some(i) = rest.find('<') {
                    out += &esc(&rest[..i]);
                    let j = rest[i..].find('>').map(|j| i + j + 1).unwrap_or(rest.len());
                    let tag = &rest[i..j];
                    out += &safe(tag).unwrap_or_else(|| esc(tag));
                    rest = &rest[j..];
                }
                out += &esc(rest);
                Event::Html(out.into())
            }
            e => e,
        },
    );
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

fn read_json(dir: &Path, f: &str) -> Value {
    std::fs::read_to_string(dir.join(f))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null)
}

struct L<'a> {
    ja: bool,
    _p: std::marker::PhantomData<&'a ()>,
}
impl L<'_> {
    fn t<'b>(&self, en: &'b str, ja: &'b str) -> &'b str {
        if self.ja { ja } else { en }
    }
}

/// Render the audit report for a scan work directory.
pub fn html(dir: &Path, lang: &str, version: &str, generated: &str) -> Result<String> {
    let md = std::fs::read_to_string(dir.join(format!("report.{lang}.md")))
        .or_else(|_| std::fs::read_to_string(dir.join("report.md")))
        .with_context(|| {
            format!(
                "{}: no report.md — the scan has not completed",
                dir.display()
            )
        })?;
    let l = L {
        ja: lang == "ja",
        _p: Default::default(),
    };
    let eval = read_json(dir, "evaluation.json");
    let reqs = eval.as_array().cloned().unwrap_or_default();
    let count = |r: &str| reqs.iter().filter(|x| x["result"] == r).count();
    let overall = ["Failed", "Needs Review", "Not Run", "Passed"]
        .into_iter()
        .find(|r| count(r) > 0)
        .unwrap_or("Not Run");
    let findings = read_json(dir, "findings.json")
        .as_array()
        .map(|a| a.len())
        .unwrap_or(0);
    let system = md
        .lines()
        .next()
        .and_then(|h| h.split_once(": ").map(|(_, s)| s.trim().to_string()))
        .unwrap_or_else(|| "system".into());
    let corpus = read_json(dir, "corpus.json");
    let evidence: String = corpus
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    format!(
                        "<tr><td>{}</td><td>{}</td><td class=mono>{}</td></tr>",
                        esc(e["id"].as_str().unwrap_or("")),
                        esc(e["kind"].as_str().unwrap_or("")),
                        esc(&e["sha256"]
                            .as_str()
                            .unwrap_or("")
                            .chars()
                            .take(16)
                            .collect::<String>())
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let mut artifacts = String::new();
    for f in [
        "evaluation-log.yaml",
        "findings.sarif.json",
        "evaluation.json",
        "findings.json",
        "report.md",
    ] {
        if let Ok(b) = std::fs::read(dir.join(f)) {
            use sha2::Digest;
            let d = sha2::Sha256::digest(&b);
            artifacts += &format!(
                "<tr><td>{f}</td><td class=mono>{}</td></tr>",
                d.iter().map(|x| format!("{x:02x}")).collect::<String>()
            );
        }
    }
    let tone = match overall {
        "Passed" => "ok",
        "Failed" => "bad",
        _ => "warn",
    };
    let body = md_to_html(&md);
    // the report's own H1 is replaced by the cover
    let body = match body.find("</h1>") {
        Some(i) if body.starts_with("<h1>") => body[i + 5..].to_string(),
        _ => body,
    };
    Ok(format!(
        r#"<!doctype html>
<html lang="{lang}"><head><meta charset="utf-8">
<title>{title} — {sys}</title>
<style>
@page {{ size: A4; margin: 18mm 16mm 20mm; @bottom-right {{ content: counter(page) " / " counter(pages); font: 9pt system-ui; color: #737373; }} @bottom-left {{ content: "{title} — {sys}"; font: 9pt system-ui; color: #737373; }} }}
@page :first {{ @bottom-right {{ content: none; }} @bottom-left {{ content: none; }} }}
:root {{ --ink:#0a0a0a; --muted:#737373; --line:#e5e5e5; --ok:#009966; --bad:#e7000b; --warn:#b45309; }}
* {{ box-sizing: border-box; }}
body {{ font: 10.5pt/1.6 "Hiragino Sans","Noto Sans JP",system-ui,-apple-system,"Segoe UI",sans-serif; color: var(--ink); margin: 0 auto; max-width: 820px; padding: 24px; }}
@media print {{ body {{ padding: 0; max-width: none; }} }}
.cover {{ min-height: 245mm; display: flex; flex-direction: column; break-after: page; }}
.cover .kicker {{ letter-spacing: .12em; text-transform: uppercase; color: var(--muted); font-size: 9pt; }}
.cover h1 {{ font-size: 28pt; line-height: 1.2; margin: 8px 0 4px; }}
.cover .sys {{ font-size: 16pt; color: var(--muted); margin: 0 0 32px; }}
.verdict {{ display: inline-block; padding: 6px 14px; border-radius: 999px; font-weight: 700; border: 1.5px solid currentColor; }}
.ok {{ color: var(--ok); }} .bad {{ color: var(--bad); }} .warn {{ color: var(--warn); }}
.meta {{ margin-top: auto; border-top: 1px solid var(--line); padding-top: 12px; }}
dl {{ display: grid; grid-template-columns: max-content 1fr; gap: 4px 16px; margin: 0; }} dt {{ color: var(--muted); }} dd {{ margin: 0; }}
.stats {{ display: grid; grid-template-columns: repeat(5, 1fr); gap: 8px; margin: 20px 0; }}
.stat {{ border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; }} .stat b {{ display: block; font-size: 16pt; }} .stat span {{ color: var(--muted); font-size: 9pt; }}
h2 {{ font-size: 14pt; border-bottom: 1px solid var(--line); padding-bottom: 4px; margin-top: 28px; break-after: avoid; }}
h3 {{ font-size: 11pt; margin: 18px 0 4px; break-after: avoid; }}
table {{ width: 100%; border-collapse: collapse; margin: 8px 0 16px; font-size: 9pt; }}
th, td {{ text-align: left; vertical-align: top; border-bottom: 1px solid var(--line); padding: 5px 6px; }}
th {{ color: var(--muted); font-weight: 600; }} tr {{ break-inside: avoid; }}
code, .mono {{ font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 8.5pt; }}
pre {{ background: #fafafa; border: 1px solid var(--line); border-radius: 6px; padding: 8px 10px; white-space: pre-wrap; word-break: break-word; font-size: 8pt; }}
details summary {{ font-weight: 600; }}
.attest {{ break-before: page; }}
.sign {{ display: grid; grid-template-columns: 1fr 1fr; gap: 24px; margin-top: 32px; }} .sign div {{ border-top: 1px solid var(--ink); padding-top: 4px; color: var(--muted); font-size: 9pt; }}
</style></head><body>
<section class="cover">
<div class="kicker">Parsentry</div>
<h1>{title}</h1>
<p class="sys">{sys}</p>
<div><span class="verdict {tone}">{lbl_eval}: {overall_l}</span></div>
<div class="stats">
<div class="stat"><b>{nreq}</b><span>{lbl_req}</span></div>
<div class="stat"><b class="ok">{np}</b><span>{lbl_pass}</span></div>
<div class="stat"><b class="bad">{nf}</b><span>{lbl_fail}</span></div>
<div class="stat"><b class="warn">{nr}</b><span>{lbl_review}</span></div>
<div class="stat"><b>{findings}</b><span>{lbl_find}</span></div>
</div>
<div class="meta"><dl>
<dt>{lbl_gen}</dt><dd>{generated}</dd>
<dt>{lbl_tool}</dt><dd>parsentry {version}</dd>
<dt>{lbl_method}</dt><dd>{method}</dd>
</dl></div>
</section>
<h2>{lbl_scope}</h2>
<table><thead><tr><th>{lbl_input}</th><th>{lbl_kind}</th><th>SHA-256</th></tr></thead><tbody>{evidence}</tbody></table>
{body}
<section class="attest">
<h2>{lbl_attest}</h2>
<p>{attest}</p>
<table><thead><tr><th>{lbl_art}</th><th>SHA-256</th></tr></thead><tbody>{artifacts}</tbody></table>
<div class="sign"><div>{lbl_prep}</div><div>{lbl_rev}</div></div>
</section>
</body></html>
"#,
        title = l.t("Audit report", "監査報告書"),
        sys = esc(&system),
        lbl_eval = l.t("Evaluation", "評価"),
        overall_l = match overall {
            "Passed" => l.t("Passed", "適合"),
            "Failed" => l.t("Failed", "不適合"),
            "Needs Review" => l.t("Needs Review", "要確認"),
            _ => l.t("Not Run", "未実行"),
        },
        lbl_pass = l.t("Passed", "適合"),
        lbl_fail = l.t("Failed", "不適合"),
        lbl_review = l.t("Needs Review", "要確認"),
        nreq = reqs.len(),
        lbl_req = l.t("Requirements", "要件"),
        np = count("Passed"),
        nf = count("Failed"),
        nr = count("Needs Review"),
        lbl_find = l.t("Findings", "検出事項"),
        lbl_gen = l.t("Generated", "作成日時"),
        lbl_tool = l.t("Tool", "ツール"),
        lbl_method = l.t("Method", "方法"),
        method = l.t(
            "Requirements are formalised as properties of a TLA+ model of the design and of the code, checked exhaustively with TLC, and reviewed against the evidence below.",
            "要件を設計とコードの TLA+ モデル上の性質として形式化し、TLC で網羅的に検査したうえで、下記の証跡と照合しました。"
        ),
        lbl_scope = l.t("Scope and evidence", "対象範囲と証跡"),
        lbl_input = l.t("Input", "入力"),
        lbl_kind = l.t("Kind", "種別"),
        lbl_attest = l.t("Attestation", "証明"),
        attest = l.t(
            "This report was generated from the artifacts below. Recompute their SHA-256 digests to confirm the report describes them; the Gemara EvaluationLog and SARIF are the machine-readable record.",
            "本報告書は下記の成果物から生成されました。SHA-256 を再計算すれば、本報告書がそれらを記述していることを確認できます。機械可読な記録は Gemara EvaluationLog と SARIF です。"
        ),
        lbl_art = l.t("Artifact", "成果物"),
        lbl_prep = l.t("Prepared by", "作成者"),
        lbl_rev = l.t("Reviewed by", "確認者"),
    ))
}

/// A Chromium-family browser that can print to PDF, if one is installed.
pub fn browser() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PARSENTRY_CHROME") {
        return Some(PathBuf::from(p));
    }
    let mac = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    ];
    for p in mac {
        if Path::new(p).exists() {
            return Some(p.into());
        }
    }
    let path = std::env::var_os("PATH")?;
    for name in [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "chrome-headless-shell",
    ] {
        for d in std::env::split_paths(&path) {
            let p = d.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    // Playwright's cached headless shell, a common leftover on developer machines.
    let cache = dirs::cache_dir()?.join("ms-playwright");
    let mut shells: Vec<PathBuf> = walkdir::WalkDir::new(cache)
        .max_depth(3)
        .into_iter()
        .flatten()
        .filter(|e| e.file_name() == "chrome-headless-shell" && e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();
    shells.sort();
    shells.pop()
}

/// Print an HTML file to PDF.
pub fn pdf(html: &Path, out: &Path) -> Result<()> {
    let Some(b) = browser() else {
        bail!(
            "no Chromium-family browser found to print the PDF; install Chrome or set PARSENTRY_CHROME (the HTML report prints from any browser)"
        );
    };
    let html = html.canonicalize()?;
    let out_abs = std::env::current_dir()?.join(out);
    let profile = tempfile_dir()?;
    let st = Command::new(&b)
        .args([
            "--headless",
            "--disable-gpu",
            "--no-pdf-header-footer",
            "--no-first-run",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--print-to-pdf={}", out_abs.display()))
        .arg(format!("file://{}", html.display()))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .with_context(|| format!("running {}", b.display()))?;
    let _ = std::fs::remove_dir_all(&profile);
    if !st.success() || !out_abs.exists() {
        bail!("{} could not print the PDF", b.display());
    }
    Ok(())
}

fn tempfile_dir() -> Result<PathBuf> {
    let d = std::env::temp_dir().join(format!("parsentry-pdf-{}", std::process::id()));
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_html_is_escaped_but_details_survive() {
        let h = md_to_html(
            "x <script>alert(1)</script>\n\n<details><summary>Counterexample</summary>\n\n```\ns\n```\n\n</details>\n",
        );
        assert!(!h.contains("<script>"));
        assert!(h.contains("&lt;script&gt;"));
        assert!(h.contains("<details open>"));
        assert!(h.contains("<summary>Counterexample</summary>"));
    }
}
