// `parsentry web-gate`: the screen starts on the first connection and both exit when idle.
import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "../..");
const bin = process.env.PARSENTRY_BIN ?? join(root, "target/debug/parsentry");

const freePort = () =>
  new Promise<number>((ok) => {
    const s = createServer().listen(0, "127.0.0.1", () => {
      const port = (s.address() as { port: number }).port;
      s.close(() => ok(port));
    });
  });

// A pooled keep-alive connection is an open connection: the gate would (rightly) stay up.
const close = { connection: "close" };

test("the gate starts the screen on demand and exits when idle", async () => {
  if (!existsSync(bin)) throw new Error(`worker binary not found at ${bin}; run cargo build`);
  // A short path: the screen listens on <home>/web.sock (sun_path is 104 bytes on macOS).
  const home = mkdtempSync("/tmp/pg-");
  const port = await freePort();
  const gate = Bun.spawn([bin, "web-gate", "--web", join(root, "web"), "--bun", process.execPath, "--idle", "2", "--port", String(port)], {
    env: { ...process.env, PARSENTRY_HOME: home, PARSENTRY_BIN: bin, NODE_ENV: "production" },
    stdout: "ignore",
    stderr: "inherit",
  });
  try {
    let r: Response | null = null;
    for (let i = 0; i < 100 && !r; i++) r = await fetch(`http://127.0.0.1:${port}/api/health`, { headers: close }).catch(() => (Bun.sleepSync(100), null));
    expect(await r!.json()).toEqual({ ok: true });
    expect(existsSync(join(home, "web.sock"))).toBe(true);
    // The gate relays bytes only: the screen still refuses a foreign Host.
    expect((await fetch(`http://127.0.0.1:${port}/api/scans`, { headers: { ...close, host: "evil.example" } })).status).toBe(403);
    expect(await gate.exited).toBe(0); // idle for 2 s with nothing open
    expect(existsSync(join(home, "web.sock"))).toBe(false);
  } finally {
    gate.kill();
    rmSync(home, { recursive: true, force: true });
  }
}, 30_000);
