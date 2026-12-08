import { FONT, fold, layout, radius, shortLabel, type Graph as Onto, type Unit } from "./ontology";
import { type Run } from "./types";
import { t } from "./i18n";
import { type Child, STATIC, ago, api, app, badge, card, cleanup, crumbs, field, h, hint, num, table, setCleanup } from "./core";
import { type ActiveTarget, activeSection } from "./active";
import { currentPath, currentQuery, fail, navigate, route } from "./app";

// ---- discovery ----------------------------------------------------------------

export type Draft = { id: string; title: string; inputs: string[]; source: string; score: number; signals: Record<string, string[]>; reason: string; status: string; scan: string | null; updated: string; scope?: string | null };

export type ScopeRow = { id: string; kind: string; value: string; last_discovered: string | null; candidates: number };
export type Scopes = { config?: string; configured?: boolean; interval?: number; text?: string; scopes: ScopeRow[]; error?: string };
export type Hit = { title: string; inputs: string[]; source: string; score: number; signals: Record<string, string[]>; reason: string };

/** A scope as written in scopes.yaml. */
export const scopeText = (s: { kind: string; value: string }) => `${s.kind}: ${s.value}`;
export const every = (sec?: number) => (!sec ? "6h" : sec % 86400 === 0 ? `${sec / 86400}d` : sec % 3600 === 0 ? `${sec / 3600}h` : `${Math.round(sec / 60)}m`);
export let discoveryQuery = "";

/** Scopes, read-only: they are edited in scopes.yaml, like harness.yaml. */
export function scopesCard(sc: Scopes, compact = false) {
  const rows = sc.scopes.map((s) => [
    h("span", { class: "badge plain" }, s.kind),
    h("span", { class: "mono" }, s.value),
    ...(compact ? [] : [num(s.candidates || "—"), h("span", { class: "sub" }, s.last_discovered ? ago(s.last_discovered) : t("not yet"))]),
  ]);
  const file = h("details", { class: "yaml" }, h("summary", { class: "sub" }, sc.configured ? sc.config ?? "scopes.yaml" : `${t("Defaults in force; write them to edit:")} parsentry scope init`), h("pre", {}, sc.text ?? ""));
  return card(
    h("span", {}, `${sc.scopes.length} ${t("Scopes")} `, hint(`${t("Edit scopes.yaml to change what is discovered. New or changed scopes are discovered at once, every scope again every")} ${every(sc.interval)}.`)),
    h(
      "div",
      {},
      sc.error ? h("p", { class: "err-msg card-b", style: "margin:0" }, sc.error) : "",
      rows.length
        ? table(compact ? [t("Kind"), t("Scope")] : [t("Kind"), t("Scope"), [t("Candidates"), "num"], t("Discovered")], rows)
        : h("div", { class: "empty" }, t("No scopes. Add them to scopes.yaml.")),
      h(
        "div",
        { class: "card-b", style: "border-top:1px solid var(--border);display:grid;gap:6px" },
        file,
      ),
    ),
    compact ? h("a", { href: "/discovery", class: "sub" }, `${t("Discovery")} →`) : undefined,
  );
}

