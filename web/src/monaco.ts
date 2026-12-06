// The editor bundle: src/public/editor.ts (Monaco from npm) and Monaco's editor
// worker, built by Bun on first use and served from memory under /monaco/.
// Separate from the screen's bundle so pages that never open an editor (and the
// static demo) do not load it. No CDN: everything comes from node_modules.
import { join } from "node:path";

type Asset = { body: Blob; type: string };
let built: Promise<Map<string, Asset>> | null = null;

async function build(): Promise<Map<string, Asset>> {
  const worker = Bun.resolveSync("monaco-editor/editor/editor.worker", import.meta.dir);
  const r = await Bun.build({
    entrypoints: [join(import.meta.dir, "public/editor.ts"), worker],
    target: "browser",
    format: "esm",
    minify: true,
    publicPath: "/monaco/",
    naming: { entry: "[name].[ext]", asset: "[name]-[hash].[ext]", chunk: "[name]-[hash].[ext]" },
  });
  if (!r.success) throw new AggregateError(r.logs, "monaco bundle failed");
  const out = new Map<string, Asset>();
  for (const o of r.outputs) out.set(o.path.replace(/^\.?\//, ""), { body: o, type: o.type });
  return out;
}

/** Serve one file of the editor bundle (`editor.js`, `editor.css`, `editor.worker.js`, fonts). */
export async function monacoAsset(name: string): Promise<Response> {
  built ??= build().catch((e) => {
    built = null; // try again on the next request
    throw e;
  });
  const a = (await built).get(name);
  if (!a) return new Response("not found", { status: 404 });
  return new Response(a.body, {
    headers: { "content-type": a.type, "cache-control": "no-cache", "x-content-type-options": "nosniff" },
  });
}
