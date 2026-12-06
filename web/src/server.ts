// parsentry web: submit scans with any inputs (repositories, URLs, uploaded
// documents), watch them run, and read requirements, findings and
// counterexample traces.
import { mkdir, readFile, realpath, stat } from "node:fs/promises";
import { isAbsolute, join, relative, resolve, sep } from "node:path";
import index from "./public/index.html";
import { Runner } from "./runner";
import { Store } from "./store";

export interface Config {
  host: string;
  port: number;
  token: string | null;
  dataDir: string;
  bin: string;
  agent: string | null;
  maxConcurrent: number;
  /** Local directories a scan may read. Empty: only uploads and remote repositories. */
  inputRoots: string[];
  maxUploadBytes: number;
}

export function configFromEnv(env = process.env): Config {
  return {
    host: env.PARSENTRY_HOST ?? "127.0.0.1",
    port: Number(env.PARSENTRY_PORT ?? 8765),
    token: env.PARSENTRY_API_TOKEN || null,
    dataDir: resolve(env.PARSENTRY_DATA ?? "./data"),
    bin: env.PARSENTRY_BIN ?? "parsentry",
    agent: env.PARSENTRY_AGENT || null,
    maxConcurrent: Number(env.PARSENTRY_MAX_SCANS ?? 2),
    inputRoots: (env.PARSENTRY_INPUT_ROOTS ?? "").split(":").filter(Boolean).map((p) => resolve(p)),
    maxUploadBytes: Number(env.PARSENTRY_MAX_UPLOAD ?? 64 * 1024 * 1024),
  };
}

const LOOPBACK = new Set(["127.0.0.1", "::1", "localhost"]);
const OWNER_REPO = /^[A-Za-z0-9][A-Za-z0-9._-]*\/[A-Za-z0-9._-]+$/;
const HTTPS_GIT = /^https:\/\/[A-Za-z0-9.-]+(:\d+)?\/[A-Za-z0-9._~\/-]+$/;
/** Files under a scan's work directory the API may serve. */
const SERVABLE = /^(report\.md|findings\.json|findings\.sarif\.json|evaluation\.json|evaluation-log\.yaml|check\.json|corpus\.json|model\/threat-model\.json|model\/spec\/[A-Za-z0-9_.-]+\.(tla|cfg))$/;

function json(data: unknown, status = 200) {
  return Response.json(data, { status, headers: { "cache-control": "no-store" } });
}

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

