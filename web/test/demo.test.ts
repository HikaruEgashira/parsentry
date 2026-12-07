// The static demo serves pre-rendered API responses. A screen that reads an
// endpoint the demo build does not write shows an error on Pages, so every
// endpoint the screen reads must be written by scripts/build-demo.ts.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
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
