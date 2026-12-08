import logo from "./logo.svg" with { type: "text" };
import { FONT, fold, layout, radius, shortLabel, type Graph as Onto, type Unit } from "./ontology";
import { type Run } from "./types";
import { lang, t } from "./i18n";

export const app = document.getElementById("app")!;
// Inline so the mark follows the theme through currentColor.
document.getElementById("logo")!.innerHTML = logo;
export const crumbs = document.getElementById("crumbs")!;
export let cleanup: (() => void) | null = null;
export const setCleanup = (f: (() => void) | null) => {
  cleanup = f;
};

// ---- utilities --------------------------------------------------------------

// Read-only static demo (docs/demo): API responses are pre-rendered JSON files,
// routes live in the hash, and nothing can be written.
export const STATIC = (window as unknown as { PARSENTRY_STATIC?: boolean }).PARSENTRY_STATIC === true;
export function dataUrl(path: string): string {
  if (!STATIC) return path;
  const p = path.split("?")[0].replace(/^\/api\//, "");
  if (/^scans\/[^/]+\/files\//.test(p)) return `data/${p}`;
  return `data/${p}.json`;
}

export async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (STATIC && init.method && init.method !== "GET") throw new Error(t("This is a read-only demo."));
  const res = await fetch(dataUrl(path), { ...init, headers: { "x-parsentry": "1", ...((init.headers as Record<string, string>) ?? {}) } });
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(body.error ?? res.statusText);
  return body as T;
}

/** Write the audit report and hand it to the reader: the PDF, or the printable HTML. */
export async function auditReport(id: string, btn: HTMLButtonElement) {
  const files = `/api/scans/${encodeURIComponent(id)}/files/`;
  if (STATIC) {
    window.open(dataUrl(`${files}audit-report.${lang}.pdf`), "_blank", "noopener");
    return;
  }
  const label = btn.textContent;
  btn.disabled = true;
  btn.textContent = t("Writing…");
  try {
    const r = await api<{ pdf?: string; html?: string }>(`/api/scans/${encodeURIComponent(id)}/audit?lang=${lang}`);
    const name = r.pdf ?? r.html!;
    const res = await fetch(files + name, { headers: { "x-parsentry": "1" } });
    const blob = new Blob([await res.arrayBuffer()], { type: r.pdf ? "application/pdf" : "text/html" });
    const url = URL.createObjectURL(blob);
    if (r.pdf) {
      const a = h("a", { href: url, download: `${id}-${name}` });
      document.body.append(a);
      a.click();
      a.remove();
    } else {
      window.open(url, "_blank"); // no PDF printer here: print the HTML from the browser
    }
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  } catch (x) {
    alert(String((x as Error).message ?? x));
  } finally {
    btn.disabled = false;
    btn.textContent = label;
  }
}

export type Child = Node | string | number | null | undefined | false;
export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | boolean | ((e: Event) => void)> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (typeof v === "function") el.addEventListener(k.replace(/^on/, ""), v);
    else if (typeof v === "boolean") (el as any)[k] = v;
    else el.setAttribute(k, v);
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(typeof c === "number" ? String(c) : c);
  return el;
}

export const TONE: Record<string, string> = {
  Failed: "t-err", error: "t-err", failed: "t-err", critical: "t-err", high: "t-err", violation: "t-err",
  "Needs Review": "t-warn", warning: "t-warn", medium: "t-warn", waiting: "t-warn", failover: "t-warn", stopped: "t-warn", canceled: "t-muted",
  allow: "t-ok", deny: "t-err", honeytoken: "t-err",
  unresolved: "t-warn", resolved: "t-ok", Passed: "t-ok", complete: "t-ok", confirmed: "t-err", "false positive": "t-muted", draft: "t-info", started: "t-ok", dismissed: "t-muted", ok: "t-ok", done: "t-ok", pass: "t-ok",
  running: "t-info", "Not Addressed": "t-warn", violates: "t-err", complies: "t-ok", unknown: "t-warn", "Not Applicable": "t-muted", open: "t-muted", note: "t-info", low: "t-muted", "Not Run": "t-muted",
};
/** Segmented control: one button per option, the current one on. Every view toggle and grouping uses it. */
export const segmented = <T extends string>(opts: readonly T[], cur: T, pick: (v: T) => void, label: (v: T) => string = (v) => t(v)) =>
  h("div", { class: "seg" }, ...opts.map((v) => h("button", { class: v === cur ? "on" : "", onclick: () => pick(v) }, label(v))));
