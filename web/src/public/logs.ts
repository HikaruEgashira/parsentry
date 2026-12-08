import { type Run, type Scan, type Task } from "./types";
import { t } from "./i18n";
import { STATIC, ago, api, app, badge, card, chip, cleanup, crumbs, fmt, h, hint, ms, num, short, table, usd, setCleanup } from "./core";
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

/** The sandbox log: every connection an agent opens and every access the sandbox refuses, live. */
export async function guardLog(): Promise<{ el: Node; stop: () => void }> {
  const rows = (await api<Guard[]>(`/api/sandbox?limit=${MAX_GUARD_ROWS}`).catch(() => null)) ?? [];
  const row = (g: Guard) =>
    h(
      "tr",
      {},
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
  });
  return { el, stop: () => es.close() };
}

// ---- records ------------------------------------------------------------------

export async function recordsPage() {
  crumbs.replaceChildren(h("b", {}, t("Records")));
  const runs = await api<Run[]>("/api/runs").catch((x) => (fail(x), null));
  if (!runs) return;
  const name = (r: Run) => (r.inputs ? short(JSON.parse(r.inputs)) : (r.scan ?? ""));
  // Filters live in the URL so a filtered view can be linked and survives reloads.
  const q = currentQuery();
  const f = { q: q.get("q") ?? "", scan: q.get("scan") ?? "", phase: q.get("phase") ?? "", profile: q.get("profile") ?? "", model: q.get("model") ?? "", status: q.get("status") ?? "", since: q.get("since") ?? "", by: q.get("by") ?? "scan" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "scan")));
    history.replaceState(null, "", `/records${u.size ? `?${u}` : ""}`);
  };
  const SINCE: Record<string, number> = { "24h": 864e5, "7d": 7 * 864e5, "30d": 30 * 864e5 };
  const opts = (k: keyof Run | "name") => [...new Set(runs.map((r) => (k === "name" ? name(r) : String(r[k] ?? ""))).filter(Boolean))].sort();
  const select = (key: "scan" | "phase" | "profile" | "model" | "status", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  const search = h("input", { type: "search", placeholder: t("Search scan, task, model, error"), value: f.q, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => ((f.q = search.value), draw()));
  const since = h("select", { onchange: () => ((f.since = since.value), draw()) }, ...[["", t("All time")], ["24h", "24h"], ["7d", "7d"], ["30d", "30d"]].map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
  since.value = f.since;
  const scans = [...new Map(runs.filter((r) => r.scan).map((r) => [r.scan!, name(r)])).entries()].sort((a, b) => a[1].localeCompare(b[1]));
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("scan", t("Scan"), scans),
    select("phase", t("Phase"), opts("phase").map((v) => [v, t(v)])),
    select("profile", t("Profile"), opts("profile").map((v) => [v, v])),
    select("model", t("Model"), opts("model").map((v) => [v, v])),
    select("status", t("Status"), opts("status").map((v) => [v, t(v)])),
    since,
  );
  const wrap = h("div");
  const open = new Set<string>();
  const draw = () => {
    sync();
    const now = Date.now();
    const needle = f.q.trim().toLowerCase();
    const rows = runs.filter(
      (r) =>
        (!f.scan || r.scan === f.scan) &&
        (!f.phase || r.phase === f.phase) &&
        (!f.profile || r.profile === f.profile) &&
        (!f.model || r.model === f.model) &&
        (!f.status || r.status === f.status) &&
        (!f.since || now - Date.parse(r.started) <= SINCE[f.since]) &&
        (!needle || [name(r), r.scan, r.task, r.phase, r.profile, r.model, r.error].some((x) => x?.toLowerCase().includes(needle))),
    );
    const sum = (xs: Run[], k: (r: Run) => number) => xs.reduce((a, r) => a + k(r), 0);
    // One table: group rows carry the group's totals in the same columns as the runs under them,
    // and the footer carries the totals of everything the filters let through.
    const totals = (xs: Run[]) => {
      const failed = xs.filter((r) => r.status !== "ok").length;
      const lat = xs.filter((r) => r.latency_ms);
      return [
        // Succeeded out of all, green when every run succeeded; otherwise the failures out of all, red.
        failed ? h("span", { class: "badge t-err" }, `${failed}/${xs.length}`) : h("span", { class: "badge t-ok" }, `${xs.length}/${xs.length}`),
        num(lat.length ? ms(Math.round(sum(lat, (r) => r.latency_ms ?? 0) / lat.length)) : "—"),
        num(fmt(sum(xs, (r) => r.input_tokens))),
        num(fmt(sum(xs, (r) => r.output_tokens))),
        num(fmt(sum(xs, (r) => r.cache_read + r.cache_write))),
        num(usd(sum(xs, (r) => r.cost_usd ?? 0))),
      ];
    };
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
    const key = (r: Run) => (f.by === "scan" ? (r.scan ?? "") : f.by === "day" ? r.started.slice(0, 10) : f.by === "phase" ? r.phase : f.by === "profile" ? r.profile : (r.model ?? "—"));
    const label = (k: string, xs: Run[]) => (f.by === "scan" ? (k ? h("a", { href: `/scans/${encodeURIComponent(k)}`, onclick: (e: Event) => e.stopPropagation() }, name(xs[0])) : "—") : f.by === "phase" ? t(k) : k);
    const body = h("tbody");
    if (f.by === "none") body.append(...rows.slice(0, 500).map(runRow));
    else {
      const groups = new Map<string, Run[]>();
      for (const r of rows) groups.set(key(r), [...(groups.get(key(r)) ?? []), r]);
      const ordered = [...groups.entries()].sort((a, b) => (f.by === "day" || f.by === "scan" ? b[1][0].started.localeCompare(a[1][0].started) : sum(b[1], (r) => r.cost_usd ?? 0) - sum(a[1], (r) => r.cost_usd ?? 0)));
      for (const [k, xs] of ordered) {
        const isOpen = open.has(k);
        const tr = h(
          "tr",
          { class: "grow", onclick: () => (isOpen ? open.delete(k) : open.add(k), draw()) },
          h("td", { colspan: "5" }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, label(k, xs))),
          h("td", {}, totals(xs)[0]),
          ...totals(xs).slice(1),
        );
        body.append(tr, ...(isOpen ? xs.map(runRow) : []));
      }
    }
    const foot = h("tfoot", {}, h("tr", {}, h("td", { colspan: "5" }, h("b", {}, t("Total"))), h("td", {}, totals(rows)[0]), ...totals(rows).slice(1)));
    const grouping = h("div", { class: "seg" }, ...["scan", "model", "phase", "profile", "day", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    wrap.replaceChildren(
      h("div", { class: "records-bar" }, grouping),
      rows.length
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, foot))
        : h("div", { class: "empty" }, runs.length ? t("No runs match.") : t("No harness runs yet.")),
    );
  };
  app.replaceChildren(h("h1", {}, t("Records")), controls, wrap);
  draw();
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
