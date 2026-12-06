// Runs the Rust worker as a child process per scan, with a bounded number of
// concurrent scans. Events stream from the worker's NDJSON stdout to SSE
// subscribers; the worker also persists them to events.jsonl for replay.
import type { Subprocess } from "bun";
import { join } from "node:path";
import type { Store } from "./store";

export interface WorkerEvent {
  ts: string;
  type: string;
  data: unknown;
}

type Listener = (e: WorkerEvent) => void;

export interface RunnerOptions {
  bin: string;
  dataDir: string;
  maxConcurrent: number;
  defaultAgent: string | null;
}

export class Runner {
  private queue: string[] = [];
  private running = new Map<string, Subprocess>();
  private listeners = new Map<string, Set<Listener>>();

  constructor(
    private store: Store,
    private opts: RunnerOptions,
  ) {}

  workdir(id: string) {
    return join(this.opts.dataDir, "scans", id);
  }

  enqueue(id: string) {
    this.queue.push(id);
    this.pump();
  }

  subscribe(id: string, l: Listener): () => void {
    let set = this.listeners.get(id);
    if (!set) this.listeners.set(id, (set = new Set()));
    set.add(l);
    return () => set!.delete(l);
  }

  isRunning(id: string) {
    return this.running.has(id) || this.queue.includes(id);
  }

  cancel(id: string): boolean {
    const q = this.queue.indexOf(id);
    if (q >= 0) {
      this.queue.splice(q, 1);
      this.store.update(id, { status: "canceled" });
      this.publish(id, { ts: new Date().toISOString(), type: "canceled", data: {} });
      return true;
    }
    const p = this.running.get(id);
    if (!p) return false;
    this.store.update(id, { status: "canceled" });
    p.kill();
    return true;
  }

  async shutdown() {
    this.queue = [];
    for (const p of this.running.values()) p.kill();
    await Promise.all([...this.running.values()].map((p) => p.exited));
  }

  private publish(id: string, e: WorkerEvent) {
    for (const l of this.listeners.get(id) ?? []) l(e);
  }

  private pump() {
    while (this.running.size < this.opts.maxConcurrent && this.queue.length) {
      const id = this.queue.shift()!;
      void this.start(id);
    }
  }

  private async start(id: string) {
    const row = this.store.get(id);
    if (!row) return;
    const agent = row.agent ?? this.opts.defaultAgent;
    const args = [this.opts.bin, "scan", "--json", "--workdir", this.workdir(id)];
    if (agent) args.push("--agent", agent);
    args.push("--", ...row.inputs);
    this.store.update(id, { status: "running" });
    this.publish(id, { ts: new Date().toISOString(), type: "started", data: { agent } });

    let proc: Subprocess<"ignore", "pipe", "pipe">;
    try {
      proc = Bun.spawn(args, { stdin: "ignore", stdout: "pipe", stderr: "pipe", env: { ...process.env } });
    } catch (e) {
      this.finish(id, "failed", `cannot start worker ${this.opts.bin}: ${e}`);
      return;
    }
    this.running.set(id, proc);
    let complete: { result?: string; findings?: number; errors?: number } | null = null;
    let promptOnly = false;

    const readLines = async (stream: ReadableStream<Uint8Array>, onLine: (l: string) => void) => {
      const dec = new TextDecoder();
      let buf = "";
      for await (const chunk of stream) {
        buf += dec.decode(chunk, { stream: true });
        let i: number;
        while ((i = buf.indexOf("\n")) >= 0) {
          onLine(buf.slice(0, i));
          buf = buf.slice(i + 1);
        }
      }
      if (buf) onLine(buf);
    };
    let stderr = "";
    await Promise.all([
      readLines(proc.stdout, (line) => {
        let e: WorkerEvent;
        try {
          e = JSON.parse(line);
        } catch {
          // Without --agent the worker prints the next prompt instead of events.
          promptOnly = true;
          return;
        }
        if (e.type === "complete") complete = e.data as typeof complete;
        this.publish(id, e);
      }),
      readLines(proc.stderr, (line) => {
        stderr = (stderr + line + "\n").slice(-4000);
        this.publish(id, { ts: new Date().toISOString(), type: "stderr", data: { line } });
      }),
    ]);
    const code = await proc.exited;
    this.running.delete(id);
    if (this.store.get(id)?.status === "canceled") {
      this.publish(id, { ts: new Date().toISOString(), type: "canceled", data: {} });
    } else if (code === 0 && complete) {
      const c = complete as { result?: string; findings?: number; errors?: number };
      this.store.update(id, { result: c.result ?? null, findings: c.findings ?? null, errors: c.errors ?? null });
      this.finish(id, "complete", null);
    } else if (code === 0 && promptOnly) {
      this.finish(id, "failed", "no agent configured: set PARSENTRY_AGENT or pass an agent command");
    } else {
      this.finish(id, "failed", stderr.trim().split("\n").slice(-5).join("\n") || `worker exited with ${code}`);
    }
    this.pump();
  }

  private finish(id: string, status: "complete" | "failed", message: string | null) {
    this.store.update(id, { status, message });
    this.publish(id, { ts: new Date().toISOString(), type: "status", data: { status, message } });
  }
}
