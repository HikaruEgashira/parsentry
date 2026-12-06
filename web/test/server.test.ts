// Integration tests: the web screen over the real Rust worker, with a
// stand-in harness. Build the worker first: `cargo build`.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer } from "../src/server";

const root = resolve(import.meta.dir, "../..");
const bin = process.env.PARSENTRY_BIN ?? join(root, "target/debug/parsentry");
const home = mkdtempSync(join(tmpdir(), "parsentry-web-"));
// The spawned worker inherits these: the stand-in harness and its fixture.
process.env.FIXTURE_MODEL = join(root, "tests/fixtures/release-pipeline-model");
process.env.PARSENTRY_AGENT = join(root, "tests/fixtures/fake-agent.sh");

let srv: ReturnType<typeof createServer>;
let base: string;
const H = { "x-parsentry": "1" };

beforeAll(() => {
  if (!existsSync(bin)) throw new Error(`worker binary not found at ${bin}; run cargo build`);
  srv = createServer({ host: "127.0.0.1", port: 0, home, bin });
  base = srv.server.url.href.replace(/\/$/, "");
});

afterAll(() => {
  srv.server.stop(true);
  srv.close();
  rmSync(home, { recursive: true, force: true });
});

async function waitDone(id: string) {
  for (let i = 0; i < 300; i++) {
    const r = await fetch(`${base}/api/scans/${encodeURIComponent(id)}`);
    if (r.ok) {
      const d = await r.json();
      if (!["running"].includes(d.scan.status)) return d;
    }
    await Bun.sleep(100);
  }
  throw new Error("scan did not finish");
}

test("serves the screen", async () => {
  for (const p of ["/", "/records", "/harness"]) {
    const r = await fetch(`${base}${p}`);
    expect(r.status).toBe(200);
    expect(await r.text()).toContain("parsentry");
  }
});

test("a scan runs with the local harness and is rendered from the shared store", async () => {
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
  expect(d.tasks.every((t: any) => t.state === "done")).toBe(true);
  expect(d.runs.length).toBe(4) // model, conformance, translation;
  expect(d.runs[0]).toMatchObject({ status: "ok", model: "fake-model", input_tokens: 100 });

  const spec = await fetch(`${base}/api/scans/${id}/files/model/spec/Pipeline.tla`);
  expect(await spec.text()).toContain("MODULE Pipeline");
  expect((await fetch(`${base}/api/scans/${id}/files/inputs.json`)).status).toBe(404);
  expect((await fetch(`${base}/api/scans/${id}/files/..%2F..%2Fparsentry.db`)).status).toBe(404);

  // SSE replays the activity with ids, and resumes after Last-Event-ID.
  const read = async (headers: Record<string, string> = {}) => {
    const ev = await fetch(`${base}/api/scans/${id}/stream`, { headers });
    const reader = ev.body!.pipeThrough(new TextDecoderStream()).getReader();
    let text = "";
    while (!text.includes("event: ready")) text += (await reader.read()).value ?? "";
    await reader.cancel();
    return text;
  };
  const all = await read();
  expect(all).toContain('"kind":"tool_use"');
  expect(all).toContain('"kind":"complete"');
  const ids = [...all.matchAll(/^id: (\d+)$/gm)].map((m) => Number(m[1]));
  const tail = await read({ "last-event-id": String(ids.at(-2)) });
  expect([...tail.matchAll(/^id: (\d+)$/gm)].map((m) => Number(m[1]))).toEqual([ids.at(-1)!]);

  const runs = await (await fetch(`${base}/api/runs`)).json();
  expect(runs.length).toBeGreaterThanOrEqual(3);
  const hs = await (await fetch(`${base}/api/harness`)).json();
  expect(hs.usage[0]).toMatchObject({ profile: "agent", model: "fake-model" });
  const sum = await (await fetch(`${base}/api/summary`)).json();
  expect(sum.runs.n).toBeGreaterThanOrEqual(3);
});

test("uploaded files are scanned", async () => {
  const fd = new FormData();
  for (const rel of ["docs/controls.md", "docs/design.md", "ci/deploy.yml"]) {
    fd.append("files", Bun.file(join(root, "examples/release-pipeline", rel)), `release-pipeline/${rel}`);
  }
  const r = await fetch(`${base}/api/scans`, { method: "POST", headers: H, body: fd });
  expect(r.status).toBe(202);
  const d = await waitDone((await r.json()).id);
  expect(d.scan.status).toBe("complete");
  const corpus = await (await fetch(`${base}/api/scans/${d.scan.id}/files/corpus.json`)).json();
  expect(corpus.map((a: any) => a.kind).sort()).toEqual(["controls", "pipeline", "specification"]);
});