export async function discoveryPage() {
  crumbs.replaceChildren(h("b", {}, t("Discovery")));
  const [drafts, sc] = await Promise.all([api<Draft[]>("/api/drafts"), api<Scopes>("/api/scopes").catch((x) => ({ scopes: [], error: String((x as Error).message) }) as Scopes)]).catch(
    (x) => (fail(x), [null, null] as const),
  );
  if (!drafts || !sc) return;
  const last = await api<DiscoverReport | null>("/api/discover/last").catch(() => null);
  const scopeById = new Map(sc.scopes.map((s) => [s.id, s]));
  const err = h("p", { class: "err-msg" });
  const alertErr = (x: unknown) => (err.textContent = String((x as Error).message ?? x));

  // Discovery runs in the background; re-render when it has written its report.
  const run = h("button", { class: "btn outline sm", onclick: async () => {
    err.textContent = "";
    run.disabled = true;
    run.textContent = t("Discovering…");
    await api("/api/discover", { method: "POST" }).catch(alertErr);
    const before = last?.at;
    const timer = setInterval(async () => {
      const r = await api<DiscoverReport | null>("/api/discover/last").catch(() => null);
      if (r && r.at !== before) {
        clearInterval(timer);
        if (currentPath() === "/discovery") route();
      }
    }, 2000);
    setCleanup(() => clearInterval(timer));
  } }, t("Run discovery"));

  const startWith = async (inputs: string[], btn: HTMLButtonElement, draft?: string, active: ActiveTarget[] = []) => {
    btn.disabled = true;
    err.textContent = "";
    const r = await api<{ id: string }>(draft ? `/api/drafts/${draft}/start` : "/api/scans", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ inputs, active }) }).catch((x) => (alertErr(x), null));
    btn.disabled = false;
    if (r) setTimeout(() => navigate(`/scans/${encodeURIComponent(r.id)}`), 600);
  };

  let frameworks: { id: string; title: string }[] | null = null;
  /** Edit a candidate's inputs (one per line, with completion; frameworks as chips) and start the scan. */
  const editor = (title: string, inputs: string[], row: HTMLElement, draft?: string) => {
    const chosen = new Set(inputs.filter((i) => i.startsWith("framework:")).map((i) => i.slice(10)));
    const chips = h("div", { style: "display:flex;gap:4px;flex-wrap:wrap" });
    const drawChips = () =>
      chips.replaceChildren(
        ...(frameworks ?? []).map((f) =>
          h("button", { class: `btn sm ${chosen.has(f.id) ? "" : "outline"}`, title: f.title, onclick: () => (chosen.has(f.id) ? chosen.delete(f.id) : chosen.add(f.id), drawChips()) }, f.id),
        ),
      );
    if (frameworks) drawChips();
    else api<{ id: string; title: string }[]>("/api/frameworks").then((fs) => ((frameworks = fs), drawChips())).catch(() => {});
    const lines = () => paths.value().split("\n").map((x) => x.trim()).filter(Boolean);
    const act = activeSection(() => lines());
    const start = () => startWith([...lines(), ...[...chosen].map((f) => `framework:${f}`)], go, draft, act.selected());
    const paths = field({ value: inputs.filter((i) => !i.startsWith("framework:")).join("\n"), onModEnter: start });
    const go = h("button", { class: "btn sm", onclick: start }, t("Start scan"));
    row.replaceChildren(
      h(
        "td",
        { colspan: "7" },
        h(
          "div",
          { style: "display:grid;gap:8px" },
          h("b", {}, title, " ", hint(t("Inputs, one per line: paths, owner/repo, url:<URL>. ⌘Enter starts the scan."))),
          paths.el,
          chips,
          act.el,
          h("div", { style: "display:flex;gap:6px" }, go, h("button", { class: "btn outline sm", onclick: () => route() }, t("Cancel"))),
        ),
      ),
    );
    setTimeout(() => paths.focus(), 50);
  };
  const actions = (title: string, inputs: string[], draft?: string) => {
    const startBtn: HTMLButtonElement = h("button", { class: "btn sm", onclick: () => startWith(inputs, startBtn, draft) }, t("Start"));
    return h(
      "span",
      { style: "display:flex;gap:6px" },
      startBtn,
      h("button", { class: "btn outline sm", onclick: (e: Event) => editor(title, inputs, (e.currentTarget as HTMLElement).closest("tr")!, draft) }, t("Edit")),
      draft
        ? h("button", { class: "btn outline sm", onclick: async () => {
            await api(`/api/drafts/${draft}/dismiss`, { method: "POST" }).catch(() => {});
            route();
          } }, t("Dismiss"))
        : "",
    );
  };

  const signals = (s: Record<string, string[]>) => h("div", { style: "display:flex;gap:4px;flex-wrap:wrap" }, ...Object.entries(s).map(([k, v]) => h("span", { class: "badge plain", title: v.join("\n") }, `${k} ${v.length}`)));

  // One table like the records page: filters on top, group rows carrying their totals.
  const q0 = currentQuery();
  const f = { source: q0.get("source") ?? "", status: q0.get("status") ?? "draft", signal: q0.get("signal") ?? "", by: q0.get("by") ?? "scope", view: q0.get("view") ?? "table" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "scope") && !(k === "status" && v === "draft") && !(k === "view" && v === "table")));
    if (discoveryQuery) u.set("q", discoveryQuery);
    history.replaceState(null, "", `/discovery${u.size ? `?${u}` : ""}`);
  };
  if (q0.get("q")) discoveryQuery = q0.get("q")!;
  const matches = (d: { title: string; source: string; reason: string; inputs: string[]; signals: Record<string, string[]>; scope?: string | null }, q: string) => {
    const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
    const scope = d.scope ? scopeById.get(d.scope) : undefined;
    const hay = [d.title, d.source, d.reason, ...d.inputs, ...d.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")), ...Object.keys(d.signals), ...Object.values(d.signals).flat(), scope ? scopeText(scope) : ""].join(" ").toLowerCase();
    return terms.every((x) => hay.includes(x));
  };
  const select = (key: "source" | "status" | "signal", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  // Signals as one quiet line; each name shows its evidence on hover.
  const sigText = (sg: Record<string, string[]>) =>
    h("span", {}, ...Object.entries(sg).flatMap(([k, v], i) => [i ? " · " : "", h("span", { title: v.join("\n") }, `${k} ${v.length}`)]));
  const uniq = (xs: string[]) => [...new Set(xs.filter(Boolean))].sort();
  const cols = [t("Candidate"), t("Source"), t("Signals"), [t("Score"), "num"], t("Status"), t("Updated"), ""] as (string | [string, string])[];
  const candRow = (d: Draft) => {
    const scope = d.scope ? scopeById.get(d.scope) : undefined;
    return h(
      "tr",
      {},
      h("td", {}, h("b", {}, d.title), h("div", { class: "mono", style: "font-size:12px" }, d.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" ")), scope && f.by !== "scope" ? h("div", { style: "font-size:12px" }, scopeText(scope)) : ""),
      h("td", {}, h("span", { class: "badge plain" }, t(d.source))),
      h("td", { class: "signals" }, sigText(d.signals)),
      num(h("b", {}, d.score)),
      h("td", {}, d.status === "started" && d.scan ? h("a", { href: `/scans/${encodeURIComponent(d.scan)}` }, badge("started")) : badge(d.status)),
      h("td", { class: "nowrap", title: d.updated }, ago(d.updated)),
      h("td", { class: "nowrap" }, d.status === "draft" && !STATIC ? actions(d.title, d.inputs, d.id) : ""),
    );
  };
  const hitRow = (c: Hit) =>
    h(
      "tr",
      {},
      h("td", {}, h("b", {}, c.title), h("div", { class: "mono", style: "font-size:12px" }, c.inputs.join(" "))),
      h("td", {}, h("span", { class: "badge plain" }, t(c.source))),
      h("td", { class: "signals" }, sigText(c.signals)),
      num(h("b", {}, c.score)),
      h("td", {}, badge("not saved")),
      h("td", {}, ""),
      h("td", { class: "nowrap" }, actions(c.title, c.inputs)),
    );
  let hits: Hit[] | null = null;
  let hitsFor = "";
  let searching = false;
  const open = new Set<string>();
  const wrap = h("div");
  const viewSeg = () => h("div", { class: "seg" }, ...["table", "graph"].map((k) => h("button", { class: k === f.view ? "on" : "", onclick: () => ((f.view = k), draw()) }, t(k))));

  // The graph: the ontology folded into units; a node, a folded group or a tag is a scan range.
  let onto: Onto | null = null;
  const toggled = new Set<string>();
  let picked: { kind: "unit" | "tag"; id: string } | null = null;
  let view: { k: number; x: number; y: number } | null = null;
  let graphH = 0;
  const drawGraph = async () => {
    if (!onto) onto = await api<Onto>("/api/graph").catch(() => ({ nodes: [], edges: [], groups: [] }));
    const g = onto;
    const q = discoveryQuery.toLowerCase();
    const { units, links } = fold(g, toggled);
    const { width, height } = layout(units, links, Math.max(0.8, (wrap.clientWidth || innerWidth - 300) / (graphH || Math.max(320, innerHeight - 420))));
    const NS = "http://www.w3.org/2000/svg";
    const el = (tag: string, attrs: Record<string, string | number>, ...kids: (Node | string)[]) => {
      const n = document.createElementNS(NS, tag);
      for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
      n.append(...kids);
      return n;
    };
    const tagGroup = picked?.kind === "tag" ? g.groups.find((x) => x.id === picked!.id) : undefined;
    const inTag = (u: Unit) => !!tagGroup && u.entities.some((e) => tagGroup.members.includes(e.id));
    const isPicked = (u: Unit) => (picked?.kind === "unit" && picked.id === u.id) || inTag(u);
    const hit = (u: Unit) => !q || [u.label, ...u.entities.flatMap((e) => [e.name, e.type, e.source, ...e.tags])].join(" ").toLowerCase().includes(q);
    const pos = new Map(units.map((u) => [u.id, u]));
    // The type is the mark's shape: org a square, repository a circle, domain a diamond, others a triangle.
    const mark = (u: Unit, r: number) =>
      u.folded || u.type === "repository"
        ? el("circle", { r })
        : u.type === "org"
          ? el("rect", { x: -r, y: -r, width: 2 * r, height: 2 * r, rx: 1.5 })
          : u.type === "domain"
            ? el("path", { d: `M0 ${-r * 1.3}L${r * 1.3} 0L0 ${r * 1.3}L${-r * 1.3} 0Z` })
            : el("path", { d: `M0 ${-r * 1.2}L${r * 1.1} ${r * 0.8}L${-r * 1.1} ${r * 0.8}Z` });
    const world = el(
      "g",
      {},
      ...links.map((l) =>
        el("line", { x1: pos.get(l.a)!.x, y1: pos.get(l.a)!.y, x2: pos.get(l.b)!.x, y2: pos.get(l.b)!.y, class: l.rels.every((r) => r.rel === "same-as") ? "same" : "" }, el("title", {}, l.rels.map((r) => `${r.rel} · ${r.source}: ${r.evidence}`).join("\n"))),
      ),
      ...units.map((u) => {
        const on = isPicked(u);
        const r = radius(u) + (on && !u.folded ? 2 : 0);
        const node = el(
          "g",
          { class: `onode t-${u.type}${u.folded ? " folded" : ""}${hit(u) ? "" : " faint"}${on ? " picked" : ""}`, transform: `translate(${u.x},${u.y})`, tabindex: 0 },
          el("title", {}, u.folded ? `${u.label}\n${u.entities.length} ${t("entities")}` : u.entities.map((e) => `${e.type} · ${e.source} · ${e.name}${e.tags.length ? ` · ${e.tags.join(", ")}` : ""}`).join("\n")),
          mark(u, r),
          ...(u.folded ? [el("text", { class: "count", y: 4, "text-anchor": "middle" }, String(new Set(u.entities.map((e) => e.id)).size))] : []),
          el("text", { x: radius(u) + 6, y: 4 }, shortLabel(u)),
        );
        // A folded group opens on click; any other unit becomes the selection.
        const act = () => {
          if (u.folded) (toggled.has(u.id) ? toggled.delete(u.id) : toggled.add(u.id)), (picked = null), (view = null);
          else picked = on && picked?.kind === "unit" ? null : { kind: "unit", id: u.id };
          draw();
        };
        node.addEventListener("click", () => !dragged && act());
        node.addEventListener("keydown", (e) => (e as KeyboardEvent).key === "Enter" && act());
        return node;
      }),
    );
    const svg = el("svg", { class: "ograph", role: "img", "aria-label": t("graph") }, world) as SVGSVGElement;
    // Fit to the viewport; the wheel zooms around the pointer and a drag pans.
    const apply = () => {
      world.setAttribute("transform", `translate(${view!.x},${view!.y}) scale(${view!.k})`);
    };
    const fit = () => {
      const w = svg.clientWidth || 800;
      const hh = svg.clientHeight || 600;
      // Never so small that labels drop under 11px; what does not fit is a drag away.
      const k = Math.max(11 / FONT, Math.min(1, (w - 32) / Math.max(1, width), (hh - 32) / Math.max(1, height)));
      view = { k, x: Math.max(16, (w - width * k) / 2), y: Math.max(16, (hh - height * k) / 2) };
      apply();
    };
    svg.addEventListener("wheel", (e) => {
      e.preventDefault();
      const rect = svg.getBoundingClientRect();
      const [px, py] = [e.clientX - rect.left, e.clientY - rect.top];
      const k = Math.max(0.2, Math.min(4, view!.k * Math.exp(-e.deltaY * 0.0015)));
      view = { k, x: px - ((px - view!.x) * k) / view!.k, y: py - ((py - view!.y) * k) / view!.k };
      apply();
    }, { passive: false });
    let drag: { x: number; y: number } | null = null;
    let dragged = false;
    svg.addEventListener("pointerdown", (e) => ((drag = { x: e.clientX, y: e.clientY }), (dragged = false)));
    svg.addEventListener("pointermove", (e) => {
      if (!drag || !view) return;
      const [mx, my] = [e.clientX - drag.x, e.clientY - drag.y];
      if (!dragged && Math.hypot(mx, my) < 4) return;
      if (!dragged) svg.setPointerCapture(e.pointerId);
      dragged = true;
      view = { ...view, x: view.x + mx, y: view.y + my };
      drag = { x: e.clientX, y: e.clientY };
      apply();
    });
    const end = () => (drag = null);
    svg.addEventListener("pointerup", end);
    svg.addEventListener("pointercancel", end);
    // The range the selection names, and what starting it would scan.
    let range: { label: string; inputs: string[]; component?: string; folded?: boolean } | null = null;
    if (tagGroup) range = { label: `#${tagGroup.label}`, inputs: tagGroup.inputs };
    else if (picked?.kind === "unit") {
      const u = units.find((x) => x.id === picked!.id);
      if (u) range = { label: u.label, inputs: u.inputs, component: u.component, folded: u.folded };
    }
    const component = range?.component ? g.groups.find((x) => x.id === range!.component) : undefined;
    const rangeRows = range
      ? [
          h(
            "tr",
            {},
            h("td", {}, h("b", {}, range.label), h("div", { class: "mono ograph-inputs", title: range.inputs.join("\n") }, range.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" "))),
            h("td", { class: "nowrap" }, range.inputs.length && !STATIC ? actions(range.label, range.inputs) : range.inputs.length ? "" : h("span", {}, t("Nothing to scan in this selection."))),
          ),
          ...(component && !range.folded
            ? [
                h(
                  "tr",
                  {},
                  h("td", {}, h("b", {}, component.label), h("div", { class: "mono ograph-inputs", title: component.inputs.join("\n") }, component.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" "))),
                  h("td", { class: "nowrap" }, component.inputs.length && !STATIC ? actions(component.label, component.inputs) : ""),
                ),
              ]
            : []),
        ]
      : [];
    const foldBtn = range?.component
      ? h("button", { class: "btn outline sm", onclick: () => (toggled.has(range!.component!) ? toggled.delete(range!.component!) : toggled.add(range!.component!), (picked = null), (view = null), draw()) }, range.folded ? t("Unfold") : t("Fold"))
      : "";
    const tags = g.groups.filter((x) => x.kind === "tag");
    const gwrap = h("div", { class: "ograph-wrap" }, svg);
    wrap.replaceChildren(
      h("div", { class: "records-bar", style: "justify-content:space-between;align-items:center" }, hint(t("Scroll to zoom, drag to pan. Click a group to open it; pick a node or a tag to scan it.")), viewSeg()),
      g.nodes.length
        ? h(
            "div",
            {},
            tags.length ? h("div", { class: "seg", style: "margin-bottom:8px" }, ...tags.map((x) => h("button", { class: picked?.id === x.id ? "on" : "", onclick: () => ((picked = picked?.id === x.id ? null : { kind: "tag", id: x.id }), draw()) }, `#${x.label}`))) : "",
            rangeRows.length ? h("div", { class: "tbl-wrap" }, h("table", { class: "records discovery" }, h("tbody", {}, ...rangeRows))) : "",
            foldBtn ? h("div", { style: "margin:8px 0" }, foldBtn) : "",
            gwrap,
          )
        : h("div", { class: "empty" }, t("No entities yet. Run discovery, or add them with parsentry discover add.")),
    );
    // The graph takes the rest of the window, so neither it nor the page scrolls.
    const size = () => {
      if (!gwrap.isConnected) return removeEventListener("resize", size);
      gwrap.style.height = `${Math.max(200, innerHeight - gwrap.getBoundingClientRect().top - window.scrollY - 24)}px`;
      // Whatever the page puts below the graph (its padding) is taken off too.
      const over = document.documentElement.scrollHeight - innerHeight;
      if (over > 0) gwrap.style.height = `${Math.max(200, gwrap.clientHeight - over)}px`;
      graphH = gwrap.clientHeight;
      if (!view) fit();
      else apply();
    };
    requestAnimationFrame(size);
    addEventListener("resize", size);
  };

  const draw = () => {
    sync();
    if (f.view === "graph") return void drawGraph();
    const list = drafts.filter(
      (d) => (!f.source || d.source === f.source) && (!f.status || d.status === f.status) && (!f.signal || f.signal in d.signals) && (!discoveryQuery || matches(d, discoveryQuery)),
    );
    const body = h("tbody");
    const groupRow = (k: string, label: Child, xs: { score: number; status?: string }[], extra?: Child) => {
      const isOpen = !open.has(k);
      const started = xs.filter((x) => x.status === "started").length;
      body.append(
        h(
          "tr",
          { class: "grow", onclick: () => (open.has(k) ? open.delete(k) : open.add(k), draw()) },
          h("td", { colspan: "3" }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, label), extra ? h("span", {}, " ", extra) : ""),
          num(xs.length ? Math.max(...xs.map((x) => x.score)) : "—"),
          h("td", {}, h("span", { class: "badge t-muted" }, started ? `${started}/${xs.length}` : `${xs.length}`)),
          h("td", {}, ""),
          h("td", {}, ""),
        ),
      );
      return isOpen;
    };
    // Search hits first: found now, kept nowhere.
    if (searching || hits) {
      const shown = (hits ?? []).filter((c) => !c.inputs.every((i) => drafts.some((d) => d.inputs.includes(i))));
      if (groupRow("__search", `${t("Search")} “${hitsFor}”`, shown, searching ? t("Searching…") : undefined)) body.append(...shown.map(hitRow));
    }
    const key = (d: Draft) => (f.by === "scope" ? (d.scope ?? "") : f.by === "source" ? d.source : f.by === "status" ? d.status : "");
    const label = (k: string): Child => (f.by === "scope" ? (scopeById.get(k) ? scopeText(scopeById.get(k)!) : t("Not linked")) : t(k));
    if (f.by === "none") body.append(...list.map(candRow));
    else {
      const groups = new Map<string, Draft[]>();
      for (const d of list) groups.set(key(d), [...(groups.get(key(d)) ?? []), d]);
      for (const [k, xs] of [...groups.entries()].sort((a, b) => Math.max(...b[1].map((x) => x.score)) - Math.max(...a[1].map((x) => x.score))))
        if (groupRow(k, label(k), xs)) body.append(...xs.map(candRow));
    }
    const grouping = h("div", { class: "seg" }, ...["scope", "source", "status", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    wrap.replaceChildren(
      h("div", { class: "records-bar", style: "justify-content:space-between" }, viewSeg(), grouping),
      body.childElementCount
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records discovery" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, h("tfoot", {}, h("tr", {}, h("td", { colspan: "3" }, h("b", {}, t("Total"))), num(""), h("td", {}, h("b", {}, `${list.length}`)), h("td", {}, ""), h("td", {}, "")))))
        : h("div", { class: "empty" }, discoveryQuery ? t("No candidate matches.") : t("No candidates yet. Add scopes to scopes.yaml, or wait for the launchd job.")),
    );
  };

  let searchSeq = 0;
  const dig = async (q: string) => {
    const mine = ++searchSeq;
    searching = true;
    hitsFor = q;
    hits = [];
    draw();
    const r = await api<{ candidates: Hit[]; skipped: unknown[] }>("/api/search", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ q }) }).catch((x) => (alertErr(x), null));
    if (mine !== searchSeq) return;
    searching = false;
    hits = r ? r.candidates : null;
    draw();
  };

  // Search only: typing filters the candidates; Enter also digs for the words.
  const search = h("input", { type: "search", placeholder: t("Search candidates, Enter to dig: keyword, owner/repo, path…"), value: discoveryQuery, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => {
    discoveryQuery = search.value.trim();
    if (!discoveryQuery) (hits = null), (searching = false);
    draw();
  });
  search.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing) return;
    e.preventDefault();
    discoveryQuery = search.value.trim();
    draw();
    // A path or URL is only filtered; words are dug for.
    if (discoveryQuery && !STATIC && !/^(\/|~|\.\/|https?:)/.test(discoveryQuery)) void dig(discoveryQuery);
  });
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("source", t("Source"), uniq(drafts.map((d) => d.source)).map((v) => [v, t(v)])),
    select("status", t("Status"), uniq(drafts.map((d) => d.status)).map((v) => [v, t(v)])),
    select("signal", t("Signals"), uniq(drafts.flatMap((d) => Object.keys(d.signals))).map((v) => [v, v])),
  );

  app.replaceChildren(
    h("div", { class: "page-head" }, h("h1", {}, t("Discovery"), " ", hint(t(f.view === "graph" ? "Entities found by discovery and added by agents, with their relations. Same-as entities are one node; large groups are folded. Pick a node, a group or a tag to scan that range." : "Scopes are discovered passively; start a scan from the candidates."))), STATIC ? "" : run),
    controls,
    err,
    wrap,
    h("div", { style: "height:24px" }),
    scopesCard(sc),
  );
  draw();
  if (discoveryQuery) search.focus();
}

export type DiscoverReport = { at: string };