/** The bar above a list: view toggle on the left, other controls on the right. */
export const viewBar = (...xs: Child[]) => h("div", { class: "records-bar" }, ...xs);
export const badge = (s: string | null | undefined) => h("span", { class: `badge ${TONE[s ?? ""] ?? "t-muted"}` }, s ? t(s) : "—");
export const fmt = (n: number | null | undefined) => (n === null || n === undefined ? "—" : n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : String(n));
export const usd = (n: number | null | undefined) => (n === null || n === undefined ? "—" : `$${n.toFixed(n < 1 ? 3 : 2)}`);
export const ms = (n: number | null | undefined) => (n === null || n === undefined ? "—" : n < 1000 ? `${n}ms` : n < 60000 ? `${(n / 1000).toFixed(1)}s` : `${Math.floor(n / 60000)}m${Math.round((n % 60000) / 1000)}s`);
export const ago = (iso: string) => {
  const s = (Date.now() - Date.parse(iso)) / 1000;
  return s < 60 ? `${Math.floor(s)}s ago` : s < 3600 ? `${Math.floor(s / 60)}m ago` : s < 86400 ? `${Math.floor(s / 3600)}h ago` : new Date(iso).toLocaleDateString();
};
/** The inputs in one short line: paths, uploads as a count, frameworks by id. */
export const inputsLine = (inputs: string[]) => {
  const fw = inputs.filter((i) => i.startsWith("framework:")).map((i) => i.slice(10));
  const up = inputs.filter((i) => /\/parsentry\/uploads\//.test(i)).length;
  const rest = inputs.filter((i) => !i.startsWith("framework:") && !/\/parsentry\/uploads\//.test(i)).map((i) => i.replace(/^\/Users\/[^/]+/, "~"));
  return [...rest, up ? `${t("uploaded files")} (${up})` : "", fw.length ? fw.join(" · ") : ""].filter(Boolean).join("  ·  ");
};

/** A scan's name from its inputs: what is scanned, not the frameworks or upload folders. */
export const short = (inputs: string[]) => {
  const what = inputs.filter((i) => !i.startsWith("framework:"));
  const named = what.filter((i) => !/\/parsentry\/uploads\//.test(i));
  const list = (named.length ? named : what).map((i) => i.split("/").filter(Boolean).slice(-2).join("/"));
  return [list[0] ?? inputs[0] ?? "", list.length > 1 ? `+${list.length - 1}` : ""].filter(Boolean).join(" ");
};
// Stable colour per agent/task identity.
export const PALETTE = ["#d97706", "#2563eb", "#059669", "#7c3aed", "#db2777", "#0891b2", "#65a30d", "#dc2626"];
export const chip = (name: string) => {
  let x = 0;
  for (const c of name) x = (x * 31 + c.charCodeAt(0)) >>> 0;
  return h("span", { class: "chip", style: `--cc:${name === "model" ? "#d97706" : PALETTE[x % PALETTE.length]}` }, name);
};
export const table = (head: (string | [string, string])[], rows: Child[][]) =>
  h(
    "div",
    { class: "tbl-wrap" },
    h(
      "table",
      {},
      h("thead", {}, h("tr", {}, ...head.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))),
      h("tbody", {}, ...rows.map((r) => h("tr", {}, ...r.map((c) => (c instanceof HTMLTableCellElement ? c : h("td", {}, c)))))),
    ),
  );
export const num = (c: Child) => h("td", { class: "num" }, c);
/** An explanation kept out of the layout: shown on hover or keyboard focus of the mark. */
export const hint = (text: string) => {
  const pop = h("span", { class: "hint-pop", role: "tooltip" }, text);
  // Keep the explanation inside the window when the mark sits near its right edge.
  const fit = () => requestAnimationFrame(() => {
    pop.style.left = "0";
    const over = pop.getBoundingClientRect().right - (document.documentElement.clientWidth - 8);
    if (over > 0) pop.style.left = `${-over}px`;
  });
  return h("span", { class: "hint", tabindex: "0", "aria-label": text, onmouseenter: fit, onfocus: fit }, h("span", { class: "hint-i", "aria-hidden": "true" }, "?"), pop);
};

export const card = (title: Child, body: Child, action?: Child) =>
  h("div", { class: "card" }, h("div", { class: "card-h" }, h("h3", {}, title), action ?? null), body);

// ---- editors ----------------------------------------------------------------

// Monaco (src/public/editor.ts) is a separate bundle the server builds from npm and
// serves under /monaco/; it loads on the first editor. Until then, and in the static
// demo, a field is a plain input or textarea with the same keys.
export type EditorModule = typeof import("./editor");
export type CompletionItem = import("./editor").Item;
export let editorModule: Promise<EditorModule | null> | null = null;
export function loadEditor(): Promise<EditorModule | null> {
  if (STATIC) return Promise.resolve(null);
  editorModule ??= (async () => {
    document.head.append(h("link", { rel: "stylesheet", href: "/monaco/editor.css" }));
    const url = "/monaco/editor.js";
    return (await import(url)) as EditorModule;
  })().catch((e) => {
    console.warn("editor unavailable; using plain fields", e);
    return null;
  });
  return editorModule;
}
export let completions: { at: number; p: Promise<{ home: string; items: CompletionItem[] }> } | null = null;
export const completionSource = () => {
  if (!completions || Date.now() - completions.at > 60_000) completions = { at: Date.now(), p: api("/api/complete") };
  return completions.p;
};
export type Field = { el: HTMLElement; value(): string; setValue(v: string): void; focus(): void };
export const liveFields = new Set<{ dispose(): void; el: HTMLElement }>();
/** A scan-inputs field: one input per line, ⌘/Ctrl+Enter submits. */
export function field(o: { value?: string; placeholder?: string; onModEnter?: (v: string) => void; onChange?: (v: string) => void }): Field {
  const el = h("div", { class: "field" });
  const plain = h("textarea", { placeholder: o.placeholder ?? "", rows: "4" });
  plain.value = o.value ?? "";
  plain.addEventListener("keydown", (e) => {
    const k = e as KeyboardEvent;
    if (k.key !== "Enter" || k.isComposing) return;
    if (k.metaKey || k.ctrlKey) {
      e.preventDefault();
      o.onModEnter?.(plain.value);
    }
  });
  plain.addEventListener("input", () => o.onChange?.(plain.value));
  el.append(plain);
  let ed: import("./editor").Field | null = null;
  void loadEditor().then(async (m) => {
    // The field is placed in the page right after it is made; wait a frame for that.
    await new Promise((r) => requestAnimationFrame(r));
    if (!m || !el.isConnected) return;
    const focused = document.activeElement === plain;
    const host = h("div", { class: "monaco-host" });
    plain.replaceWith(host);
    ed = m.create(host, { ...o, value: plain.value, source: completionSource });
    liveFields.add({ dispose: () => ed?.dispose(), el });
    if (focused) ed.focus();
  });
  return {
    el,
    value: () => (ed ? ed.value() : plain.value),
    setValue: (v) => (ed ? ed.setValue(v) : (plain.value = v)),
    focus: () => (ed ? ed.focus() : plain.focus()),
  };
}
/** Free the editors of a page that is gone. */
export function disposeFields() {
  for (const f of liveFields) {
    if (!f.el.isConnected) {
      f.dispose();
      liveFields.delete(f);
    }
  }
}

/** Infinite scroll: `load` runs whenever `el` comes near the viewport, until it reports that nothing is left. */
export function onReach(el: Element, load: () => Promise<boolean>): void {
  let busy = false;
  const io = new IntersectionObserver(
    async (es) => {
      if (busy || !es.some((e) => e.isIntersecting)) return;
      busy = true;
      const more = await load().catch(() => false);
      busy = false;
      if (!more || !el.isConnected) return io.disconnect();
      // Still in view after a short page: keep going.
      io.unobserve(el);
      io.observe(el);
    },
    { rootMargin: "400px" },
  );
  io.observe(el);
}
