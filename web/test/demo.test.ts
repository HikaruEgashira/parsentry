// The static demo serves pre-rendered API responses. A screen that reads an
// endpoint the demo build does not write shows an error on Pages, so every
// endpoint the screen reads must be written by scripts/build-demo.ts.
import { expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const read = (p: string) => readFileSync(join(import.meta.dir, "..", p), "utf8");

test("the demo build writes every endpoint the screen reads", () => {
  const app = read("src/public/app.ts");
  const build = read("scripts/build-demo.ts");
  const reads = new Set<string>();
  // Plain GETs of a fixed path; per-scan paths are written by the scan loop.
  for (const m of app.matchAll(/api<[^>]*>\(\s*["`]\/api\/([a-z/]+)["`?]\s*(,\s*\{\s*method)?/g)) {
    if (m[2] || m[1].startsWith("scans/") || m[1].startsWith("activity/")) continue;
    if (m[1] === "bandwidth") continue; // the static screen never asks for it
    reads.add(m[1]);
  }
  expect(reads.size).toBeGreaterThan(5);
  for (const p of reads) expect(build, `/api/${p}`).toMatch(new RegExp(`["/]${p}["?]`));
});

test("the static demo never replaces the path it is served under", () => {
  // Pages serves the demo at /parsentry/demo/: a path-replacing URL update would make the
  // relative data/ fetches resolve against the site root. Filters go through replaceQuery.
  const app = read("src/public/app.ts");
  expect(app.match(/history\.(replace|push)State\(/g)?.length).toBe(2); // navigate() and replaceQuery()
  expect(app).toMatch(/STATIC \? `\$\{location\.pathname\}\$\{location\.search\}#/);
});

test("the demo shows the screen the local server serves", () => {
  // docs/demo carries the same prebuilt screen as web/dist: after a screen change, run
  // `bun scripts/build-demo.ts --screen-only ../docs/demo` (no scans needed).
  const b = Bun.spawnSync([process.execPath, join(import.meta.dir, "../scripts/build.ts")], { stderr: "inherit" });
  expect(b.exitCode).toBe(0);
  const dist = join(import.meta.dir, "../dist/screen");
  const demo = join(import.meta.dir, "../../docs/demo");
  for (const n of readdirSync(dist).filter((n) => n !== "index.html")) {
    expect(existsSync(join(demo, n)), `docs/demo/${n} is stale: rebuild with --screen-only`).toBe(true);
  }
});
