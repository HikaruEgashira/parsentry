// Build the read-only demo: render the local screen over a PARSENTRY_HOME and
// write every API response the screen reads as static files.
//
//   PARSENTRY_HOME=/path/to/demo-home bun scripts/build-demo.ts ../docs/demo
//
// Absolute paths of this machine are rewritten to "~" so the snapshot does not
// leak the builder's home directory.
import { mkdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
process.env.NODE_ENV = "production"; // hashed, minified chunks rather than the dev bundle
import { configFromEnv, createServer } from "../src/server";

// Write next to the target and swap at the end, so a failed build leaves the old demo intact.
const dest = resolve(process.argv[2] ?? "dist/demo");
const out = `${dest}.building`;
const cfg = configFromEnv();
const srv = createServer({ ...cfg, port: 0 });
const base = srv.server.url.href.replace(/\/$/, "");
const home = homedir();
// Agent scratch directories embed the builder's user and project path; fold them too.
const scrub = (s: string) =>
  s
    .split(cfg.home)
    .join("$PARSENTRY_HOME")
    .split(home)
    .join("~")
    .replace(/\/private\/tmp\/claude-\d+\/[^/"\\\s]+/g, "$TMPDIR")
    .replace(/-Users-[A-Za-z0-9_.]+-/g, "-~-");

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const write = (rel: string, body: string | Uint8Array) => {
  const p = join(out, rel);
  mkdirSync(dirname(p), { recursive: true });
  writeFileSync(p, typeof body === "string" ? scrub(body) : body);
};
const get = async (path: string) => {
  const r = await fetch(base + path);
  if (!r.ok) throw new Error(`${path}: ${r.status}`);
  return r;
};
const json = async (path: string, file: string) => {
  const text = await (await get(path)).text();
  write(file, text);
  return JSON.parse(text);
};

// The screen: HTML with relative asset paths and the static flag.
let html = await (await get("/")).text();
for (const m of html.matchAll(/(?:src|href)="\/([^"]+)"/g)) {
  write(m[1], new Uint8Array(await (await get(`/${m[1]}`)).arrayBuffer()));
}
html = html.replace(/(src|href)="\/([^"]+)"/g, '$1="./$2"').replace("<head>", "<head>\n<script>window.PARSENTRY_STATIC = true;</script>");
write("index.html", html);

const scans = await json("/api/scans", "data/scans.json");
for (const p of ["summary", "drafts", "graph", "scopes", "harness", "frameworks", "runs", "runs/summary", "runs/usage"]) await json(`/api/${p}`, `data/${p}.json`);
await json("/api/sandbox?limit=5000", "data/sandbox.json");
await json("/api/runs?limit=500", "data/runs.json");
const FILES = ["report.md", "assets.json", "frameworks.json", "findings.json", "findings.sarif.json", "evaluation.json", "evaluation-log.yaml", "corpus.json"];
for (const s of scans) {
  const id = encodeURIComponent(s.id);
  const d = await json(`/api/scans/${id}`, `data/scans/${s.id}.json`);
  const activity = await json(`/api/scans/${id}/activity`, `data/scans/${s.id}/activity.json`);
  for (const a of activity) await json(`/api/activity/${a.seq}`, `data/activity/${a.seq}.json`);
  const spec = new Set<string>();
  for (const sp of d.model?.specs ?? []) {
    spec.add(sp.module);
    for (const m of sp.models ?? []) spec.add(m.config);
  }
  for (const f of [...FILES, ...[...spec].map((x) => `model/${x}`)]) {
    const r = await fetch(`${base}/api/scans/${id}/files/${f}`);
    if (r.ok) write(`data/scans/${s.id}/files/${f}`, await r.text());
  }
  // The audit report, as written by `parsentry report`; the PDF is binary and kept byte for byte.
  for (const l of ["en", "ja"]) for (const ext of ["html", "pdf"]) {
    const f = `audit-report.${l}.${ext}`;
    const r = await fetch(`${base}/api/scans/${id}/files/${f}`);
    if (r.ok) write(`data/scans/${s.id}/files/${f}`, ext === "pdf" ? new Uint8Array(await r.arrayBuffer()) : await r.text());
  }
}
srv.server.stop(true);
srv.close();
rmSync(dest, { recursive: true, force: true });
renameSync(out, dest);
console.log(`demo: ${scans.length} scans → ${dest}`);
