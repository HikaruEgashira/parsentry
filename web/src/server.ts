// parsentry web: the local screen for scans that run on this machine with
// this machine's agent harnesses. It reads the worker's SQLite database
// ($PARSENTRY_HOME/parsentry.db) — the single source of truth — and starts
// scans by spawning the worker. Loopback only.
import { Database } from "bun:sqlite";
import { spawn } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { readdir, readFile, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { isAbsolute, join, relative, sep } from "node:path";
import { monacoAsset } from "./monaco";
import { type Db, runsPage, runsSummary, runsUsage } from "./runs";
import index from "./public/index.html";

export interface Config {
  host: string;
  port: number;
  home: string;
  bin: string;
}

function defaultHome(env: NodeJS.ProcessEnv) {
  if (env.PARSENTRY_HOME) return env.PARSENTRY_HOME;
  // Matches the worker's dirs::data_dir().
  return process.platform === "darwin"
    ? join(homedir(), "Library/Application Support/parsentry")
    : join(env.XDG_DATA_HOME ?? join(homedir(), ".local/share"), "parsentry");
}

export function configFromEnv(env = process.env): Config {
  return {
    host: env.PARSENTRY_HOST ?? "127.0.0.1",
    port: Number(env.PARSENTRY_PORT ?? 8766),
    home: defaultHome(env),
    bin: env.PARSENTRY_BIN ?? "parsentry",
  };
}

const LOOPBACK = new Set(["127.0.0.1", "::1", "localhost"]);
/** Files under a scan's work directory the API may serve. */
const SERVABLE =
  /^(report(\.(en|ja))?\.md|audit-report\.(en|ja)\.(html|pdf)|assets\.json|inventory\.json|frameworks\.json|findings\.json|findings\.sarif\.json|evaluation\.json|evaluation-log\.yaml|check\.json|corpus\.json|model\/threat-model\.json|model\/spec\/[A-Za-z0-9_.-]+\.(tla|cfg))$/;

const json = (data: unknown, status = 200) =>
  Response.json(data, { status, headers: { "cache-control": "no-store" } });

function within(root: string, p: string) {
  const r = relative(root, p);
  return r === "" || (!r.startsWith("..") && !isAbsolute(r));
}

async function readJson(path: string): Promise<unknown> {
  try {
    return JSON.parse(await readFile(path, "utf8"));
  } catch {
    return null;
  }
}

function alive(pid: number | null) {
  if (!pid) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

type ScanRow = {
  id: string;
  workdir: string;
  inputs: string;
  created: string;
  updated: string;
  status: string;
  phase: string | null;
  result: string | null;
  requirements: number | null;
  findings: number | null;
  errors: number | null;
  message: string | null;
  pid: number | null;
  lang?: string;
};

export type ScanResults = { id: string; target: string; at: string; findings: any[]; evaluation: any[]; verdicts: Record<string, string> };

/** Results across scans, by the same rules as the worker's `results --all --json`
 * (worker/src/across.rs): one entry per finding fingerprint with the scans it appeared in,
 * `open` while the latest scan of one of its targets reports it, and each requirement's
 * result per target over time. */
export function crossScan(scans: ScanResults[]) {
  const order = [...scans].sort((a, b) => a.at.localeCompare(b.at) || a.id.localeCompare(b.id));
  const latest = new Map<string, string>();
  for (const s of order) latest.set(s.target, s.id);
  const live = new Set(latest.values());
  const findings = new Map<string, any>();
  const reqs = new Map<string, any>();
  for (const s of order) {
    for (const f of s.findings ?? []) {
      if (typeof f?.id !== "string") continue;
      const prev = findings.get(f.id) ?? { first_seen: s.at, scans: [], targets: [], verdict: null };
      findings.set(f.id, {
        ...f,
        first_seen: prev.first_seen,
        last_seen: s.at,
        scans: [...prev.scans, s.id],
        targets: prev.targets.includes(s.target) ? prev.targets : [...prev.targets, s.target],
        verdict: s.verdicts[f.id] ?? prev.verdict,
      });
    }
    for (const r of s.evaluation ?? []) {
      if (typeof r?.requirement !== "string") continue;
      const k = JSON.stringify([s.target, r.requirement]);
      const prev = reqs.get(k) ?? { target: s.target, requirement: r.requirement, history: [] };
      reqs.set(k, { ...prev, text: r.text, text_ja: r.text_ja, result: r.result, scan: s.id, history: [...prev.history, { scan: s.id, at: s.at, result: r.result }] });
    }
  }
  const byKey = <T>(m: Map<string, T>) => [...m.entries()].sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)).map(([, v]) => v);
  return {
    scans: order.map((s) => ({ id: s.id, target: s.target, at: s.at })),
    findings: byKey(findings).map((f) => ({ ...f, status: f.scans.some((id: string) => live.has(id)) ? "open" : "resolved" })),
    requirements: byKey(reqs),
  };
}

