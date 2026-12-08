import { type Run, type Scan, type Task } from "./types";
import { t } from "./i18n";
import { STATIC, onReach, ago, api, app, badge, card, chip, cleanup, crumbs, fmt, h, hint, ms, num, short, table, usd, setCleanup } from "./core";
import { every } from "./discovery";
import { currentQuery, fail } from "./app";

// ---- sandbox -----------------------------------------------------------------

/** A sandbox guard row from /api/sandbox. Bytes are null when they were not measured. */
export type Guard = { seq: number; scan: string; task: string | null; run: number | null; ts: string; guard: "net" | "fs" | "honeytoken"; decision: "allow" | "deny"; op: string | null; target: string; via: string | null; reason: string | null; bytes_up: number | null; bytes_down: number | null };
export const bytes = (n: number | null) => (n === null ? "" : n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
/** One guard row in a session transcript: `allow api.anthropic.com:443`, `deny write /etc/x`. */
export function guardLine(summary: string): Node {
  const [decision, ...rest] = summary.split(" ");
  return h("div", { class: "guard-line mono" }, badge(decision === "allow" ? "allow" : "deny"), h("span", {}, rest.join(" ")));
}
export const MAX_GUARD_ROWS = 5000;
const GUARD_PAGE = 100;

/** The sandbox log: every connection an agent opens and every access the sandbox refuses, live. */
export async function guardLog(): Promise<{ el: Node; stop: () => void }> {
  const rows = (await api<Guard[]>(`/api/sandbox?limit=${STATIC ? MAX_GUARD_ROWS : GUARD_PAGE}`).catch(() => null)) ?? [];
  const row = (g: Guard) =>
    h(
      "tr",
      { "data-seq": String(g.seq) },
      h("td", { class: "mono nowrap", title: g.ts }, g.ts.slice(5, 19).replace("T", " ")),
      h("td", {}, h("a", { href: `/scans/${encodeURIComponent(g.scan)}?tab=sessions` }, g.scan)),
      h("td", {}, g.task ? chip(g.task) : ""),
      h("td", {}, t(g.guard === "fs" ? "File" : g.guard === "honeytoken" ? "Honeytoken" : "Network")),
      h("td", {}, badge(g.decision)),
      h("td", { class: "mono" }, g.op ? `${g.op} ${g.target}` : g.target),
      num(bytes(g.bytes_up)),
      num(bytes(g.bytes_down)),
    );
  const body = h("tbody", {}, ...rows.map(row));
  const empty = h("div", { class: "empty" }, t("No sandbox events yet."));
  empty.hidden = rows.length > 0;
  const el = h(
    "section",
    { id: "logs" },
    h("h2", { class: "section-h" }, t("Logs"), " ", hint(`${t("Every agent run executes inside sandbox-runtime. Each connection it opens and each file access the sandbox refuses is listed here as it happens, newest first; bytes are counted when a connection closes.")} ${t("A honeytoken row means an agent read a decoy secret planted outside its task. Its run was stopped at once and the task failed.")}`)),
    h(
      "div",
      { class: "tbl-wrap" },
      h(
        "table",
        { class: "sandbox-log" },
        h("thead", {}, h("tr", {}, ...[t("Time"), t("Scan"), t("Task"), t("Kind"), t("Decision"), t("Target")].map((c) => h("th", {}, c)), h("th", { class: "num" }, t("Sent")), h("th", { class: "num" }, t("Received")))),
        body,
      ),
    ),
    empty,
  );
  if (STATIC) return { el, stop: () => {} };
  // Older rows one page at a time as the end of the log scrolls into view.
  let oldest = rows.at(-1)?.seq ?? 0;
  if (rows.length >= GUARD_PAGE) {
    const end = h("div", { class: "sub", style: "padding:8px 0" }, t("Loading…"));
    el.append(end);
    onReach(end, async () => {
      const page = (await api<Guard[]>(`/api/sandbox?limit=${GUARD_PAGE}&before=${oldest}`).catch(() => null)) ?? [];
      for (const g of page) if (!seen.has(g.seq)) (seen.add(g.seq), body.append(row(g)));
      oldest = page.at(-1)?.seq ?? oldest;
      if (page.length < GUARD_PAGE) end.remove();
      return page.length >= GUARD_PAGE;
    });
  }
  // Live: tail every scan's guard rows; newest on top, the DOM capped.
  const seen = new Set(rows.map((r) => r.seq));
  const es = new EventSource(`/api/sandbox/stream?since=${rows[0]?.seq ?? 0}`);
  es.addEventListener("activity", (e) => {
    const g = JSON.parse((e as MessageEvent).data) as Guard;
    if (seen.has(g.seq)) return;
    seen.add(g.seq);
    body.prepend(row(g));
    empty.hidden = true;
    while (body.childElementCount > MAX_GUARD_ROWS) body.lastElementChild?.remove();
    oldest = Number((body.lastElementChild as HTMLElement | null)?.dataset.seq) || oldest;
  });
  return { el, stop: () => es.close() };
}

// ---- records ------------------------------------------------------------------

/** Totals of a set of runs, computed by the server (/api/runs/summary). */
type RunAgg = { key?: string; inputs?: string | null; n: number; failed: number; latency_ms: number | null; input_tokens: number; output_tokens: number; cache: number; cost_usd: number; last: string | null };
type RunSummary = { total: RunAgg; groups: RunAgg[]; facets: { scans: { id: string; inputs: string | null }[]; phase: string[]; profile: string[]; model: string[]; status: string[] } };
const RUN_PAGE = 100;

export async function recordsPage() {
  crumbs.replaceChildren(h("b", {}, t("Records")));
  const nameOf = (inputs: string | null | undefined, scan: string | null | undefined) => (inputs ? short(JSON.parse(inputs)) : (scan ?? ""));
  const name = (r: Run) => nameOf(r.inputs, r.scan);
  // Filters live in the URL so a filtered view can be linked and survives reloads.
  const q = currentQuery();
  const f = { q: q.get("q") ?? "", scan: q.get("scan") ?? "", phase: q.get("phase") ?? "", profile: q.get("profile") ?? "", model: q.get("model") ?? "", status: q.get("status") ?? "", since: q.get("since") ?? "", by: q.get("by") ?? "scan" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "scan")));
    history.replaceState(null, "", `/records${u.size ? `?${u}` : ""}`);
  };
  const SINCE: Record<string, number> = { "24h": 864e5, "7d": 7 * 864e5, "30d": 30 * 864e5 };
  /** The query string the server filters by; `extra` adds paging and the group. */
  const query = (extra: Record<string, string> = {}) => {
    const u = new URLSearchParams();
    for (const k of ["q", "scan", "phase", "profile", "model", "status"] as const) if (f[k]) u.set(k, f[k]);
    if (f.since) u.set("since", new Date(Date.now() - SINCE[f.since]).toISOString().slice(0, 19) + "Z");
    u.set("by", f.by === "none" ? "" : f.by);
    for (const [k, v] of Object.entries(extra)) u.set(k, v);
    return u.toString();
  };
  const first = await api<RunSummary>(`/api/runs/summary?${query()}`).catch((x) => (fail(x), null));
  if (!first) return;
  const facets = first.facets;
  const select = (key: "scan" | "phase" | "profile" | "model" | "status", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  const search = h("input", { type: "search", placeholder: t("Search scan, task, model, error"), value: f.q, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  let typing: ReturnType<typeof setTimeout> | undefined;
  search.addEventListener("input", () => (clearTimeout(typing), (typing = setTimeout(() => ((f.q = search.value), draw()), 250))));
  const since = h("select", { onchange: () => ((f.since = since.value), draw()) }, ...[["", t("All time")], ["24h", "24h"], ["7d", "7d"], ["30d", "30d"]].map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
  since.value = f.since;
  const scans = facets.scans.map((s): [string, string] => [s.id, nameOf(s.inputs, s.id)]).sort((a, b) => a[1].localeCompare(b[1]));
  // The static demo has one snapshot of the runs, so it offers no filters.
  const controls = STATIC
    ? null
    : h(
        "div",
        { class: "filters" },
        search,
        select("scan", t("Scan"), scans),
        select("phase", t("Phase"), facets.phase.map((v) => [v, t(v)])),
        select("profile", t("Profile"), facets.profile.map((v) => [v, v])),
        select("model", t("Model"), facets.model.map((v) => [v, v])),
        select("status", t("Status"), facets.status.map((v) => [v, t(v)])),
        since,
      );
  const wrap = h("div");
  const open = new Set<string>();
  // Runs already fetched per group ("" for the ungrouped list), and whether more remain.
  const loaded = new Map<string, { runs: Run[]; done: boolean }>();
  const keyOf = (r: Run) => (f.by === "scan" ? (r.scan ?? "") : f.by === "day" ? r.started.slice(0, 10) : f.by === "phase" ? r.phase : f.by === "profile" ? r.profile : f.by === "model" ? (r.model ?? "") : "");
  const fetchPage = async (k: string) => {
    const cur = loaded.get(k) ?? { runs: [], done: false };
    const extra: Record<string, string> = { limit: String(RUN_PAGE) };
    if (f.by !== "none") extra.group = k;
    if (cur.runs.length) extra.before = String(cur.runs.at(-1)!.id);
    const page = ((await api<Run[]>(`/api/runs?${query(extra)}`).catch(() => [])) ?? []).filter((r) => f.by === "none" || keyOf(r) === k);
    loaded.set(k, { runs: [...cur.runs, ...page], done: STATIC || page.length < RUN_PAGE });
  };
  // One table: group rows carry the group's totals in the same columns as the runs under them,
  // and the footer carries the totals of everything the filters let through.
  const totals = (a: RunAgg) => [
    // Succeeded out of all, green when every run succeeded; otherwise the failures out of all, red.
    a.failed ? h("span", { class: "badge t-err" }, `${a.failed}/${a.n}`) : h("span", { class: "badge t-ok" }, `${a.n}/${a.n}`),
    num(a.latency_ms ? ms(Math.round(a.latency_ms)) : "—"),
    num(fmt(a.input_tokens ?? 0)),
    num(fmt(a.output_tokens ?? 0)),
    num(fmt(a.cache ?? 0)),
    num(usd(a.cost_usd ?? 0)),
  ];
  const cols = [t("When"), t("Scan"), t("Task"), t("Profile"), t("Model"), t("Status"), [t("Latency"), "num"], [t("In"), "num"], [t("Out"), "num"], [t("Cache"), "num"], [t("Cost"), "num"]] as (string | [string, string])[];
  const runRow = (r: Run) =>
    h(
      "tr",
      {},
      h("td", { class: "nowrap", title: r.started }, ago(r.started)),
      h("td", {}, r.scan ? h("a", { href: `/scans/${encodeURIComponent(r.scan)}` }, name(r)) : "—"),
      h("td", {}, chip(r.task)),
      h("td", {}, chip(r.profile)),
      h("td", { class: "mono nowrap" }, r.model ?? "—"),
      h("td", { title: r.error ?? "" }, badge(r.status)),
      num(ms(r.latency_ms)),
      num(fmt(r.input_tokens)),
      num(fmt(r.output_tokens)),
      num(fmt(r.cache_read + r.cache_write)),
      num(usd(r.cost_usd)),
    );
  /** A group's (or the list's) loaded runs, then a row to load the next page. */
  const runsOf = (k: string): Node[] => {
    const l = loaded.get(k);
    if (!l) return [h("tr", {}, h("td", { colspan: "11", class: "sub" }, t("Loading…")))];
    if (l.done) return l.runs.map(runRow);
    // The next page loads when this row scrolls into view.
    const end = h("tr", {}, h("td", { colspan: "11", class: "sub" }, t("Loading…")));
    let shown = l.runs.length;
    onReach(end, async () => {
      await fetchPage(k);
      const now = loaded.get(k)!;
      end.before(...now.runs.slice(shown).map(runRow));
      shown = now.runs.length;
      if (now.done) end.remove();
      return !now.done;
    });
    return [...l.runs.map(runRow), end];
  };
  const label = (g: RunAgg) => {
    const k = g.key ?? "";
    return f.by === "scan" ? (k ? h("a", { href: `/scans/${encodeURIComponent(k)}`, onclick: (e: Event) => e.stopPropagation() }, nameOf(g.inputs, k)) : "—") : f.by === "phase" ? t(k) : k || "—";
  };
  let sum = first;
  const render = () => {
    const body = h("tbody");
    if (f.by === "none") body.append(...runsOf(""));
    else
      for (const g of sum.groups) {
        const k = g.key ?? "";
        const isOpen = open.has(k);
        const toggle = async () => {
          if (isOpen) open.delete(k);
          else {
            open.add(k);
            if (!loaded.has(k)) {
              render();
              await fetchPage(k);
            }
          }
          render();
        };
        body.append(
          h("tr", { class: "grow", onclick: toggle }, h("td", { colspan: "5" }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, label(g))), h("td", {}, totals(g)[0]), ...totals(g).slice(1)),
          ...(isOpen ? runsOf(k) : []),
        );
      }
    const foot = h("tfoot", {}, h("tr", {}, h("td", { colspan: "5" }, h("b", {}, t("Total"))), h("td", {}, totals(sum.total)[0]), ...totals(sum.total).slice(1)));
    const grouping = h("div", { class: "seg" }, ...["scan", "model", "phase", "profile", "day", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), draw()) }, t(k === "none" ? "No grouping" : k))));
    wrap.replaceChildren(
      h("div", { class: "records-bar" }, grouping),
      sum.total?.n
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, foot))
        : h("div", { class: "empty" }, facets.status.length ? t("No runs match.") : t("No harness runs yet.")),
    );
  };
  let seq = 0;
  const draw = async (initial = false) => {
    sync();
    open.clear();
    loaded.clear();
    const mine = ++seq;
    if (!initial) {
      const next = await api<RunSummary>(`/api/runs/summary?${query()}`).catch(() => null);
      if (mine !== seq || !next) return;
      sum = next;
    }
    if (f.by === "none") await fetchPage("");
    if (mine === seq) render();
  };
  app.replaceChildren(h("h1", {}, t("Records")), ...(controls ? [controls] : []), wrap);
  await draw(true);
}

