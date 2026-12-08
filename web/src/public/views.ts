import { type Detail, type ReqResult, type Run, type State, type Task } from "./types";
import { lang, t } from "./i18n";
import { api, auditReport, badge, card, chip, dataUrl, fmt, h, ms, num, table } from "./core";
import { block, md } from "./scan";

export function overview(d: Detail): Node {
  if (!d.evaluation) {
    return card(t("Progress"), table([t("Task"), t("Phase"), t("State"), t("Profile"), [t("Attempts"), "num"]], d.tasks.map((t) => [chip(t.id), t.phase, badge(t.state), t.profile ?? "—", num(t.attempts)])));
  }
  const by = (r: string) => d.evaluation!.filter((e) => e.result === r).length;
  const total = d.evaluation.length || 1;
  const seg = (r: string, color: string) => h("span", { style: `width:${(by(r) / total) * 100}%;background:${color}` });
  return h(
    "div",
    { class: "grid" },
    card(
      t("Requirements"),
      h(
        "div",
        {},
        h("div", { class: "card-b" }, h("div", { class: "bar" }, seg("Failed", "var(--destructive)"), seg("Needs Review", "var(--warning)"), seg("Not Run", "var(--muted-foreground)"), seg("Passed", "var(--success)")), h("div", { class: "meta", style: "margin-top:6px" }, `${by("Passed")} passed · ${by("Failed")} failed · ${by("Needs Review")} need review · ${by("Not Run")} not run`)),
        table([t("Requirement"), t("Result"), t("Why")], d.evaluation.map((r) => [h("div", {}, h("b", { class: "mono" }, r.requirement), h("div", {}, (lang === "ja" && r.text_ja) || r.text)), badge(r.result), h("span", { class: "sub" }, (lang === "ja" && r.reasons_ja?.length ? r.reasons_ja : r.reasons).join("; "))])),
      ),
    ),
  );
}