test("rejects option-like inputs, CSRF and DNS rebinding", async () => {
  const post = (body: unknown, headers: Record<string, string> = { ...H, "content-type": "application/json" }) =>
    fetch(`${base}/api/scans`, { method: "POST", headers, body: JSON.stringify(body) });
  expect((await post({ inputs: ["--upload-pack=touch /tmp/x"] })).status).toBe(400);
  expect((await post({ inputs: [] })).status).toBe(400);
  expect((await post({ inputs: ["a/b"] }, { "content-type": "application/json" })).status).toBe(403);
  expect((await post({ inputs: ["a/b"] }, { ...H, "content-type": "text/plain" })).status).toBe(415);
  expect((await fetch(`${base}/api/scans`, { headers: { host: "evil.example" } })).status).toBe(403);
});

test("refuses a non-loopback bind", () => {
  expect(() => createServer({ host: "0.0.0.0", port: 0, home, bin })).toThrow(/local screen/);
});

test("triage marks a false positive and the report is regenerated", async () => {
  const scans = await (await fetch(`${base}/api/scans`)).json();
  const id = scans.find((s: any) => s.status === "complete").id;
  const d = await (await fetch(`${base}/api/scans/${id}`)).json();
  const f = d.findings.find((x: any) => x.rule === "impl/nonconformance");
  const r = await fetch(`${base}/api/scans/${id}/feedback`, {
    method: "POST",
    headers: { ...H, "content-type": "application/json" },
    body: JSON.stringify({ finding: f.id, rule: f.rule, title: f.title, verdict: "false_positive", note: "deploy job is gated elsewhere" }),
  });
  expect(r.status).toBe(200);
  for (let i = 0; i < 100; i++) {
    const md = await (await fetch(`${base}/api/scans/${id}/files/report.md`)).text();
    if (md.includes("[false positive]")) return;
    await Bun.sleep(100);
  }
  throw new Error("report not regenerated");
});

test("discovery drafts can be started", async () => {
  const repos = mkdtempSync(join(tmpdir(), "parsentry-repos-"));
  const repo = join(repos, "github.com/acme/pipeline");
  Bun.spawnSync(["mkdir", "-p", repo]);
  Bun.spawnSync(["cp", "-R", join(root, "examples/release-pipeline/."), repo]);
  Bun.spawnSync(["git", "init", "-q", repo]);
  Bun.spawnSync(["git", "-C", repo, "add", "."]);
  Bun.spawnSync(["git", "-C", repo, "-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "init"]);
  const p = Bun.spawnSync([bin, "discover", "--no-github", "--root", repos, "--min-score", "1"], { env: { ...process.env, PARSENTRY_HOME: home } });
  expect(p.exitCode).toBe(0);
  const drafts = await (await fetch(`${base}/api/drafts`)).json();
  const draft = drafts.find((x: any) => x.title.includes("acme/pipeline"));
  expect(draft.status).toBe("draft");
  expect(Object.keys(draft.signals)).toContain("controls");
  // Edited before starting: the inputs sent replace the draft's.
  const bad = await fetch(`${base}/api/drafts/${draft.id}/start`, { method: "POST", headers: { ...H, "content-type": "application/json" }, body: JSON.stringify({ inputs: "x" }) });
  expect(bad.status).toBe(400);
  const edited = [...draft.inputs, "framework:SOC2"];
  const r = await fetch(`${base}/api/drafts/${draft.id}/start`, { method: "POST", headers: { ...H, "content-type": "application/json" }, body: JSON.stringify({ inputs: edited }) });
  expect(r.status).toBe(202);
  const sd = await waitDone((await r.json()).id);
  expect(sd.scan.status).toBe("complete");
  expect(sd.scan.inputs).toContain("framework:SOC2");
  const after = await (await fetch(`${base}/api/drafts`)).json();
  const saved = after.find((x: any) => x.id === draft.id);
  expect(saved.status).toBe("started");
  expect(saved.inputs).toEqual(edited);
  rmSync(repos, { recursive: true, force: true });
});