export function createServer(cfg: Config) {
  if (!LOOPBACK.has(cfg.host) && !cfg.token) {
    throw new Error(`refusing to listen on ${cfg.host} without PARSENTRY_API_TOKEN`);
  }
  const store = new Store(join(cfg.dataDir, "parsentry.db"));
  const runner = new Runner(store, {
    bin: cfg.bin,
    dataDir: cfg.dataDir,
    maxConcurrent: cfg.maxConcurrent,
    defaultAgent: cfg.agent,
  });

  const authorized = (req: Request) => {
    // State-changing requests need a custom header: browsers cannot send one
    // cross-origin without a CORS preflight, which this server never grants.
    if (req.method !== "GET" && req.method !== "HEAD" && req.headers.get("x-parsentry") !== "1") return false;
    if (!cfg.token) {
      // Without a token we only listen on loopback; reject DNS-rebound Host headers.
      const host = (req.headers.get("host") ?? "").replace(/:\d+$/, "").replace(/^\[|\]$/g, "");
      return LOOPBACK.has(host);
    }
    const h = req.headers.get("authorization") ?? "";
    const expected = `Bearer ${cfg.token}`;
    // Constant-time compare.
    if (h.length !== expected.length) return false;
    let d = 0;
    for (let i = 0; i < h.length; i++) d |= h.charCodeAt(i) ^ expected.charCodeAt(i);
    return d === 0;
  };

  /** Validate a textual input; returns an error message or null. */
  async function checkInput(s: string): Promise<string | null> {
    if (OWNER_REPO.test(s) || HTTPS_GIT.test(s)) return null;
    if (!isAbsolute(s)) return `unsupported input "${s}": use owner/repo, an https git URL, an absolute path, or upload files`;
    let real: string;
    try {
      real = await realpath(s);
    } catch {
      return `path not found: ${s}`;
    }
    if (!cfg.inputRoots.some((r) => within(r, real))) {
      return `path ${s} is outside PARSENTRY_INPUT_ROOTS`;
    }
    return null;
  }

  async function createScan(req: Request): Promise<Response> {
    const id = crypto.randomUUID();
    let inputs: string[] = [];
    const type = req.headers.get("content-type") ?? "";
    if (type.startsWith("multipart/form-data")) {
      const len = Number(req.headers.get("content-length") ?? 0);
      if (len > cfg.maxUploadBytes) return json({ error: "upload too large" }, 413);
      const form = await req.formData();
      inputs = String(form.get("inputs") ?? "").split("\n").map((s) => s.trim()).filter(Boolean);
      const files = form.getAll("files").filter((f): f is File => f instanceof File && f.size > 0);
      if (files.length) {
        const dir = join(cfg.dataDir, "uploads", id);
        await mkdir(dir, { recursive: true });
        for (const f of files) {
          // Keep relative folder structure from directory uploads, never escape `dir`.
          const rel = (f.name || "upload").split(/[\\/]+/).filter((p) => p && p !== "." && p !== "..").join(sep);
          const dest = join(dir, rel || "upload");
          if (!within(dir, dest)) return json({ error: `bad file name ${f.name}` }, 400);
          await Bun.write(dest, f, { createPath: true });
        }
        inputs.push(dir);
      }
    } else {
      if (!type.startsWith("application/json")) return json({ error: "expected application/json or multipart/form-data" }, 415);
      const body = (await req.json().catch(() => null)) as { inputs?: unknown } | null;
      if (!body || !Array.isArray(body.inputs)) return json({ error: "expected {inputs: string[]}" }, 400);
      inputs = body.inputs.map(String).map((s) => s.trim()).filter(Boolean);
    }
    if (!inputs.length) return json({ error: "no inputs" }, 400);
    const uploads = join(cfg.dataDir, "uploads", id);
    for (const i of inputs) {
      if (i === uploads) continue;
      const err = await checkInput(i);
      if (err) return json({ error: err }, 400);
    }
    // The agent command is server configuration, never request input: it runs on this host.
    store.create(id, inputs, null);
    runner.enqueue(id);
    return json({ id }, 202);
  }

  async function scanDetail(id: string): Promise<Response> {
    const row = store.get(id);
    if (!row) return json({ error: "not found" }, 404);
    const wd = runner.workdir(id);
    const [model, findings, evaluation, check] = await Promise.all([
      readJson(join(wd, "model/threat-model.json")),
      readJson(join(wd, "findings.json")),
      readJson(join(wd, "evaluation.json")),
      readJson(join(wd, "check.json")),
    ]);
    return json({ scan: row, model, findings, evaluation, check });
  }

  async function serveFile(id: string, rel: string): Promise<Response> {
    if (!store.get(id) || !SERVABLE.test(rel)) return json({ error: "not found" }, 404);
    const p = join(runner.workdir(id), rel);
    try {
      if (!(await stat(p)).isFile()) throw new Error();
    } catch {
      return json({ error: "not found" }, 404);
    }
    const type = rel.endsWith(".json") ? "application/json" : "text/plain; charset=utf-8";
    return new Response(Bun.file(p), { headers: { "content-type": type, "x-content-type-options": "nosniff" } });
  }

  async function events(req: Request, id: string): Promise<Response> {
    if (!store.get(id)) return json({ error: "not found" }, 404);
    const file = join(runner.workdir(id), "events.jsonl");
    let unsubscribe = () => {};
    const stream = new ReadableStream<string>({
      async start(ctl) {
        const send = (type: string, data: unknown) => ctl.enqueue(`event: ${type}\ndata: ${JSON.stringify(data)}\n\n`);
        // Subscribe before replaying so no event falls between the two.
        const live: unknown[] = [];
        let replayed = false;
        unsubscribe = runner.subscribe(id, (e) => (replayed ? send("event", e) : live.push(e)));
        try {
          const text = await readFile(file, "utf8");
          for (const line of text.split("\n")) if (line) send("event", JSON.parse(line));
        } catch {}
        replayed = true;
        for (const e of live) send("event", e);
        send("ready", { running: runner.isRunning(id) });
        req.signal.addEventListener("abort", () => {
          unsubscribe();
          try {
            ctl.close();
          } catch {}
        });
      },
      cancel() {
        unsubscribe();
      },
    });
    return new Response(stream, {
      headers: { "content-type": "text/event-stream", "cache-control": "no-store", connection: "keep-alive" },
    });
  }

  const guard =
    (h: (req: Request & { params: Record<string, string> }) => Response | Promise<Response>) =>
    (req: Request & { params: Record<string, string> }) =>
      authorized(req) ? h(req) : json({ error: "unauthorized" }, 401);

  const server = Bun.serve({
    hostname: cfg.host,
    port: cfg.port,
    idleTimeout: 0,
    routes: {
      "/": index,
      "/scans/*": index,
      "/api/health": () => json({ ok: true }),
      "/api/config": guard(() => json({ agent: cfg.agent !== null, auth: cfg.token !== null, inputRoots: cfg.inputRoots })),
      "/api/scans": {
        GET: guard(() => json(store.list())),
        POST: guard(createScan),
      },
      "/api/scans/:id": guard((req) => scanDetail(req.params.id)),
      "/api/scans/:id/cancel": { POST: guard((req) => json({ canceled: runner.cancel(req.params.id) })) },
      "/api/scans/:id/events": guard((req) => events(req, req.params.id)),
      "/api/scans/:id/files/*": guard((req) => {
        const rel = decodeURIComponent(new URL(req.url).pathname.split("/files/")[1] ?? "");
        return serveFile(req.params.id, rel);
      }),
    },
    fetch() {
      return json({ error: "not found" }, 404);
    },
    development: process.env.NODE_ENV !== "production",
  });

  return { server, store, runner };
}

if (import.meta.main) {
  const cfg = configFromEnv();
  await mkdir(cfg.dataDir, { recursive: true });
  const { server, runner } = createServer(cfg);
  console.log(`parsentry web on ${server.url}`);
  for (const sig of ["SIGINT", "SIGTERM"] as const) {
    process.on(sig, async () => {
      await runner.shutdown();
      server.stop();
      process.exit(0);
    });
  }
}
