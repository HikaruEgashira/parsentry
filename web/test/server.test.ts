// Integration tests: the web screen over the real Rust worker, with a
// stand-in harness. Build the worker first: `cargo build`.
import { afterAll, beforeAll, expect, test } from "bun:test";
import { existsSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createServer, crossScan } from "../src/server";

const root = resolve(import.meta.dir, "../..");
const bin = process.env.PARSENTRY_BIN ?? join(root, "target/debug/parsentry");
const home = mkdtempSync(join(tmpdir(), "parsentry-web-"));
// The spawned worker inherits these: the stand-in harness and its fixture.
process.env.FIXTURE_MODEL = join(root, "tests/fixtures/release-pipeline-model");
process.env.PARSENTRY_PASS_ENV = "FIXTURE,FIXTURE_MODEL,GUARD_PROBE,GUARD_PORT,HONEY_PROBE";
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
  for (const p of ["/", "/findings", "/records", "/sandbox", "/harness"]) {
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
  expect(d.runs.length).toBe(7); // model, conformance, audit, flows, attack, translation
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
  const p1 = await (await fetch(`${base}/api/runs?limit=1`)).json();
  const p2 = await (await fetch(`${base}/api/runs?limit=1&before=${p1[0].id}`)).json();
  expect([p1.length, p2.length, p2[0].id < p1[0].id]).toEqual([1, 1, true]);
  const rs = await (await fetch(`${base}/api/runs/summary?by=phase`)).json();
  expect(rs.total.n).toBe(runs.length);
  expect(rs.groups.reduce((n: number, g: any) => n + g.n, 0)).toBe(runs.length);
  const g = rs.groups[0];
  expect((await (await fetch(`${base}/api/runs?by=phase&group=${g.key}`)).json()).length).toBe(g.n);
  const hs = await (await fetch(`${base}/api/harness`)).json();
  expect(hs.usage[0]).toMatchObject({ profile: "agent", model: "fake-model" });
  const sum = await (await fetch(`${base}/api/summary`)).json();
  expect(sum.runs.n).toBeGreaterThanOrEqual(3);

  // Across scans: the scan's findings are listed by fingerprint with the scan they came from.
  const x = await (await fetch(`${base}/api/findings`)).json();
  const hit = x.findings.find((f: any) => f.id === v.id);
  expect(hit.scans).toContain(id);
  expect(hit.status).toBe("open");
  expect(x.requirements.some((r: any) => r.scan === id && r.history.length >= 1)).toBe(true);
});

test("findings across scans merge by fingerprint and keep each requirement's history", () => {
  const s = (id: string, target: string, at: string, f: string[], result: string, verdicts: Record<string, string> = {}) => ({
    id, target, at, verdicts,
    findings: f.map((i) => ({ id: i, rule: "spec/property-violated", level: "error" })),
    evaluation: [{ requirement: "R1", text: "t", result }],
  });
  const x = crossScan([s("b", "x", "2", ["f1"], "Passed", { f1: "confirmed" }), s("a", "x", "1", ["f1", "f2"], "Failed"), s("c", "y", "3", ["f2"], "Failed")]);
  expect(x.findings.map((f) => [f.id, f.scans, f.status, f.verdict])).toEqual([
    ["f1", ["a", "b"], "open", "confirmed"],
    ["f2", ["a", "c"], "open", null],
  ]);
  expect(x.requirements[0]).toMatchObject({ target: "x", result: "Passed", history: [{ result: "Failed" }, { result: "Passed" }] });
  expect(crossScan([s("a", "x", "1", ["f1"], "Failed"), s("b", "x", "2", [], "Passed")]).findings[0].status).toBe("resolved");
});

