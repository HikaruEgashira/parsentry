// Integration tests: the real Rust worker with a stand-in agent.
// Build the worker first: `cargo build` (PARSENTRY_BIN overrides the path).
import { afterAll, beforeAll, expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer } from "../src/server";

const root = resolve(import.meta.dir, "../..");
const bin = process.env.PARSENTRY_BIN ?? join(root, "target/debug/parsentry");
const data = mkdtempSync(join(tmpdir(), "parsentry-web-"));
process.env.FIXTURE_MODEL = join(root, "tests/fixtures/release-pipeline-model");

let srv: ReturnType<typeof createServer>;
let base: string;
const H = { "x-parsentry": "1" };

beforeAll(() => {
  if (!existsSync(bin)) throw new Error(`worker binary not found at ${bin}; run cargo build`);
  srv = createServer({
    host: "127.0.0.1",
    port: 0,
    token: null,
    dataDir: data,
    bin,
    agent: join(root, "tests/fixtures/fake-agent.sh"),
    maxConcurrent: 2,
    inputRoots: [join(root, "examples")],
    maxUploadBytes: 1024 * 1024,
  });
  base = srv.server.url.href.replace(/\/$/, "");
});

afterAll(async () => {
  await srv.runner.shutdown();
  srv.server.stop(true);
  rmSync(data, { recursive: true, force: true });
});

async function waitDone(id: string) {
  for (let i = 0; i < 300; i++) {
    const d = await (await fetch(`${base}/api/scans/${id}`)).json();
    if (!["queued", "running"].includes(d.scan.status)) return d;
    await Bun.sleep(100);
  }
  throw new Error("scan did not finish");
}

test("serves the UI", async () => {
  const r = await fetch(`${base}/`);
  expect(r.status).toBe(200);
  expect(await r.text()).toContain("parsentry");
});

test("scan of an allowed path runs to a Failed evaluation with a counterexample", async () => {
  const r = await fetch(`${base}/api/scans`, {
    method: "POST",
    headers: { ...H, "content-type": "application/json" },
    body: JSON.stringify({ inputs: [join(root, "examples/release-pipeline")] }),
  });
  expect(r.status).toBe(202);
  const { id } = await r.json();
  const d = await waitDone(id);
  expect([d.scan.status, d.scan.message]).toEqual(["complete", null]);
  expect(d.scan.result).toBe("Failed");
  const v = d.findings.find((f: any) => f.rule === "spec/property-violated");
  expect(v.spec.property).toBe("DeployRequiresPassingChecks");
  expect(v.trace.length).toBeGreaterThan(2);

  const md = await fetch(`${base}/api/scans/${id}/files/report.md`);
  expect(await md.text()).toContain("DeployRequiresPassingChecks");
  const spec = await fetch(`${base}/api/scans/${id}/files/model/spec/Pipeline.tla`);
  expect(await spec.text()).toContain("MODULE Pipeline");
  // Only allow-listed outputs are served.
  expect((await fetch(`${base}/api/scans/${id}/files/inputs.json`)).status).toBe(404);
  expect((await fetch(`${base}/api/scans/${id}/files/..%2F..%2Fparsentry.db`)).status).toBe(404);

  // Events replay over SSE after completion.
  const ev = await fetch(`${base}/api/scans/${id}/events`);
  const reader = ev.body!.pipeThrough(new TextDecoderStream()).getReader();
  let text = "";
  while (!text.includes("event: ready")) text += (await reader.read()).value ?? "";
  await reader.cancel();
  expect(text).toContain('"type":"complete"');
});

test("uploaded files are scanned", async () => {
  const fd = new FormData();
  for (const rel of ["docs/controls.md", "docs/design.md", "ci/deploy.yml"]) {
    fd.append("files", Bun.file(join(root, "examples/release-pipeline", rel)), `release-pipeline/${rel}`);
  }
  const r = await fetch(`${base}/api/scans`, { method: "POST", headers: H, body: fd });
  expect(r.status).toBe(202);
  const d = await waitDone((await r.json()).id);
  expect([d.scan.status, d.scan.message]).toEqual(["complete", null]);
  const corpus = await (await fetch(`${base}/api/scans/${d.scan.id}/files/corpus.json`)).json();
  expect(corpus.map((a: any) => a.kind).sort()).toEqual(["controls", "pipeline", "specification"].sort());
});

test("rejects paths outside the input roots, bad inputs, and CSRF", async () => {
  const post = (body: unknown, headers: Record<string, string> = { ...H, "content-type": "application/json" }) =>
    fetch(`${base}/api/scans`, { method: "POST", headers, body: JSON.stringify(body) });
  expect((await post({ inputs: ["/etc"] })).status).toBe(400);
  expect((await post({ inputs: ["file:///etc/passwd"] })).status).toBe(400);
  expect((await post({ inputs: ["--upload-pack=touch /tmp/x"] })).status).toBe(400);
  expect((await post({ inputs: [] })).status).toBe(400);
  // No custom header: a cross-site form post.
  expect((await post({ inputs: ["a/b"] }, { "content-type": "application/json" })).status).toBe(401);
  // DNS rebinding: non-loopback Host without a token.
  const r = await fetch(`${base}/api/scans`, { headers: { host: "evil.example" } });
  expect(r.status).toBe(401);
});

test("refuses a public bind without a token", () => {
  expect(() =>
    createServer({
      host: "0.0.0.0",
      port: 0,
      token: null,
      dataDir: data,
      bin,
      agent: null,
      maxConcurrent: 1,
      inputRoots: [],
      maxUploadBytes: 1,
    }),
  ).toThrow(/PARSENTRY_API_TOKEN/);
});