export let assetsPdOnly = false;
export function assetsView(d: Detail): Node {
  const all = d.assets ?? [];
  if (!all.length) return h("div", { class: "card empty" }, t("No asset inventory. It is built when the inputs contain code, IaC or interface definitions."));
  const wrap = h("div", { class: "grid" });
  const draw = () => {
    const rows = all.filter((a) => !assetsPdOnly || a.asset.personal_data?.handles);
    const kinds = [...new Set(all.map((a) => a.asset.kind))];
    const pd = all.filter((a) => a.asset.personal_data?.handles);
    const toggle = h("label", { style: "display:flex;gap:6px;align-items:center;margin:0;font-weight:400" }, h("input", { type: "checkbox", checked: assetsPdOnly, onchange: (e: Event) => ((assetsPdOnly = (e.target as HTMLInputElement).checked), draw()) }), t("Personal data only"));
    wrap.replaceChildren(
      h(
        "div",
        { class: "kpis" },
        ...([
          [t("Assets"), String(all.length)],
          [t("Personal data"), `${pd.length}`],
          [t("Failed"), String(all.filter((a) => a.result === "Failed").length)],
          [t("Kinds"), kinds.join(", ")],
        ] as [string, string][]).map(([l, v]) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v", style: "font-size:15px" }, v))),
      ),
      card(
        t("Assets"),
        h(
          "div",
          {},
          ...rows.map((a) =>
            h(
              "details",
              { class: "finding", style: "display:block" },
              h(
                "summary",
                { style: "display:flex;gap:10px;align-items:center;flex-wrap:wrap;margin:0;color:var(--foreground)" },
                badge(a.result),
                h("span", { class: "badge plain" }, t(a.asset.kind)),
                h("b", { class: "mono" }, a.asset.name),
                a.asset.personal_data?.handles ? h("span", { class: "badge t-warn" }, `${t("Personal data")}: ${(a.asset.personal_data.categories ?? []).join(", ")}`) : null,
                a.asset.service ? h("span", { class: "sub" }, a.asset.service) : null,
                a.asset.location ? h("span", { class: "sub mono" }, `${a.asset.location.artifact} ${a.asset.location.locator}`) : null,
              ),
              a.verdicts.length
                ? table(
                    [t("Requirement"), t("Result"), t("Evidence"), t("Location")],
                    a.verdicts.map((v) => [h("b", { class: "mono" }, v.requirement), badge(v.verdict), (lang === "ja" && v.evidence_ja) || v.evidence, v.artifact ? h("code", {}, `${v.artifact}${v.line ? `:${v.line}` : ""}`) : "—"]),
                  )
                : h("p", { class: "sub" }, t("No requirement applies to this asset.")),
            ),
          ),
        ),
        toggle,
      ),
    );
  };
  draw();
  return wrap;
}

export function frameworksView(d: Detail): Node {
  const fr = d.frameworks ?? [];
  if (!fr.length) return h("div", { class: "card empty" }, t("No frameworks were given as inputs. Add framework:<id> to the inputs."));
  const by = new Map<string, typeof fr>();
  for (const r of fr) by.set(r.framework, [...(by.get(r.framework) ?? []), r]);
  return h(
    "div",
    { class: "grid" },
    ...[...by].map(([f, rs]) => {
      const addressed = rs.filter((r) => r.result !== "Not Addressed").length;
      return card(
        h("span", {}, f, h("span", { class: "sub" }, `  ${addressed}/${rs.length} ${t("addressed")}`)),
        table(
          [t("Criterion"), t("Result"), t("Requirements")],
          rs.map((r) => [h("div", {}, h("b", { class: "mono" }, r.criterion), " ", h("span", {}, r.title)), badge(r.result), h("span", { class: "mono sub" }, r.requirements.join(", ") || "—")]),
        ),
      );
    }),
  );
}

export function traceView(trace: State[]): Node {
  const names = [...new Set(trace.flatMap((s) => s.vars.map(([k]) => k)))];
  const val = (s: State, k: string) => s.vars.find(([n]) => n === k)?.[1] ?? "";
  return h(
    "details",
    { open: true },
    h("summary", {}, `Counterexample · ${trace.length} states`),
    h(
      "div",
      { class: "tbl-wrap trace" },
      h(
        "table",
        {},
        h("thead", {}, h("tr", {}, h("th", {}, ""), ...trace.map((s) => h("th", { title: s.action }, `${s.index}. ${s.action.split(" line ")[0]}`)))),
        h("tbody", {}, ...names.map((k) => h("tr", {}, h("th", {}, k), ...trace.map((s, i) => h("td", { class: i > 0 && val(trace[i - 1], k) !== val(s, k) ? "changed" : "" }, val(s, k)))))),
      ),
    ),
  );
}

export function threatsView(d: Detail): Node {
  if (!d.model) return h("div", { class: "card empty" }, t("The threat model appears after the model phase."));
  const m = d.model;
  return h(
    "div",
    { class: "grid" },
    m.summary ? h("p", { style: "margin:0" }, (lang === "ja" && m.ja?.summary) || m.summary) : null,
    card(t("Data flow diagram"), h("div", { class: "card-b" }, dfdView(m))),
    card(t("Threats"), table([t("Threat"), t("Severity"), "STRIDE", t("Requirements"), t("Properties")], (m.threats ?? []).map((t: any) => [h("div", {}, h("b", { class: "mono" }, t.id), " ", (lang === "ja" && t.ja?.title) || t.title, h("div", { class: "sub" }, (lang === "ja" && t.ja?.description) || t.description)), badge(t.severity), (t.stride ?? []).join(", "), h("span", { class: "mono" }, (t.requirements ?? []).join(", ")), h("code", {}, (t.properties ?? []).join(", "))]))),
    h(
      "div",
      { class: "grid cols-2" },
      card(t("Requirements"), table([t("Id"), t("Text"), t("Source")], (m.requirements ?? []).map((r: any) => [h("b", { class: "mono" }, r.id), (lang === "ja" && d.evaluation?.find((e: ReqResult) => e.requirement === r.id)?.text_ja) || r.text, h("span", { class: "sub mono wrap-any" }, r.source ? `${r.source.artifact} ${r.source.locator ?? ""}` : "")]))),
      card(t("Actors & boundaries"), table([t("Id"), t("Name"), t("Trust")], [...(m.actors ?? []).map((a: any) => [h("b", { class: "mono" }, a.id), a.name, badge(a.trust === "untrusted" ? "high" : a.trust === "partial" ? "medium" : "low")]), ...(m.boundaries ?? []).map((b: any) => [h("b", { class: "mono" }, b.id), b.name, h("span", { class: "sub" }, "boundary")])])),
    ),
  );
}

/** DFD: actors (external entities, colored by trust) and assets as nodes in layers from the untrusted side,
 *  flows as edges; an edge crossing a trust boundary is dashed and labelled with it. Assets carry their threats. */
export function dfdView(m: any): Node {
  const NS = "http://www.w3.org/2000/svg";
  const el = (tag: string, a: Record<string, string | number>, text?: string) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(a)) n.setAttribute(k, String(v));
    if (text !== undefined) n.textContent = text;
    return n;
  };
  const actors: any[] = m.actors ?? [];
  const assets: any[] = m.assets ?? [];
  const flows: any[] = (m.flows ?? []).filter((f: any) => f.from && f.to);
  const boundaries = new Map<string, any>((m.boundaries ?? []).map((b: any) => [b.id, b]));
  if (!actors.length && !assets.length) return h("div", { class: "sub" }, t("The model names no actors or assets."));
  const sevRank: Record<string, number> = { critical: 4, high: 3, medium: 2, low: 1 };
  const threatsOf = new Map<string, any[]>();
  for (const th of m.threats ?? []) for (const a of th.assets ?? []) threatsOf.set(a, [...(threatsOf.get(a) ?? []), th]);
  const trustRank: Record<string, number> = { untrusted: 0, partial: 1, trusted: 2 };
  // Layers: actors first (untrusted on top), then each asset one past its deepest source.
  const rank = new Map<string, number>(actors.map((a) => [a.id, 0]));
  for (const a of assets) rank.set(a.id, 1);
  for (let i = 0; i < assets.length + 1; i++)
    for (const f of flows) if (rank.has(f.from) && rank.has(f.to) && !actors.some((a) => a.id === f.to)) rank.set(f.to, Math.max(rank.get(f.to)!, Math.min(rank.get(f.from)! + 1, assets.length)));
  const cols = new Map<number, any[]>();
  for (const n of [...actors.map((a) => ({ ...a, kind: "actor" })), ...assets.map((a) => ({ ...a, kind: "asset" }))]) {
    const r = rank.get(n.id) ?? 1;
    cols.set(r, [...(cols.get(r) ?? []), n]);
  }
  const ranks = [...cols.keys()].sort((a, b) => a - b);
  for (const r of ranks) cols.get(r)!.sort((a, b) => (trustRank[a.trust] ?? 3) - (trustRank[b.trust] ?? 3) || a.id.localeCompare(b.id));
  const W = 190, Hn = 46, GX = 110, GY = 26, PAD = 20;
  const pos = new Map<string, { x: number; y: number }>();
  ranks.forEach((r, ci) => cols.get(r)!.forEach((n, ri) => pos.set(n.id, { x: PAD + ci * (W + GX), y: PAD + ri * (Hn + GY) })));
  const width = PAD * 2 + ranks.length * W + (ranks.length - 1) * GX;
  const height = PAD * 2 + Math.max(...ranks.map((r) => cols.get(r)!.length)) * (Hn + GY);
  const svg = el("svg", { viewBox: `0 0 ${width} ${height}`, class: "dfd", width, role: "img", "aria-label": t("Data flow diagram") });
  const defs = el("defs", {});
  const mk = el("marker", { id: "dfd-arrow", viewBox: "0 0 10 10", refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: "auto-start-reverse" });
  mk.append(el("path", { d: "M0 0L10 5L0 10z", class: "dfd-arrowhead" }));
  defs.append(mk);
  svg.append(defs);
  for (const f of flows) {
    const a = pos.get(f.from), b = pos.get(f.to);
    if (!a || !b) continue;
    const x1 = a.x + W, y1 = a.y + Hn / 2;
    const back = b.x <= a.x;
    const x2 = back ? b.x + W : b.x, y2 = b.y + Hn / 2;
    const cx = back ? Math.max(x1, x2) + 60 : (x1 + x2) / 2;
    const crosses: string[] = f.crosses ?? [];
    const g = el("g", { class: `dfd-flow${crosses.length ? " cross" : ""}` });
    const title = el("title", {}, `${f.id}: ${f.from} → ${f.to}${f.data ? ` — ${f.data}` : ""}${crosses.length ? `\n${crosses.map((c) => `${c} ${boundaries.get(c)?.name ?? ""}`).join("\n")}` : ""}`);
    g.append(title, el("path", { d: `M${x1} ${y1} C${cx} ${y1} ${cx} ${y2} ${x2} ${y2}`, "marker-end": "url(#dfd-arrow)" }));
    const mx = (x1 + x2) / 2 + (back ? 30 : 0), my = (y1 + y2) / 2;
    if (f.data) g.append(el("text", { x: mx, y: my - 6, class: "dfd-label", "text-anchor": "middle" }, f.data.length > 28 ? f.data.slice(0, 27) + "…" : f.data));
    if (crosses.length) g.append(el("text", { x: mx, y: my + 12, class: "dfd-bound", "text-anchor": "middle" }, crosses.join(" ")));
    svg.append(g);
  }
  for (const [id, p] of pos) {
    const n = [...cols.values()].flat().find((x) => x.id === id);
    const ths = threatsOf.get(id) ?? [];
    const worst = ths.reduce((w, x) => Math.max(w, sevRank[x.severity] ?? 0), 0);
    const cls = n.kind === "actor" ? `dfd-actor tr-${n.trust}` : `dfd-asset${worst >= 3 ? " sev-hi" : worst ? " sev-lo" : ""}`;
    const g = el("g", { class: cls });
    g.append(el("title", {}, `${id} ${n.name}${n.kind === "actor" ? ` (${n.trust})` : ""}${n.description ? `\n${n.description}` : ""}${ths.length ? `\n${ths.map((x) => `${x.id} [${x.severity}] ${(lang === "ja" && x.ja?.title) || x.title}`).join("\n")}` : ""}`));
    g.append(el("rect", { x: p.x, y: p.y, width: W, height: Hn, rx: n.kind === "actor" ? 2 : 12 }));
    g.append(el("text", { x: p.x + 10, y: p.y + 18, class: "dfd-id" }, id));
    g.append(el("text", { x: p.x + 10, y: p.y + 35, class: "dfd-name" }, n.name.length > 26 ? n.name.slice(0, 25) + "…" : n.name));
    if (ths.length) g.append(el("text", { x: p.x + W - 10, y: p.y + 18, class: "dfd-th", "text-anchor": "end" }, `${ths.length} ${t("threats")}`));
    svg.append(g);
  }
  const legend = h(
    "div",
    { class: "dfd-legend sub" },
    h("span", {}, h("i", { class: "sw tr-untrusted" }), t("untrusted")),
    h("span", {}, h("i", { class: "sw tr-partial" }), t("partial")),
    h("span", {}, h("i", { class: "sw tr-trusted" }), t("trusted")),
    h("span", {}, h("i", { class: "sw asset" }), t("asset")),
    h("span", {}, h("i", { class: "sw cross" }), t("crosses a trust boundary")),
  );
  const bl = [...boundaries.values()].map((b) => h("div", {}, h("b", { class: "mono" }, b.id), " ", b.name, b.description ? h("span", { class: "sub" }, ` — ${b.description}`) : ""));
  return h(
    "div",
    {},
    h("div", { class: "dfd-wrap" }, svg),
    legend,
    flows.length ? null : h("div", { class: "sub", style: "margin-top:6px" }, t("This model has no data flows yet; a new scan's model includes them.")),
    bl.length ? h("div", { class: "dfd-bounds" }, h("div", { class: "sub" }, t("Trust boundaries")), ...bl) : null,
  );
}