export function createServer(cfg: Config) {
  if (!LOOPBACK.has(cfg.host)) {
    throw new Error(`parsentry web is a local screen: refusing to listen on ${cfg.host}`);
  }
  mkdirSync(cfg.home, { recursive: true });
  const dbPath = join(cfg.home, "parsentry.db");
  let db: Database | null = null;
  // The worker creates the schema; until the first scan there is nothing to read.
  const conn = () => {
    if (!db && existsSync(dbPath)) {
      db = new Database(dbPath, { readwrite: true, strict: true });
      db.exec("PRAGMA busy_timeout = 5000");
    }
    return db;
  };
  // An older worker may not have created every table yet: treat a missing table as empty.
  const safe = <T>(f: () => T, empty: T): T => {
    try {
      return f();
    } catch (e) {
      if (String(e).includes("no such table")) return empty;
      throw e;
    }
  };
  const all = <T>(sql: string, params: Record<string, string | number | null> = {}): T[] =>
    safe(() => (conn()?.query(sql).all(params) as T[]) ?? [], []);
  const one = <T>(sql: string, params: Record<string, string | number | null> = {}): T | null =>
    safe(() => (conn()?.query(sql).get(params) as T | null) ?? null, null);
  const sqlDb: Db = { all, one };

  const scanView = (r: ScanRow) => {
    // A worker that died without recording its end shows as stopped, not running forever.
    const status = r.status === "running" && !alive(r.pid) ? "stopped" : r.status;
    return { ...r, inputs: JSON.parse(r.inputs), status };
  };

  const authorized = (req: Request) => {
    const host = (req.headers.get("host") ?? "").replace(/:\d+$/, "").replace(/^\[|\]$/g, "");
    if (!LOOPBACK.has(host)) return false; // DNS rebinding
    // Browsers cannot send a custom header cross-origin without a preflight we never grant.
    if (req.method !== "GET" && req.method !== "HEAD" && req.headers.get("x-parsentry") !== "1") return false;
    return true;
  };

  async function workdirFor(inputs: string[]): Promise<string> {
    const p = Bun.spawn([cfg.bin, "workdir", "--", ...inputs], {
      stdout: "pipe",
      stderr: "pipe",
      env: { ...process.env, PARSENTRY_HOME: cfg.home },
    });
    const out = (await new Response(p.stdout).text()).trim();
    if ((await p.exited) !== 0 || !out) throw new Error((await new Response(p.stderr).text()).trim() || "parsentry workdir failed");
    return out;
  }

  /** `active` from a start request: opt-in targets as `active:<level>:<target>` inputs.
   * The worker validates again and enforces them; this only refuses what is malformed. */
  function activeInputs(active: unknown): string[] | string {
    if (active === undefined || active === null) return [];
    if (!Array.isArray(active) || active.length > 200) return "active must be a list of {target, level}";
    const out: string[] = [];
    for (const a of active) {
      const target = typeof a?.target === "string" ? a.target.trim() : "";
      const level = a?.level;
      if (level !== "read" && level !== "probe-unauth") return `active level must be read or probe-unauth`;
      const host = /^(\*\.)?[a-z0-9-]+(\.[a-z0-9-]+)+(:\d{1,5})?$/i.test(target);
      const url = /^https?:\/\/[^\s/@]+(\/\S*)?$/i.test(target) && target.length < 2048;
      if (!target || target.startsWith("-") || !(host || url)) return `active target ${JSON.stringify(target)} is not a host, *.domain or http(s) URL`;
      out.push(`active:${level}:${target}`);
    }
    return out;
  }

  async function createScan(req: Request): Promise<Response> {
    let inputs: string[] = [];
    let lang: "en" | "ja" | null = null;
    const type = req.headers.get("content-type") ?? "";
    if (type.startsWith("multipart/form-data")) {
      const form = await req.formData();
      inputs = String(form.get("inputs") ?? "").split("\n").map((s) => s.trim()).filter(Boolean);
      lang = form.get("lang") === "ja" ? "ja" : form.get("lang") === "en" ? "en" : null;
      const files = form.getAll("files").filter((f): f is File => f instanceof File && f.size > 0);
      if (files.length) {
        const dir = join(cfg.home, "uploads", crypto.randomUUID());
        for (const f of files) {
          const rel = (f.name || "upload").split(/[\\/]+/).filter((p) => p && p !== "." && p !== "..").join(sep);
          const dest = join(dir, rel || "upload");
          if (!within(dir, dest)) return json({ error: `bad file name ${f.name}` }, 400);
          await Bun.write(dest, f, { createPath: true });
        }
        inputs.push(dir);
      }
    } else if (type.startsWith("application/json")) {
      const body = (await req.json().catch(() => null)) as { inputs?: unknown; lang?: unknown; active?: unknown } | null;
      lang = body?.lang === "ja" ? "ja" : body?.lang === "en" ? "en" : null;
      if (!body || !Array.isArray(body.inputs)) return json({ error: "expected {inputs: string[]}" }, 400);
      inputs = body.inputs.map(String).map((s) => s.trim()).filter(Boolean);
      const act = activeInputs(body.active);
      if (typeof act === "string") return json({ error: act }, 400);
      // Active targets only through the explicit selection, never smuggled in the inputs.
      if (inputs.some((i) => i.startsWith("active:"))) return json({ error: "select active targets with `active`, not as inputs" }, 400);
      inputs.push(...act);
    } else {
      return json({ error: "expected application/json or multipart/form-data" }, 415);
    }
    return startScan(inputs, lang);
  }

  /** `lang` null: the worker uses `language` from harness.yaml. */
  function runWorker(workdir: string, inputs: string[], lang: string | null) {
    // Detached: the scan keeps running if this screen is closed.
    const args = ["scan", "--harness", ...(lang ? ["--lang", lang] : []), "--workdir", workdir, "--", ...inputs];
    const child = spawn(cfg.bin, args, {
      detached: true,
      stdio: ["ignore", "ignore", "ignore"],
      env: { ...process.env, PARSENTRY_HOME: cfg.home },
    });
    child.on("error", () => {});
    child.unref();
  }

  async function startScan(inputs: string[], lang: string | null = null): Promise<Response> {
    if (!inputs.length) return json({ error: "no inputs" }, 400);
    if (inputs.some((i) => i.startsWith("-"))) return json({ error: "inputs must not start with '-'" }, 400);
    let workdir: string;
    try {
      workdir = await workdirFor(inputs);
    } catch (e) {
      return json({ error: String((e as Error).message) }, 400);
    }
    mkdirSync(workdir, { recursive: true });
    runWorker(workdir, inputs, lang);
    const id = workdir.split(sep).pop()!;
    return json({ id }, 202);
  }

  async function scanDetail(id: string): Promise<Response> {
    const row = one<ScanRow>("SELECT * FROM scans WHERE id = $id", { id });
    if (!row) return json({ error: "not found" }, 404);
    const wd = row.workdir;
    const [model, findings, evaluation, check, frameworks, assets] = await Promise.all([
      readJson(join(wd, "model/threat-model.json")),
      readJson(join(wd, "findings.json")),
      readJson(join(wd, "evaluation.json")),
      readJson(join(wd, "check.json")),
      readJson(join(wd, "frameworks.json")),
      readJson(join(wd, "assets.json")).then((a) => a ?? readJson(join(wd, "inventory.json")).then((i: any) => i?.assets?.map((asset: any) => ({ asset: { ...asset, personal_data: { handles: false, categories: [], operations: [], ...(asset?.personal_data ?? {}) } }, result: "Not Run", verdicts: [], findings: [] })) ?? null)),
    ]);
    // Flows supplied after the model was written (the model file stays as written).
    if (model && !(model as any).flows?.length) {
      const flows = await readJson(join(wd, "flows.json"));
      if (Array.isArray(flows)) (model as any).flows = flows;
    }
    const tasks = all("SELECT * FROM tasks WHERE scan = $id ORDER BY phase, id", { id });
    const feedback = all("SELECT finding, verdict, note FROM feedback WHERE scan = $id", { id });
    const runs = all(
      "SELECT id, task, phase, profile, model, started, ended, latency_ms, status, input_tokens, output_tokens, cache_read, cache_write, cost_usd, error FROM runs WHERE scan = $id ORDER BY id",
      { id },
    );
    // The exploration path (worker seeds phases and tasks; agents add the rest). Older stores lack the tables.
    let path: { nodes: unknown[]; edges: unknown[] } = { nodes: [], edges: [] };
    try {
      path = {
        nodes: all("SELECT id, kind, label, state, task, note, ts FROM path_nodes WHERE scan = $id ORDER BY ts, rowid", { id }),
        edges: all("SELECT src, dst, rel FROM path_edges WHERE scan = $id ORDER BY ts, rowid", { id }),
      };
    } catch {}
    return json({ scan: scanView(row), model, findings, evaluation, check, tasks, runs, feedback, frameworks, assets, path });
  }

  async function serveFile(id: string, rel: string): Promise<Response> {
    const row = one<ScanRow>("SELECT workdir FROM scans WHERE id = $id", { id });
    if (!row || !SERVABLE.test(rel)) return json({ error: "not found" }, 404);
    const p = join(row.workdir, rel);
    try {
      if (!(await stat(p)).isFile()) throw new Error();
    } catch {
      return json({ error: "not found" }, 404);
    }
    // HTML is served as text so a scan's content can never script this origin;
    // the screen renders it in a sandboxed frame or downloads it.
    const type = rel.endsWith(".json") ? "application/json" : rel.endsWith(".pdf") ? "application/pdf" : "text/plain; charset=utf-8";
    return new Response(Bun.file(p), { headers: { "content-type": type, "x-content-type-options": "nosniff" } });
  }

  const ACTIVITY_COLS = "seq, task, run, ts, kind, tool, tool_use_id, is_error, summary";

  /** A sandbox guard row as the screen shows it: decision, target and bytes from its detail. */
  type GuardRow = { seq: number; scan: string; task: string | null; run: number | null; ts: string; tool: string | null; is_error: number; summary: string; detail: string | null };
  const guardView = (r: GuardRow) => {
    let d: Record<string, unknown> = {};
    try {
      d = JSON.parse(r.detail ?? "{}");
    } catch {}
    const num = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : null);
    const [decision, ...rest] = r.summary.split(" ");
    return {
      seq: r.seq,
      scan: r.scan,
      task: r.task,
      run: r.run,
      ts: r.ts,
      guard: r.tool === "fs" || r.tool === "honeytoken" ? r.tool : "net",
      decision: d.decision === "allow" || decision === "allow" ? "allow" : "deny",
      op: typeof d.op === "string" ? d.op : null,
      target: typeof d.target === "string" ? d.target : rest.slice(r.tool === "fs" ? 1 : 0).join(" "),
      via: typeof d.via === "string" ? d.via : null,
      reason: typeof d.reason === "string" ? d.reason : null,
      bytes_up: num(d.bytes_up),
      bytes_down: num(d.bytes_down),
    };
  };
  const GUARD_COLS = "seq, scan, task, run, ts, tool, is_error, summary, detail";

  /** SSE: replay from Last-Event-ID / ?since, then tail the table (the worker is another process). */
  function stream(req: Request, id: string | null): Response {
    const url = new URL(req.url);
    let since = Number(req.headers.get("last-event-id") ?? url.searchParams.get("since") ?? 0) || 0;
    let timer: ReturnType<typeof setInterval> | null = null;
    const body = new ReadableStream<string>({
      start(ctl) {
        const pump = () => {
          // One scan's activity, or (id null) every scan's sandbox guard rows.
          const rows =
            id === null
              ? all<GuardRow>(`SELECT ${GUARD_COLS} FROM activity WHERE kind = 'guard' AND seq > $since ORDER BY seq LIMIT 500`, { since }).map(guardView)
              : all<{ seq: number }>(`SELECT ${ACTIVITY_COLS} FROM activity WHERE scan = $id AND seq > $since ORDER BY seq LIMIT 500`, { id, since });
          for (const r of rows) {
            ctl.enqueue(`id: ${r.seq}\nevent: activity\ndata: ${JSON.stringify(r)}\n\n`);
            since = r.seq;
          }
          if (!rows.length) ctl.enqueue(": keepalive\n\n");
        };
        pump();
        ctl.enqueue("event: ready\ndata: {}\n\n");
        timer = setInterval(() => {
          try {
            pump();
          } catch {
            if (timer) clearInterval(timer);
          }
        }, 500);
        req.signal.addEventListener("abort", () => {
          if (timer) clearInterval(timer);
          try {
            ctl.close();
          } catch {}
        });
      },
      cancel() {
        if (timer) clearInterval(timer);
      },
    });
    return new Response(body, {
      headers: { "content-type": "text/event-stream", "cache-control": "no-store", connection: "keep-alive" },
    });
  }

  async function harness(): Promise<Response> {
    const p = Bun.spawn([cfg.bin, "harness", "--json"], {
      stdout: "pipe",
      stderr: "pipe",
      env: { ...process.env, PARSENTRY_HOME: cfg.home },
    });
    const out = await new Response(p.stdout).text();
    await p.exited;
    const info = (() => {
      try {
        return JSON.parse(out);
      } catch {
        return { profiles: [], error: "cannot run parsentry harness" };
      }
    })();
    const health = all("SELECT * FROM profile_health");
    const usage = all(
      `SELECT profile, model, count(*) AS runs, sum(status = 'ok') AS ok, sum(status != 'ok' AND status != 'running') AS failed,
              sum(input_tokens) AS input_tokens, sum(output_tokens) AS output_tokens, sum(cache_read) AS cache_read,
              sum(cache_write) AS cache_write, sum(cost_usd) AS cost_usd, avg(latency_ms) AS avg_latency_ms
       FROM runs GROUP BY profile, model ORDER BY runs DESC`,
    );
    return json({ ...info, health, usage, now: Math.floor(Date.now() / 1000) });
  }

  /** Run the worker and wait: exit code, stdout, stderr. */
  async function worker(args: string[]) {
    const p = Bun.spawn([cfg.bin, ...args], { stdout: "pipe", stderr: "pipe", env: { ...process.env, PARSENTRY_HOME: cfg.home } });
    const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
    return { code, out: out.trim(), err: err.trim() };
  }

  /** Discovery runs detached, like scans: the screen polls discover-last.json for its report. */
  function discoverDetached(args: string[]) {
    const child = spawn(cfg.bin, ["discover", ...args], { detached: true, stdio: "ignore", env: { ...process.env, PARSENTRY_HOME: cfg.home } });
    child.on("error", () => {});
    child.unref();
  }

  /** Scopes are defined in scopes.yaml (like harness.yaml); the screen only shows them. */
  async function scopes(): Promise<Response> {
    const r = await worker(["scope", "ls", "--json"]);
    let body: { scopes?: { id: string }[]; error?: string } & Record<string, unknown>;
    try {
      body = JSON.parse(r.out);
    } catch {
      // An invalid scopes.yaml: show why, so it can be fixed in the file.
      return json({ scopes: [], error: r.err.replace(/^parsentry: /, "") || "cannot read scopes" });
    }
    const counts = new Map(
      all<{ scope: string; n: number }>("SELECT scope, count(*) AS n FROM drafts WHERE status = 'draft' AND scope IS NOT NULL GROUP BY scope").map((c) => [c.scope, c.n]),
    );
    return json({ ...body, scopes: (body.scopes ?? []).map((s) => ({ ...s, candidates: counts.get(s.id) ?? 0 })) });
  }

  /** Search: dig for a keyword (local clones, GitHub repository and code search) and keep nothing. */
  async function search(req: Request): Promise<Response> {
    const b = (await req.json().catch(() => null)) as { q?: unknown } | null;
    const q = typeof b?.q === "string" ? b.q.trim() : "";
    if (!q || q.length > 200 || q.startsWith("-")) return json({ error: "a search is 1–200 characters and does not start with '-'" }, 400);
    // A small budget: a search answers in seconds, and repeats are served from the cache.
    const r = await worker(["discover", "--dry-run", "--json", "--max-api-calls", "20", `--keyword=${q}`]);
    try {
      return json(JSON.parse(r.out));
    } catch {
      return json({ error: r.err.replace(/^parsentry: /, "") || "search failed" }, 500);
    }
  }

  // Completion for the editors: what this machine already knows, no network.
  let completeCache: { at: number; body: unknown } | null = null;
  async function ghqRoot(): Promise<string | null> {
    const fromGit = async () => {
      const p = Bun.spawn(["git", "config", "--global", "--get", "ghq.root"], { stdout: "pipe", stderr: "ignore" });
      return (await new Response(p.stdout).text()).trim().split("\n")[0] || null;
    };
    const r = process.env.GHQ_ROOT || (await fromGit().catch(() => null)) || join(homedir(), "ghq");
    const abs = r.startsWith("~/") ? join(homedir(), r.slice(2)) : r;
    return existsSync(abs) ? abs : null;
  }
  async function complete(): Promise<Response> {
    if (completeCache && Date.now() - completeCache.at < 60_000) return json(completeCache.body);
    type Item = { label: string; kind: string; detail?: string };
    const items: Item[] = [];
    const seen = new Set<string>();
    const add = (i: Item) => {
      if (!seen.has(`${i.kind}:${i.label}`)) seen.add(`${i.kind}:${i.label}`), items.push(i);
    };
    const root = await ghqRoot();
    if (root) {
      add({ label: root, kind: "path", detail: "ghq root" });
      const ls = async (d: string) => (await readdir(d, { withFileTypes: true }).catch(() => [])).filter((e) => e.isDirectory() && !e.name.startsWith("."));
      for (const host of await ls(root)) {
        for (const owner of await ls(join(root, host.name))) {
          if (host.name === "github.com") add({ label: `org:${owner.name}`, kind: "org", detail: "GitHub owner (local clones)" });
          for (const repo of await ls(join(root, host.name, owner.name))) {
            add({ label: join(root, host.name, owner.name, repo.name), kind: "path", detail: `${host.name}/${owner.name}/${repo.name}` });
            if (host.name === "github.com") add({ label: `${owner.name}/${repo.name}`, kind: "repo", detail: "local clone" });
          }
        }
      }
    }
    const fw = await worker(["frameworks", "--json"]).catch(() => null);
    try {
      for (const f of JSON.parse(fw?.out ?? "[]") as { id: string; title: string }[]) add({ label: `framework:${f.id}`, kind: "framework", detail: f.title });
    } catch {}
    const cache = (await readJson(join(cfg.home, "discover-cache.json"))) as Record<string, unknown> | null;
    for (const full of Object.keys(cache ?? {})) add({ label: full, kind: "repo", detail: "GitHub (seen by discovery)" });
    for (const s of all<{ kind: string; value: string }>("SELECT kind, value FROM scope_state")) {
      if (s.kind === "path" || s.kind === "repo") add({ label: s.value, kind: s.kind, detail: "scope" });
      if (s.kind === "url") add({ label: `url:${s.value}`, kind: "url", detail: "scope" });
    }
    const body = { home: homedir(), items };
    completeCache = { at: Date.now(), body };
    return json(body);
  }

  const guard =
    (h: (req: Request & { params: Record<string, string> }) => Response | Promise<Response>) =>
    (req: Request & { params: Record<string, string> }) =>
      authorized(req) ? h(req) : json({ error: "forbidden" }, 403);

  const server = Bun.serve({
    hostname: cfg.host,
    port: cfg.port,
    idleTimeout: 0,
    routes: {
      "/": index,
      "/scans/*": index,
      "/records": index,
      "/harness": index,
      "/sandbox": index,
      "/discovery": index,
      "/findings": index,
      "/api/health": () => json({ ok: true }),
      "/monaco/:file": (req) => monacoAsset(req.params.file),
      "/api/complete": guard(complete),
      "/api/scopes": { GET: guard(scopes) },
      "/api/search": { POST: guard(search) },
      "/api/scans": {
        GET: guard(() =>
          json(all<ScanRow>("SELECT * FROM scans ORDER BY created DESC LIMIT 200").map(scanView)),
        ),
        POST: guard(createScan),
      },
      "/api/summary": guard(() =>
        json({
          scans: one("SELECT count(*) AS n, sum(result = 'Failed') AS failed, sum(findings) AS findings, sum(errors) AS errors FROM scans"),
          runs: one(
            "SELECT count(*) AS n, sum(input_tokens) AS input_tokens, sum(output_tokens) AS output_tokens, sum(cache_read) AS cache_read, sum(cost_usd) AS cost_usd FROM runs",
          ),
        }),
      ),
      "/api/findings": guard(async () => {
        const rows = all<ScanRow>("SELECT * FROM scans ORDER BY updated");
        const scans = await Promise.all(
          rows.map(async (r): Promise<ScanResults | null> => {
            const findings = await readJson(join(r.workdir, "findings.json"));
            if (!Array.isArray(findings)) return null;
            const evaluation = await readJson(join(r.workdir, "evaluation.json"));
            const assets = await readJson(join(r.workdir, "assets.json"));
            const assetsOf = new Map<string, string[]>();
            if (Array.isArray(assets)) for (const a of assets) for (const fid of a?.findings ?? []) assetsOf.set(fid, [...(assetsOf.get(fid) ?? []), String(a?.asset?.name ?? "")]);
            for (const f of findings) if (f && typeof f === "object") f.assets = assetsOf.get(f.id) ?? [];
            const verdicts = Object.fromEntries(all<{ finding: string; verdict: string }>("SELECT finding, verdict FROM feedback WHERE scan = $id", { id: r.id }).map((v) => [v.finding, v.verdict]));
            return { id: r.id, target: r.inputs, at: r.updated, findings, evaluation: Array.isArray(evaluation) ? evaluation : [], verdicts };
          }),
        );
        return json(crossScan(scans.filter((s): s is ScanResults => s !== null)));
      }),
      "/api/scans/:id": guard((req) => scanDetail(req.params.id)),
      "/api/scans/:id/cancel": {
        POST: guard((req) => {
          const row = one<ScanRow>("SELECT * FROM scans WHERE id = $id", { id: req.params.id });
          if (!row || !alive(row.pid)) return json({ canceled: false });
          try {
            process.kill(-row.pid!, "SIGTERM"); // the whole detached process group
          } catch {
            process.kill(row.pid!, "SIGTERM");
          }
          conn()?.query("UPDATE scans SET status = 'canceled' WHERE id = $id").run({ id: req.params.id });
          return json({ canceled: true });
        }),
      },
      "/api/scans/:id/sessions/:task/reply": {
        POST: guard(async (req) => {
          const row = one<ScanRow>("SELECT * FROM scans WHERE id = $id", { id: req.params.id });
          if (!row) return json({ error: "no such scan" }, 404);
          if (row.status === "running" && alive(row.pid)) return json({ error: "the scan is running" }, 409);
          const task = req.params.task;
          if (!/^[\w.][\w.-]*$/.test(task)) return json({ error: "bad task" }, 400);
          const body = (await req.json().catch(() => null)) as { message?: unknown } | null;
          const message = typeof body?.message === "string" ? body.message.trim() : "";
          if (!message || message.length > 20000) return json({ error: "message: 1..20000 characters" }, 400);
          // Detached like a scan; the message goes on stdin, never on the command line.
          const child = spawn(cfg.bin, ["reply", "--", row.id, task, "-"], {
            detached: true,
            stdio: ["pipe", "ignore", "ignore"],
            env: { ...process.env, PARSENTRY_HOME: cfg.home },
          });
          child.on("error", () => {});
          child.stdin?.end(message);
          child.unref();
          return json({ ok: true }, 202);
        }),
      },
      "/api/scans/:id/feedback": {
        // Triage a finding. The report is regenerated from cached state, and the
        // verdict becomes a lesson in every later scan's prompts.
        POST: guard(async (req) => {
          const row = one<ScanRow>("SELECT * FROM scans WHERE id = $id", { id: req.params.id });
          if (!row) return json({ error: "not found" }, 404);
          const b = (await req.json().catch(() => null)) as Record<string, unknown> | null;
          const verdict = b?.verdict;
          if (!b || typeof b.finding !== "string" || (verdict !== "confirmed" && verdict !== "false_positive" && verdict !== "clear")) {
            return json({ error: "expected {finding, rule, title, verdict: confirmed|false_positive|clear, note?}" }, 400);
          }
          const db = conn();
          if (!db) return json({ error: "no store" }, 500);
          if (verdict === "clear") {
            db.query("DELETE FROM feedback WHERE scan = $scan AND finding = $finding").run({ scan: row.id, finding: b.finding });
          } else {
            db.query(
              `INSERT INTO feedback (scan, finding, rule, title, verdict, note, created) VALUES ($scan, $finding, $rule, $title, $verdict, $note, $now)
               ON CONFLICT(scan, finding) DO UPDATE SET verdict = $verdict, note = $note, created = $now`,
            ).run({
              scan: row.id,
              finding: b.finding,
              rule: String(b.rule ?? ""),
              title: String(b.title ?? "").slice(0, 500),
              verdict,
              note: String(b.note ?? "").slice(0, 2000),
              now: new Date().toISOString(),
            });
          }
          if (!alive(row.pid)) runWorker(row.workdir, JSON.parse(row.inputs), row.lang === "ja" ? "ja" : "en");
          return json({ ok: true });
        }),
      },
      "/api/scans/:id/activity": guard((req) =>
        json(all(`SELECT ${ACTIVITY_COLS} FROM activity WHERE scan = $id ORDER BY seq LIMIT 5000`, { id: req.params.id })),
      ),
      "/api/scans/:id/stream": guard((req) => stream(req, req.params.id)),
      "/api/scans/:id/audit": guard(async (req) => {
        // Write the audit report (HTML, and PDF when a Chromium-family browser exists).
        const row = one<ScanRow>("SELECT workdir FROM scans WHERE id = $id", { id: req.params.id });
        if (!row) return json({ error: "not found" }, 404);
        const lang = new URL(req.url).searchParams.get("lang") === "ja" ? "ja" : "en";
        const run = async (pdf: boolean) => {
          const p = Bun.spawn([cfg.bin, "report", "--lang", lang, ...(pdf ? ["--pdf"] : []), row.workdir], {
            env: { ...process.env, PARSENTRY_HOME: cfg.home },
            stdout: "pipe",
            stderr: "pipe",
          });
          const code = await p.exited;
          return { ok: code === 0, err: (await new Response(p.stderr).text()).trim() };
        };
        const pdf = await run(true);
        if (pdf.ok) return json({ pdf: `audit-report.${lang}.pdf`, html: `audit-report.${lang}.html` });
        const html = await run(false);
        if (html.ok) return json({ html: `audit-report.${lang}.html`, note: pdf.err });
        return json({ error: html.err || pdf.err }, 409);
      }),
      "/api/scans/:id/files/*": guard((req) => {
        const rel = decodeURIComponent(new URL(req.url).pathname.split("/files/")[1] ?? "");
        return serveFile(req.params.id, rel);
      }),
      "/api/activity/:seq": guard((req) =>
        json(one("SELECT * FROM activity WHERE seq = $seq", { seq: Number(req.params.seq) }) ?? { error: "not found" }),
      ),
      "/api/runs": guard((req) => json(runsPage(sqlDb, new URL(req.url).searchParams))),
      "/api/runs/usage": guard((req) => json(runsUsage(sqlDb, new URL(req.url).searchParams))),
      "/api/runs/summary": guard((req) => json(runsSummary(sqlDb, new URL(req.url).searchParams))),
      "/api/harness": guard(harness),
      "/api/sandbox": guard((req) => {
        // Every scan's sandbox guard rows, newest first, one page; `before` (a seq) for the next.
        const u = new URL(req.url).searchParams;
        const limit = Math.min(Math.max(Number(u.get("limit")) || 100, 1), 5000);
        const before = Number(u.get("before")) || 0;
        return json(
          all<GuardRow>(`SELECT ${GUARD_COLS} FROM activity WHERE kind = 'guard'${before ? " AND seq < $before" : ""} ORDER BY seq DESC LIMIT $limit`, { limit, ...(before ? { before } : {}) }).map(guardView),
        );
      }),
      "/api/sandbox/stream": guard((req) => stream(req, null)),
      "/api/bandwidth": guard((req) => {
        // Measured network bytes of allowed connections since a time, for the dashboard chart.
        // Only what the sandbox proxy measured: rows without bytes are left out, nothing is estimated.
        const since = new URL(req.url).searchParams.get("since") ?? new Date(Date.now() - 30 * 864e5).toISOString().slice(0, 19) + "Z";
        return json(
          all(
            `SELECT ts, json_extract(detail, '$.bytes_up') AS up, json_extract(detail, '$.bytes_down') AS down FROM activity
             WHERE kind = 'guard' AND ts >= $since AND json_extract(detail, '$.bytes_up') IS NOT NULL ORDER BY seq`,
            { since },
          ),
        );
      }),
      "/api/frameworks": guard(async () => {
        const p = Bun.spawn([cfg.bin, "frameworks", "--json"], { stdout: "pipe", stderr: "ignore" });
        const out = await new Response(p.stdout).text();
        await p.exited;
        try {
          return json(JSON.parse(out));
        } catch {
          return json([]);
        }
      }),
      "/api/drafts": guard(() =>
        json(
          all<{ inputs: string; signals: string }>("SELECT * FROM drafts WHERE status != 'dismissed' ORDER BY status = 'draft' DESC, score DESC LIMIT 300").map((d) => ({
            ...d,
            inputs: JSON.parse(d.inputs),
            signals: JSON.parse(d.signals),
          })),
        ),
      ),
      "/api/graph": guard(async () => {
        // Discovery as an ontology: entities, relations and the groups the worker derives.
        const r = await worker(["discover", "graph", "--json"]);
        if (r.code !== 0) return json({ error: r.err || "discover graph failed" }, 500);
        return new Response(r.out, { headers: { "content-type": "application/json", "cache-control": "no-store" } });
      }),
      "/api/discover/last": guard(async () => {
        // The last discovery run's report: the screen waits for it to change after "Run discovery".
        try {
          return new Response(Bun.file(join(cfg.home, "discover-last.json")), { headers: { "content-type": "application/json", "cache-control": "no-store" } });
        } catch {
          return json(null);
        }
      }),
      "/api/discover": {
        // Discover every scope of scopes.yaml now (the launchd job does it when due).
        POST: guard(() => {
          discoverDetached([]);
          return json({ started: true }, 202);
        }),
      },
      "/api/drafts/:id/start": {
        POST: guard(async (req) => {
          const d = one<{ inputs: string; status: string }>("SELECT inputs, status FROM drafts WHERE id = $id", { id: req.params.id });
          if (!d) return json({ error: "not found" }, 404);
          // The screen may send edited inputs; they replace the draft's before the scan starts.
          const body = (await req.json().catch(() => null)) as { inputs?: unknown; active?: unknown } | null;
          let inputs: string[] = JSON.parse(d.inputs).filter((i: string) => !i.startsWith("active:"));
          if (body?.inputs !== undefined) {
            if (!Array.isArray(body.inputs) || !body.inputs.every((i) => typeof i === "string")) return json({ error: "inputs must be a list of strings" }, 400);
            inputs = body.inputs.map((i) => i.trim()).filter(Boolean);
            if (inputs.some((i) => i.startsWith("active:"))) return json({ error: "select active targets with `active`, not as inputs" }, 400);
            conn()?.query("UPDATE drafts SET inputs = $inputs, updated = $now WHERE id = $id").run({ id: req.params.id, inputs: JSON.stringify(inputs), now: new Date().toISOString() });
          }
          // Active targets are chosen per start and not kept on the draft.
          const act = activeInputs(body?.active);
          if (typeof act === "string") return json({ error: act }, 400);
          const res = await startScan([...inputs, ...act]);
          if (res.status === 202) {
            const { id } = (await res.clone().json()) as { id: string };
            conn()?.query("UPDATE drafts SET status = 'started', scan = $scan, updated = $now WHERE id = $id").run({ id: req.params.id, scan: id, now: new Date().toISOString() });
          }
          return res;
        }),
      },
      "/api/drafts/:id/dismiss": {
        POST: guard((req) => {
          conn()?.query("UPDATE drafts SET status = 'dismissed', updated = $now WHERE id = $id").run({ id: req.params.id, now: new Date().toISOString() });
          return json({ dismissed: true });
        }),
      },
    },
    fetch() {
      return json({ error: "not found" }, 404);
    },
    development: process.env.NODE_ENV !== "production",
  });

  return { server, close: () => (db as Database | null)?.close() };
}

if (import.meta.main) {
  const cfg = configFromEnv();
  const { server } = createServer(cfg);
  console.log(`parsentry web on ${server.url} (home ${cfg.home})`);
}