test("the sandbox page streams every scan's guard rows with bytes", async () => {
  // A destination the scan allows (egress: in harness.yaml), and a fake agent that probes the sandbox.
  const allowed = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("allowed") });
  const outside = mkdtempSync(join(tmpdir(), "parsentry-outside-"));
  const input = mkdtempSync(join(tmpdir(), "parsentry-guard-"));
  Bun.spawnSync(["cp", "-R", join(root, "examples/release-pipeline/."), input]);
  await Bun.write(join(home, "harness.yaml"), `egress:\n  - 127.0.0.1:${allowed.port}\n`);
  process.env.GUARD_PROBE = outside;
  process.env.GUARD_PORT = String(allowed.port);
  try {
    const r = await fetch(`${base}/api/scans`, {
      method: "POST",
      headers: { ...H, "content-type": "application/json" },
      body: JSON.stringify({ inputs: [input] }),
    });
    const { id } = await r.json();
    const d = await waitDone(id);
    expect(d.scan.status).toBe("complete");
    const rows = (await (await fetch(`${base}/api/sandbox`)).json()) as any[];
    const mine = rows.filter((g) => g.scan === id);
    expect(mine.every((g) => g.task === "model")).toBe(true);
    expect(mine.find((g) => g.target === "example.com:443")).toMatchObject({ guard: "net", decision: "deny", bytes_up: null, bytes_down: null });
    const ok = mine.find((g) => g.target === `127.0.0.1:${allowed.port}`);
    expect(ok).toMatchObject({ guard: "net", decision: "allow" });
    expect(ok.bytes_up).toBeGreaterThan(0);
    expect(ok.bytes_down).toBeGreaterThan(0);
    expect(mine.some((g) => g.guard === "fs" && g.decision === "deny" && g.op === "write" && g.target.endsWith("escape.txt"))).toBe(true);
    // Newest first.
    expect(rows.map((g) => g.seq)).toEqual([...rows.map((g) => g.seq)].sort((a, b) => b - a));
    // The stream replays from ?since and tails.
    const ev = await fetch(`${base}/api/sandbox/stream?since=${Math.min(...mine.map((g) => g.seq)) - 1}`);
    const reader = ev.body!.pipeThrough(new TextDecoderStream()).getReader();
    let text = "";
    while (!text.includes("event: ready")) text += (await reader.read()).value ?? "";
    await reader.cancel();
    expect(text).toContain('"target":"example.com:443"');
    // The session transcript has them too.
    const act = (await (await fetch(`${base}/api/scans/${id}/activity`)).json()) as any[];
    expect(act.some((a) => a.kind === "guard" && a.summary === "deny example.com:443")).toBe(true);
  } finally {
    delete process.env.GUARD_PROBE;
    delete process.env.GUARD_PORT;
    rmSync(join(home, "harness.yaml"), { force: true });
    rmSync(outside, { recursive: true, force: true });
    allowed.stop(true);
  }
});

test("active targets are opt-in: the start request's selection is stored with the scan", async () => {
  const post = (body: unknown) => fetch(`${base}/api/scans`, { method: "POST", headers: { ...H, "content-type": "application/json" }, body: JSON.stringify(body) });
  const inputs = [join(root, "examples/release-pipeline")];
  expect((await post({ inputs, active: [{ target: "status.example.com", level: "write" }] })).status).toBe(400);
  expect((await post({ inputs, active: [{ target: "-x.example.com", level: "read" }] })).status).toBe(400);
  expect((await post({ inputs: [...inputs, "active:read:status.example.com"] })).status).toBe(400);
  const r = await post({ inputs, active: [{ target: "status.example.com", level: "read" }, { target: "*.api.example.org", level: "probe-unauth" }] });
  expect(r.status).toBe(202);
  const { id } = await r.json();
  const d = await waitDone(id);
  expect(d.scan.inputs).toContain("active:read:status.example.com");
  expect(d.scan.inputs).toContain("active:probe-unauth:*.api.example.org");
  const sel = await Bun.file(join(d.scan.workdir, "active.json")).json();
  expect(sel.targets).toEqual([
    { target: "status.example.com", level: "read" },
    { target: "*.api.example.org", level: "probe-unauth" },
  ]);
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

test("scopes come from scopes.yaml, are shown read-only, and become candidates; url: inputs are fetched once", async () => {
  // A network target on loopback: one GET of the given URL, nothing else.
  let hits = 0;
  const api = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(req) {
      hits++;
      if (new URL(req.url).pathname !== "/openapi.json") return new Response("no", { status: 404 });
      return Response.json({ openapi: "3.1.0", info: { title: "Pay", version: "1" }, paths: { "/charge": { post: {} } } });
    },
  });
  const url = `http://127.0.0.1:${api.port}/openapi.json`;
  const dir = mkdtempSync(join(tmpdir(), "parsentry-scope-"));
  Bun.spawnSync(["cp", "-R", join(root, "examples/release-pipeline/."), dir]);
  const yaml = join(home, "scopes.yaml");

  // The screen cannot change scopes: there is no route for it.
  for (const method of ["POST", "PUT", "DELETE"]) {
    const r = await fetch(`${base}/api/scopes`, { method, headers: { ...H, "content-type": "application/json" }, body: JSON.stringify({ value: dir }) });
    expect(r.status).not.toBe(201);
    expect(r.status).not.toBe(200);
  }

  // Without a file, the defaults are in force and shown with the template.
  const none = await (await fetch(`${base}/api/scopes`)).json();
  expect(none.configured).toBe(false);
  expect(none.scopes.map((s: any) => s.kind)).toContain("org");
  expect(none.text).toContain("interval:");

  // An invalid file is reported, not half-read.
  await Bun.write(yaml, "scopes:\n  - nope: x\n");
  expect((await (await fetch(`${base}/api/scopes`)).json()).error).toContain("unknown kind nope");

  await Bun.write(yaml, `interval: 1h\nscopes:\n  - path: ${dir}\n  - url: ${url}\n`);
  const listed = await (await fetch(`${base}/api/scopes`)).json();
  expect(listed.configured).toBe(true);
  expect(listed.scopes.map((s: any) => [s.kind, s.last_discovered])).toEqual([["path", null], ["url", null]]);

  // What the launchd job runs: new scopes are due.
  const due = Bun.spawn([bin, "discover", "--due", "--no-github"], { env: { ...process.env, PARSENTRY_HOME: home }, stderr: "pipe", stdout: "pipe" });
  expect(await due.exited).toBe(0);
  const ids = listed.scopes.map((s: any) => s.id);
  const drafts = (await (await fetch(`${base}/api/drafts`)).json()).filter((d: any) => ids.includes(d.scope));
  const net = drafts.find((d: any) => d.source === "network");
  expect(net.inputs).toEqual([`url:${url}`]);
  expect(Object.keys(net.signals)).toContain("interface");
  expect(hits).toBe(1);
  expect(drafts.find((d: any) => d.source === "local").inputs).toEqual([realpathSync(dir)]);
  const after = await (await fetch(`${base}/api/scopes`)).json();
  expect(after.scopes.every((s: any) => s.last_discovered)).toBe(true);
  expect(after.scopes.find((s: any) => s.kind === "url").candidates).toBe(1);
  // Nothing is due until the interval passes.
  const again = Bun.spawn([bin, "discover", "--due", "--no-github"], { env: { ...process.env, PARSENTRY_HOME: home }, stderr: "pipe" });
  expect(await again.exited).toBe(0);
  expect(await new Response(again.stderr).text()).toContain("nothing due");
  expect(hits).toBe(1);

  // The scan input fetches the document as an artifact. (Async: the stand-in API answers from this process.)
  const ingest = Bun.spawn([bin, "ingest", `url:${url}`], { env: { ...process.env, PARSENTRY_HOME: home }, stdout: "pipe" });
  expect(await new Response(ingest.stdout).text()).toMatch(/interface\s+openapi\s+.*openapi\.json/);
  expect(hits).toBe(2);

  // A scope edited out of the file takes its open candidates with it.
  await Bun.write(yaml, `scopes:\n  - path: ${dir}\n`);
  await fetch(`${base}/api/scopes`);
  expect((await (await fetch(`${base}/api/drafts`)).json()).some((d: any) => d.id === net.id)).toBe(false);

  // Search keeps nothing; option-like searches are refused.
  const bad = await fetch(`${base}/api/search`, { method: "POST", headers: { ...H, "content-type": "application/json" }, body: JSON.stringify({ q: "--root=/" }) });
  expect(bad.status).toBe(400);
  expect((await fetch(`${base}/api/search`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ q: "x" }) })).status).toBe(403);

  rmSync(yaml);
  api.stop(true);
  rmSync(dir, { recursive: true, force: true });
}, 60_000);