export function specView(d: Detail, id: string): Node {
  if (!d.model) return h("div", { class: "card empty" }, t("The specification appears after the model phase."));
  const wrap = h("div", { class: "grid" });
  wrap.append(card(t("TLC runs"), table([t("Model"), t("Expect"), t("Result"), [t("States"), "num"], [t("Time"), "num"]], (d.check?.runs ?? []).map((r) => [h("code", {}, r.config), `${r.expect}${r.property ? ` ${r.property}` : ""}`, h("span", {}, badge(tlcBadge(r.expect, r.result.outcome)), r.result.violated ? h("span", { class: "mono sub" }, ` ${r.result.violated}`) : ""), num(fmt(r.result.distinct_states)), num(ms(Math.round((r.result.seconds ?? 0) * 1000)))]))));
  const files = new Set<string>();
  for (const s of d.model.specs ?? []) {
    files.add(s.module);
    for (const m of s.models ?? []) files.add(m.config);
  }
  for (const f of files) {
    const pre = h("pre", {}, "…");
    wrap.append(card(h("span", { class: "mono" }, f), h("div", { class: "card-b" }, pre)));
    fetch(dataUrl(`/api/scans/${encodeURIComponent(id)}/files/model/${f}`))
      .then((r) => (r.ok ? r.text() : `(${r.status})`))
      .then((t) => (pre.textContent = t));
  }
  return wrap;
}

