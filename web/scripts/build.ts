// Build the screen ahead of time: src/public/index.html (and what it imports) into
// dist/screen, and the Monaco editor bundle into dist/monaco. The server serves these
// files as they are, so it never runs the bundler in its own process (that kept tens
// of MB resident), and the static demo is copied from the same files.
//
//   bun scripts/build.ts          # rebuild when the sources changed
//   bun scripts/build.ts --check  # exit 1 when dist is stale
//
// dist/key is a hash of every input (src/public, the Monaco entry, bun.lock, this
// script), so a checkout that moved is rebuilt on the next server start.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const root = join(import.meta.dir, "..");
export const DIST = join(root, "dist");

function files(dir: string): string[] {
  return readdirSync(dir)
    .sort()
    .flatMap((n) => {
      const p = join(dir, n);
      return statSync(p).isDirectory() ? files(p) : [p];
    });
}

/** Hash of every input of the build. */
export function sourceKey(): string {
  const h = createHash("sha256");
  for (const p of [...files(join(root, "src/public")), join(root, "bun.lock"), join(root, "scripts/build.ts")]) {
    h.update(relative(root, p)).update("\0").update(readFileSync(p)).update("\0");
  }
  return h.digest("hex");
}

export function fresh(): boolean {
  try {
    return readFileSync(join(DIST, "key"), "utf8") === sourceKey();
  } catch {
    return false;
  }
}

async function bundle(out: string) {
  const screen = await Bun.build({
    entrypoints: [join(root, "src/public/index.html")],
    outdir: join(out, "screen"),
    target: "browser",
    minify: true,
    publicPath: "/",
    naming: { entry: "[name].[ext]", asset: "[name]-[hash].[ext]", chunk: "[name]-[hash].[ext]" },
  });
  if (!screen.success) throw new AggregateError(screen.logs, "screen bundle failed");
  const worker = Bun.resolveSync("monaco-editor/editor/editor.worker", root);
  const monaco = await Bun.build({
    entrypoints: [join(root, "src/public/editor.ts"), worker],
    outdir: join(out, "monaco"),
    target: "browser",
    format: "esm",
    minify: true,
    publicPath: "/monaco/",
    naming: { entry: "[name].[ext]", asset: "[name]-[hash].[ext]", chunk: "[name]-[hash].[ext]" },
  });
  if (!monaco.success) throw new AggregateError(monaco.logs, "monaco bundle failed");
}

if (import.meta.main) {
  if (process.argv.includes("--check")) process.exit(fresh() ? 0 : 1);
  if (!fresh()) {
    const key = sourceKey();
    // Build next to dist and swap, so a server reading dist never sees half a build.
    const tmp = `${DIST}.building`;
    rmSync(tmp, { recursive: true, force: true });
    mkdirSync(tmp, { recursive: true });
    await bundle(tmp);
    writeFileSync(join(tmp, "key"), key);
    if (existsSync(DIST)) renameSync(DIST, `${DIST}.old`);
    renameSync(tmp, DIST);
    rmSync(`${DIST}.old`, { recursive: true, force: true });
    console.log(`web: built ${relative(process.cwd(), DIST) || "."}`);
  }
}