test("editors: completion from local knowledge and the Monaco bundle from npm", async () => {
  const c = await (await fetch(`${base}/api/complete`)).json();
  expect(c.items.some((i: any) => i.label === "framework:SOC2" && i.kind === "framework")).toBe(true);
  const js = await fetch(`${base}/monaco/editor.js`);
  expect(js.status).toBe(200);
  expect(js.headers.get("content-type")).toContain("javascript");
  expect((await js.text()).length).toBeGreaterThan(100_000);
  expect((await fetch(`${base}/monaco/editor.worker.js`)).status).toBe(200);
  const css = await (await fetch(`${base}/monaco/editor.css`)).text();
  const font = css.match(/url\((\/monaco\/[^)]+\.ttf)\)/)![1];
  expect((await fetch(`${base}${font}`)).status).toBe(200);
  // The screen's own bundle does not carry Monaco.
  const html = await (await fetch(`${base}/`)).text();
  const main = html.match(/src="(\/[^"]+\.js)"/)![1];
  expect((await (await fetch(`${base}${main}`)).text()).length).toBeLessThan(1_000_000);
}, 60_000);

test("the discovery graph carries entities, relations and groups added from the CLI", async () => {
  const run = (args: string[]) => {
    const p = Bun.spawnSync([bin, "discover", ...args], { env: { ...process.env, PARSENTRY_HOME: home } });
    expect(p.exitCode).toBe(0);
    return p.stdout.toString().trim();
  };
  const acct = run(["add", "--type", "cloud-account", "--name", "000000000000", "--source", "aws", "--tag", "prod"]);
  const svc = run(["add", "--type", "service", "--name", "example-api", "--source", "aws", "--input", "url:https://example.com/"]);
  run(["link", svc, "deploys-to", acct, "--evidence", "service definition"]);
  run(["tag", svc, "prod"]);
  const r = await fetch(`${base}/api/graph`);
  expect(r.status).toBe(200);
  const g = await r.json();
  expect(g.nodes.map((n: { id: string }) => n.id)).toEqual(expect.arrayContaining([acct, svc]));
  expect(g.edges).toContainEqual(expect.objectContaining({ src: svc, rel: "deploys-to", dst: acct, evidence: "service definition" }));
  const tag = g.groups.find((x: { id: string }) => x.id === "tag:prod");
  expect(tag.inputs).toEqual(["url:https://example.com/"]);
  expect((await fetch(`${base}/discovery?view=graph`)).status).toBe(200);
});