/** A sanity model that is refuted as expected is a pass, not a risk. */
export function tlcBadge(expect: string, outcome: string): string {
  if (outcome !== "violation") return outcome;
  return expect === "violation" ? "pass" : outcome;
}

export function outputsView(id: string): Node {
  const files = ["report.md", "report.en.md", "report.ja.md", "findings.sarif.json", "evaluation-log.yaml", "findings.json", "evaluation.json", "corpus.json"];
  const base = `/api/scans/${encodeURIComponent(id)}/files/`;
  // The API needs the x-parsentry header, so files are fetched, not linked.
  const get = (f: string) => fetch(dataUrl(base + f), { headers: { "x-parsentry": "1" } });
  const save = async (f: string) => {
    const r = await get(f);
    if (!r.ok) return void (pre.textContent = `${f}: ${r.status === 404 ? t("not written by this scan") : r.status}`);
    const url = URL.createObjectURL(await r.blob());
    const a = h("a", { href: url, download: `${id}-${f}` });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };
  const pre = h("pre", {}, t("Select an output."));
  const auditBtn = h("button", { class: "btn sm", onclick: () => auditReport(id, auditBtn) }, t("Audit report (PDF)"));
  return card(
    t("Outputs"),
    h(
      "div",
      { class: "card-b" },
      h("div", { style: "margin-bottom:10px" }, auditBtn),
      table(
        [t("File"), ""],
        files.map((f) => [
          h("code", {}, f),
          h(
            "span",
            { style: "display:flex;gap:6px;justify-content:flex-end" },
            h("button", { class: "btn outline sm", onclick: async () => {
              const r = await get(f);
              pre.textContent = r.ok ? await r.text() : `${f}: ${r.status === 404 ? t("not written by this scan") : r.status}`;
            } }, t("View")),
            h("button", { class: "btn outline sm", onclick: () => save(f) }, t("Download")),
          ),
        ]),
      ),
      pre,
    ),
  );
}