// ---- harness ------------------------------------------------------------------

export async function harnessPage() {
  crumbs.replaceChildren(h("b", {}, t("Harness")));
  const hs = await api<any>("/api/harness").catch((x) => (fail(x), null));
  if (!hs) return;
  const health = new Map<string, any>((hs.health ?? []).map((x: any) => [x.profile, x]));
  const log = await guardLog();
  setCleanup(log.stop);
  app.replaceChildren(
    h("h1", {}, t("Harness"), " ", hint(`${hs.configured ? `Profiles from ${hs.config}` : `Detected on PATH. Override with ${hs.config}`} · language: ${hs.language ?? "en"}`)),
    h(
      "div",
      { class: "grid" },
      card(
        t("Profiles"),
        (hs.profiles ?? []).length
          ? table(
              [t("Profile"), [t("Priority"), "num"], [t("Max concurrent"), "num"], t("Health"), t("Command")],
              hs.profiles.map((p: any) => {
                const x = health.get(p.name);
                const tripped = x && x.open_until > hs.now;
                return [
                  chip(p.name),
                  num(p.priority),
                  num(p.max_concurrent),
                  h("span", { title: x?.last_error ?? "" }, badge(tripped ? "failover" : "ok"), tripped ? h("span", { class: "sub" }, ` until ${new Date(x.open_until * 1000).toLocaleTimeString()}`) : x?.fails ? h("span", { class: "sub" }, ` ${x.fails} recent failures`) : ""),
                  h("div", {}, h("code", {}, p.command), hs.warnings?.[p.name] ? h("div", { class: "sub" }, hs.warnings[p.name]) : ""),
                ];
              }),
            )
          : h("div", { class: "empty" }, t("No harness found. Install Claude Code or Codex CLI.")),
      ),
      card(
        t("Usage by profile and model"),
        (hs.usage ?? []).length
          ? table(
              [t("Profile"), t("Model"), [t("Runs"), "num"], [t("OK"), "num"], ["Failed", "num"], [t("Avg latency"), "num"], [t("In"), "num"], [t("Out"), "num"], [t("Cache read"), "num"], [t("Cost"), "num"]],
              hs.usage.map((u: any) => [chip(u.profile), h("span", { class: "mono" }, u.model ?? "—"), num(u.runs), num(u.ok), num(u.failed), num(ms(Math.round(u.avg_latency_ms ?? 0))), num(fmt(u.input_tokens)), num(fmt(u.output_tokens)), num(fmt(u.cache_read)), num(usd(u.cost_usd))]),
            )
          : h("div", { class: "empty" }, t("No runs yet.")),
      ),
      card(
        "harness.yaml",
        h("div", { class: "card-b" }, h("pre", {}, `language: ja        # en | ja: agent-written text and reports\nprofiles:\n  - name: claude\n    agent: claude\n    priority: 0\n    max_concurrent: 4\n  - name: codex\n    agent: codex\n    priority: 1\n    max_concurrent: 2\negress:             # hosts agents may reach besides their model API\n  - status.example.com:443`)),
        hint(t("Lower priority runs first. A run that fails before its first tool call fails over to the next profile; auth or quota errors trip the profile for 1m → 5m → 30m.")),
      ),
    ),
    log.el,
  );
  if (location.hash === "#logs") document.getElementById("logs")?.scrollIntoView();
}
