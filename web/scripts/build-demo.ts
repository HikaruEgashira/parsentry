// Build the read-only demo: render the local screen over a PARSENTRY_HOME and
// write every API response the screen reads as static files.
//
//   PARSENTRY_HOME=/path/to/demo-home bun scripts/build-demo.ts ../docs/demo
//   bun scripts/build-demo.ts --screen-only ../docs/demo   # keep data/, swap in the current screen
//
// The screen is the same prebuilt bundle the local server serves (scripts/build.ts), so
// the demo and the service show one build; test/demo.test.ts fails when they drift.
//
// Absolute paths of this machine are rewritten to "~" so the snapshot does not
// leak the builder's home directory.
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
process.env.NODE_ENV = "production"; // hashed, minified chunks rather than the dev bundle
import { DIST, fresh } from "./build";

const args = process.argv.slice(2);
const screenOnly = args.includes("--screen-only");
// Write next to the target and swap at the end, so a failed build leaves the old demo intact.
const dest = resolve(args.find((a) => !a.startsWith("--")) ?? "dist/demo");
const out = `${dest}.building`;

/** The prebuilt screen as a static page: relative asset paths and the static flag. */
function writeScreen(to: string) {
  if (!fresh()) {
    const b = Bun.spawnSync([process.execPath, join(import.meta.dir, "build.ts")], { stdout: "inherit", stderr: "inherit" });
    if (b.exitCode !== 0) throw new Error("building the screen failed");
  }
  const screen = join(DIST, "screen");
  for (const n of readdirSync(screen)) if (n !== "index.html") cpSync(join(screen, n), join(to, n));
  const html = readFileSync(join(screen, "index.html"), "utf8")
    .replace(/(src|href)="\/([^"]+)"/g, '$1="./$2"')
    .replace("<head>", "<head>\n<script>window.PARSENTRY_STATIC = true;</script>");
  writeFileSync(join(to, "index.html"), html);
}

function swap() {
  rmSync(dest, { recursive: true, force: true });
  renameSync(out, dest);
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
if (screenOnly) {
  if (!existsSync(join(dest, "data"))) throw new Error(`${dest}/data: no demo data to keep`);
  cpSync(join(dest, "data"), join(out, "data"), { recursive: true });
  writeScreen(out);
  swap();
  console.log(`demo: screen → ${dest}`);
  process.exit(0);
}

const { configFromEnv, createServer } = await import("../src/server");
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

writeScreen(out);

const scans = await json("/api/scans", "data/scans.json");
for (const p of ["summary", "findings", "drafts", "graph", "scopes", "harness", "frameworks", "runs", "discover/last"]) await json(`/api/${p}`, `data/${p}.json`);
await json("/api/sandbox?limit=5000", "data/sandbox.json");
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
swap();
console.log(`demo: ${scans.length} scans → ${dest}`);
