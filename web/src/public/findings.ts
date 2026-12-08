import { type Detail, type Finding, type Scan, TACTICS, TACTIC_JA, type Technique } from "./types";
import { lang, t } from "./i18n";
import { type Child, STATIC, TONE, ago, api, app, badge, card, crumbs, h, hint, num, short, table, segmented, viewBar } from "./core";
import { md } from "./scan";
import { traceView } from "./views";
import { every } from "./discovery";
import { currentQuery, fail } from "./app";

export let findingsGroup: "none" | "requirement" | "threat" | "asset" | "technique" | "rule" | "file" | "level" = "requirement";
export let findingsMode: "table" | "map" = "table";
export let findingsTechnique: string | null = null;

export function findingsView(d: Detail, id: string, refresh: () => Promise<void>): Node {
  const verdict = new Map((d.feedback ?? []).map((f) => [f.finding, f]));
  // Triage teaches later scans: confirmed and false-positive verdicts become lessons in their prompts.
  const triage = (f: Finding) => {
    const v = verdict.get(f.id);
    const send = async (value: string) => {
      const note = value === "false_positive" ? (noteInput.value || "") : noteInput.value;
      await api(`/api/scans/${encodeURIComponent(id)}/feedback`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ finding: f.id, rule: f.rule, title: f.title, verdict: value, note }),
      }).catch(() => {});
      setTimeout(refresh, 1500);
    };
    const noteInput = h("input", { type: "text", placeholder: t("Note for future scans"), value: v?.note ?? "", style: "max-width:320px;height:26px" });
    return h(
      "div",
      { style: "display:flex;gap:6px;align-items:center;margin-top:10px;flex-wrap:wrap" },
      v ? badge(v.verdict === "confirmed" ? "confirmed" : "false positive") : null,
      h("button", { class: "btn outline sm", onclick: () => send("confirmed") }, t("Confirm")),
      h("button", { class: "btn outline sm", onclick: () => send("false_positive") }, t("False positive")),
      v ? h("button", { class: "btn outline sm", onclick: () => send("clear") }, t("Clear")) : null,
      noteInput,
    );
  };
  if (!d.findings) return h("div", { class: "card empty" }, t("Findings appear when the scan completes."));
  const order: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const fs = [...d.findings].sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3));
  const item = (f: Finding) =>
    h(
      "div",
      { class: "finding" },
      h("h4", {}, badge(f.level), (lang === "ja" && f.ja?.title) || f.title),
      h(
        "div",
        { class: "meta" },
        h("code", {}, f.rule),
        f.requirements.length ? ` · ${f.requirements.join(", ")}` : "",
        f.threats.length ? ` · ${f.threats.join(", ")}` : "",
        f.spec ? ` · ${f.spec.config}` : "",
        f.location ? h("span", {}, " · ", h("code", {}, `${f.location.artifact}${f.location.line ? `:${f.location.line}` : ""}`)) : "",
        f.cwe.length ? ` · ${f.cwe.join(", ")}` : "",
        f.attack?.length ? ` · ${f.attack.map((x) => x.id).join(", ")}` : "",
      ),
      h("div", { class: "msg" }, md((lang === "ja" && f.ja?.message) || f.message, "md tight")),
      f.trace.length ? traceView(f.trace) : null,
      STATIC ? null : triage(f),
    );

  // Grouping: a finding can belong to several requirements, threats or assets, so it appears in
  // each of its groups; the header says how many findings the group holds, by level.
  const threatTitle = new Map<string, string>((d.model?.threats ?? []).map((x: any) => [x.id, (lang === "ja" && x.ja?.title) || x.title]));
  const reqText = new Map<string, string>((d.evaluation ?? []).map((r) => [r.requirement, (lang === "ja" && r.text_ja) || r.text]));
  const reqResult = new Map<string, string>((d.evaluation ?? []).map((r) => [r.requirement, r.result]));
  const assetsOf = new Map<string, string[]>();
  for (const a of d.assets ?? []) for (const fid of a.findings ?? []) assetsOf.set(fid, [...(assetsOf.get(fid) ?? []), a.asset.name]);
  const keys = (f: Finding): string[] => {
    switch (findingsGroup) {
      case "requirement":
        return f.requirements;
      case "threat":
        return f.threats;
      case "asset":
        return assetsOf.get(f.id) ?? [];
      case "technique":
        return [...new Set((f.attack ?? []).map((x) => `${x.id} ${tname_(x)}`))];
      case "rule":
        return [f.rule];
      case "file":
        return f.location ? [f.location.artifact] : [];
      case "level":
        return [f.level];
    }
    return [];
  };
  const label = (k: string): Child => {
    if (findingsGroup === "requirement") return h("span", {}, h("b", { class: "mono" }, k), " ", reqText.get(k) ?? "", " ", reqResult.has(k) ? badge(reqResult.get(k)) : "");
    if (findingsGroup === "threat") return h("span", {}, h("b", { class: "mono" }, k), " ", threatTitle.get(k) ?? "");
    if (findingsGroup === "rule" || findingsGroup === "file") return h("code", {}, k);
    if (findingsGroup === "level") return badge(k);
    return h("b", {}, k);
  };
  const levels = (xs: Finding[]) => {
    const n = (l: string) => xs.filter((f) => f.level === l).length;
    return h("span", { class: "glevels" }, ...(["error", "warning", "note"] as const).filter((l) => n(l)).map((l) => h("span", { class: `badge ${TONE[l] ?? "t-muted"}` }, `${t(l)} ${n(l)}`)));
  };
  const seg = h(
    "div",
    { class: "seg" },
    ...(["none", "requirement", "threat", "asset", "technique", "rule", "file", "level"] as const).map((g) =>
      h("button", { class: g === findingsGroup ? "on" : "", onclick: () => ((findingsGroup = g), rerender()) }, t(g === "none" ? "No grouping" : g)),
    ),
  );
  const body = h("div", { class: "card-b" });
  const rerender = () => {
    seg.querySelectorAll("button").forEach((b, i) => b.classList.toggle("on", ["none", "requirement", "threat", "asset", "technique", "rule", "file", "level"][i] === findingsGroup));
    if (findingsGroup === "none") return body.replaceChildren(...fs.map(item));
    const groups = new Map<string, Finding[]>();
    const none: Finding[] = [];
    for (const f of fs) {
      const ks = keys(f);
      if (!ks.length) none.push(f);
      for (const k of ks) groups.set(k, [...(groups.get(k) ?? []), f]);
    }
    const sev = (xs: Finding[]) => xs.filter((f) => f.level === "error").length * 1e6 + xs.filter((f) => f.level === "warning").length * 1e3 + xs.length;
    const sorted = [...groups.entries()].sort((a, b) => (findingsGroup === "level" ? (order[a[0]] ?? 3) - (order[b[0]] ?? 3) : sev(b[1]) - sev(a[1]) || a[0].localeCompare(b[0])));
    if (none.length) sorted.push([t("Not linked"), none]);
    body.replaceChildren(
      h("div", { class: "sub", style: "padding-bottom:8px" }, `${sorted.length} ${t("groups")}`),
      ...sorted.map(([k, xs]) => {
        const det = h("details", { class: "fgroup" }, h("summary", {}, h("span", { class: "gl" }, label(k)), h("span", { class: "gc" }, levels(xs), h("b", {}, xs.length))));
        // Render a group's findings only when it is opened: large scans have hundreds.
        det.addEventListener("toggle", () => {
          if (det.open && det.childElementCount === 1) det.append(...xs.map(item));
        });
        return det;
      }),
    );
  };
  rerender();
  const holder = h("div", {});
  const refreshView = () =>
    holder.replaceChildren(
      viewBar(segmented(["table", "map"] as const, findingsMode, (m) => ((findingsMode = m), refreshView()))),
      findingsMode === "map" ? attackMap(fs, item) : card(`${fs.length} ${t("findings")}`, body, seg),
    );
  refreshView();
  return holder;
}

/** Findings on the MITRE ATT&CK matrix: tactics as columns, each technique a cell with its findings' count and worst level. */
/** A technique's name in the UI language. */
const tname_ = (x: Technique) => (lang === "ja" && x.ja) || x.name;

/** CWE share of the findings as a donut: the 7 most frequent in fixed categorical order, the rest as "other". */
let findingsCwe = "";
const OTHER = "__other";
export function cweDonut(fs: Finding[], pick?: (c: string) => void): Node | null {
  const counts = new Map<string, number>();
  for (const f of fs) for (const c of new Set(f.cwe ?? [])) counts.set(c, (counts.get(c) ?? 0) + 1);
  if (counts.size < 2) return null;
  const sorted = [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  const top = sorted.slice(0, 7);
  const rest = sorted.slice(7).reduce((n, [, v]) => n + v, 0);
  const parts: [string, number][] = rest ? [...top, [t("Other"), rest]] : top;
  const total = parts.reduce((n, [, v]) => n + v, 0);
  const NS = "http://www.w3.org/2000/svg";
  const el = (tag: string, a: Record<string, string | number>) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(a)) n.setAttribute(k, String(v));
    return n;
  };
  const R = 64, r = 40, C = 72;
  const svg = el("svg", { viewBox: "0 0 144 144", width: 144, height: 144, class: "donut", role: "img", "aria-label": "CWE" });
  let a0 = -Math.PI / 2;
  parts.forEach(([name, v], i) => {
    const a1 = a0 + (v / total) * Math.PI * 2;
    const pt = (rad: number, a: number) => `${C + rad * Math.cos(a)} ${C + rad * Math.sin(a)}`;
    const large = a1 - a0 > Math.PI ? 1 : 0;
    const d = parts.length === 1 ? "" : `M${pt(R, a0)} A${R} ${R} 0 ${large} 1 ${pt(R, a1)} L${pt(r, a1)} A${r} ${r} 0 ${large} 0 ${pt(r, a0)}Z`;
    const key = i === 7 ? OTHER : name;
    const p = el("path", { d, class: `slice s${i + 1}${findingsCwe && findingsCwe !== key ? " dim" : ""}` });
    if (pick) p.addEventListener("click", () => pick(key));
    const tip = document.createElementNS(NS, "title");
    tip.textContent = `${name}: ${v} (${Math.round((v / total) * 100)}%)`;
    p.append(tip);
    svg.append(p);
    a0 = a1;
  });
  return h(
    "div",
    { class: "cwe" },
    svg,
    h(
      "div",
      { class: "cwe-legend" },
      ...parts.map(([name, v], i) =>
        h("div", { class: `${pick ? "pick" : ""}${findingsCwe && findingsCwe !== (i === 7 ? OTHER : name) ? " dim" : ""}`, onclick: () => pick?.(i === 7 ? OTHER : name) }, h("i", { class: `sw s${i + 1}` }), h("span", { class: "mono" }, name), h("span", { class: "sub" }, `${v} · ${Math.round((v / total) * 100)}%`)),
      ),
    ),
  );
}

export function attackMap(all: Finding[], item: (f: Finding) => Node): Node {
  const counts = new Map<string, number>();
  for (const f of all) for (const c of new Set(f.cwe ?? [])) counts.set(c, (counts.get(c) ?? 0) + 1);
  const top = new Set([...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0])).slice(0, 7).map(([c]) => c));
  if (findingsCwe && findingsCwe !== OTHER && !counts.has(findingsCwe)) findingsCwe = "";
  const fs = !findingsCwe ? all : all.filter((f) => (findingsCwe === OTHER ? (f.cwe ?? []).some((c) => !top.has(c)) : (f.cwe ?? []).includes(findingsCwe)));
  const rank: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const cells = new Map<string, { t: Technique; fs: Finding[] }>();
  for (const f of fs)
    for (const x of f.attack ?? []) {
      const k = `${x.tactic}|${x.id}`;
      const c = cells.get(k) ?? { t: x, fs: [] };
      c.fs.push(f);
      cells.set(k, c);
    }
  const unmapped = fs.filter((f) => !f.attack?.length);
  const list = h("div", { class: "atk-list" });
  const show = (title: string, xs: Finding[]) => list.replaceChildren(h("div", { class: "sub", style: "padding-bottom:8px" }, title), ...xs.map(item));
  const worst = (xs: Finding[]) => xs.reduce((w, f) => ((rank[f.level] ?? 3) < (rank[w] ?? 3) ? f.level : w), "note");
  const cols = TACTICS.map(([slug, id, name]) => {
    const cs = [...cells.values()].filter((c) => c.t.tactic === slug).sort((a, b) => (rank[worst(a.fs)] ?? 3) - (rank[worst(b.fs)] ?? 3) || b.fs.length - a.fs.length);
    return h(
      "div",
      { class: `atk-col${cs.length ? "" : " blank"}` },
      h("div", { class: "atk-head", title: `${id} ${name}` }, h("span", {}, lang === "ja" ? TACTIC_JA[slug] : name), h("span", { class: "count" }, String(cs.length))),
      ...cs.map((c) =>
        h(
          "button",
          {
            class: `atk-cell${findingsTechnique === `${slug}|${c.t.id}` ? " on" : ""}`,
            title: `${c.t.id} ${tname_(c.t)}`,
            onclick: (e: Event) => {
              findingsTechnique = `${slug}|${c.t.id}`;
              (e.currentTarget as HTMLElement).parentElement?.parentElement?.querySelectorAll(".atk-cell.on").forEach((n) => n.classList.remove("on"));
              (e.currentTarget as HTMLElement).classList.add("on");
              show(`${c.t.id} ${tname_(c.t)}`, c.fs);
            },
          },
          h("span", { class: "atk-id" }, c.t.id),
          h("span", { class: "atk-name" }, tname_(c.t)),
          h("span", { class: `badge ${TONE[worst(c.fs)] ?? "t-muted"}` }, String(c.fs.length)),
        ),
      ),
    );
  });
  const sel = findingsTechnique && cells.get(findingsTechnique);
  if (sel) show(`${sel.t.id} ${tname_(sel.t)}`, sel.fs);
  else list.replaceChildren(h("div", { class: "sub" }, cells.size ? t("Select a technique to list its findings.") : t("No ATT&CK mapping yet: it is made when the scan reaches its report.")));
  const root: HTMLElement = h(
    "div",
    { class: "atk-wrap" },
    h("div", { class: "atk-bar sub" }, "MITRE ATT&CK", unmapped.length ? h("button", { class: "btn outline sm", onclick: () => show(t("No technique"), unmapped) }, `${t("No technique")} · ${unmapped.length}`) : null),
    h("div", { class: "atk" }, ...cols),
    cweDonut(all, (c) => {
      findingsCwe = findingsCwe === c ? "" : c;
      root.replaceWith(attackMap(all, item));
    }),
    list,
  ) as HTMLElement;
  return root;
}

/** Counterexample: one column per state, changed values highlighted. */
// ---- findings across scans ------------------------------------------------------

export type CrossFinding = Finding & { scans: string[]; targets: string[]; assets?: string[]; first_seen: string; last_seen: string; status: string; verdict: string | null };
export type CrossReq = { target: string; requirement: string; text: string; text_ja?: string; result: string; scan: string; history: { scan: string; at: string; result: string }[] };
export type Cross = { scans: { id: string; target: string; at: string }[]; findings: CrossFinding[]; requirements: CrossReq[] };

export async function crossFindingsPage() {
  crumbs.replaceChildren(h("b", {}, t("Findings")));
  const d = await api<Cross>("/api/findings").catch((x) => (fail(x), null));
  if (!d) return;
  const tname = (target: string) => {
    try {
      return short(JSON.parse(target));
    } catch {
      return target;
    }
  };
  const scanAt = new Map(d.scans.map((s) => [s.id, s]));
  const q = currentQuery();
  const f = { q: q.get("q") ?? "", scan: q.get("scan") ?? "", target: q.get("target") ?? "", rule: q.get("rule") ?? "", level: q.get("level") ?? "", status: q.get("status") ?? "", by: q.get("by") ?? "requirement", view: q.get("view") === "map" ? "map" : "table" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "requirement") && !(k === "view" && v === "table")));
    history.replaceState(null, "", `/findings${u.size ? `?${u}` : ""}`);
  };
  const select = (key: "scan" | "target" | "rule" | "level" | "status", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  const uniq = (xs: string[]) => [...new Set(xs.filter(Boolean))].sort();
  const search = h("input", { type: "search", placeholder: t("Search finding, rule, requirement, file"), value: f.q, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => ((f.q = search.value), draw()));
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("scan", t("Scan"), [...d.scans].reverse().map((s) => [s.id, `${tname(s.target)} · ${ago(s.at)}`])),
    select("target", t("Target"), uniq(d.scans.map((s) => s.target)).map((v) => [v, tname(v)])),
    select("rule", t("Rule"), uniq(d.findings.map((x) => x.rule)).map((v) => [v, v])),
    select("level", t("Level"), ["error", "warning", "note"].map((v) => [v, t(v)])),
    select("status", t("Status"), [["open", t("unresolved")], ["resolved", t("resolved")], ["confirmed", t("confirmed")], ["false_positive", t("false positive")]]),
  );
  const reqText = new Map(d.requirements.map((r) => [r.requirement, (lang === "ja" && r.text_ja) || r.text]));
  const wrap = h("div");
  const open = new Set<string>();
  const order: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const draw = () => {
    sync();
    const needle = f.q.trim().toLowerCase();
    const rows = d.findings
      .filter(
        (x) =>
          (!f.scan || x.scans.includes(f.scan)) &&
          (!f.target || x.targets.includes(f.target)) &&
          (!f.rule || x.rule === f.rule) &&
          (!f.level || x.level === f.level) &&
          (!f.status || x.status === f.status || x.verdict === f.status) &&
          (!needle ||
            [x.id, x.rule, x.title, x.ja?.title, x.message, x.location?.artifact, ...x.requirements, ...x.threats, ...x.targets.map(tname)].some((s) => s?.toLowerCase().includes(needle))),
      )
      .sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3) || b.last_seen.localeCompare(a.last_seen));
    const cols = [t("Last seen"), t("Finding"), t("Rule"), t("Target"), t("Level"), t("Status"), [t("Scans"), "num"]] as (string | [string, string])[];
    const findingRow = (x: CrossFinding) => {
      const k = `f:${x.id}`;
      const isOpen = open.has(k);
      const tr = h(
        "tr",
        { style: "cursor:pointer", onclick: () => (isOpen ? open.delete(k) : open.add(k), draw()) },
        h("td", { class: "nowrap", title: x.last_seen }, ago(x.last_seen)),
        h("td", {}, (lang === "ja" && x.ja?.title) || x.title),
        h("td", {}, h("code", {}, x.rule)),
        h("td", {}, x.targets.map(tname).join(", ")),
        h("td", {}, badge(x.level)),
        h("td", {}, badge(x.status === "open" ? "unresolved" : "resolved"), x.verdict ? badge(x.verdict === "confirmed" ? "confirmed" : "false positive") : ""),
        num(String(x.scans.length)),
      );
      if (!isOpen) return [tr];
      const detail = h(
        "tr",
        {},
        h(
          "td",
          { colspan: String(cols.length) },
          h("div", { class: "meta" }, h("code", {}, x.id), x.requirements.length ? ` · ${x.requirements.join(", ")}` : "", x.location ? h("span", {}, " · ", h("code", {}, `${x.location.artifact}${x.location.line ? `:${x.location.line}` : ""}`)) : ""),
          h("div", { class: "msg" }, md((lang === "ja" && x.ja?.message) || x.message, "md tight")),
          h(
            "div",
            {},
            ...x.scans.map((id) => {
              const s = scanAt.get(id);
              return h("a", { href: `/scans/${encodeURIComponent(id)}?tab=findings`, title: s?.at ?? "", style: "margin-right:12px" }, `${s ? tname(s.target) : id} · ${s ? ago(s.at) : ""}`);
            }),
          ),
        ),
      );
      return [tr, detail];
    };
    const keys = (x: CrossFinding): string[] =>
      f.by === "requirement" ? x.requirements : f.by === "threat" ? x.threats : f.by === "asset" ? (x.assets ?? []) : f.by === "rule" ? [x.rule] : f.by === "technique" ? [...new Set((x.attack ?? []).map((a) => `${a.id} ${tname_(a)}`))] : f.by === "target" ? x.targets : f.by === "scan" ? x.scans : f.by === "level" ? [x.level] : [];
    const label = (k: string): Child =>
      f.by === "requirement" ? h("span", {}, h("span", { class: "mono" }, k), " ", reqText.get(k) ?? "") : f.by === "target" ? tname(k) : f.by === "scan" ? `${tname(scanAt.get(k)?.target ?? k)} · ${scanAt.get(k) ? ago(scanAt.get(k)!.at) : ""}` : f.by === "level" ? t(k) : k;
    const body = h("tbody");
    if (f.by === "none") body.append(...rows.slice(0, 500).flatMap(findingRow));
    else {
      const groups = new Map<string, CrossFinding[]>();
      const none: CrossFinding[] = [];
      for (const x of rows) {
        const ks = keys(x);
        if (!ks.length) none.push(x);
        for (const k of ks) groups.set(k, [...(groups.get(k) ?? []), x]);
      }
      const sev = (xs: CrossFinding[]) => xs.filter((x) => x.level === "error").length * 1e6 + xs.filter((x) => x.level === "warning").length * 1e3 + xs.length;
      const sorted = [...groups.entries()].sort((a, b) => (f.by === "level" ? (order[a[0]] ?? 3) - (order[b[0]] ?? 3) : f.by === "scan" ? (scanAt.get(b[0])?.at ?? "").localeCompare(scanAt.get(a[0])?.at ?? "") : sev(b[1]) - sev(a[1]) || a[0].localeCompare(b[0])));
      if (none.length) sorted.push(["", none]);
      for (const [k, xs] of sorted) {
        const gk = `g:${k}`;
        const isOpen = open.has(gk);
        body.append(
          h(
            "tr",
            { class: "grow", onclick: () => (isOpen ? open.delete(gk) : open.add(gk), draw()) },
            h("td", { colspan: String(cols.length - 1) }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, k ? label(k) : t("Not linked"))),
            num(String(xs.length)),
          ),
          ...(isOpen ? xs.flatMap(findingRow) : []),
        );
      }
    }
    const foot = h("tfoot", {}, h("tr", {}, h("td", { colspan: String(cols.length - 1) }, h("b", {}, t("Total"))), num(String(rows.length))));
    const grouping = h("div", { class: "seg" }, ...["requirement", "threat", "asset", "technique", "rule", "target", "scan", "level", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    const reqs = d.requirements.filter(
      (r) =>
        (!f.target || r.target === f.target) &&
        (!f.scan || r.history.some((x) => x.scan === f.scan)) &&
        (!needle || [r.requirement, r.text, r.text_ja, tname(r.target)].some((s) => s?.toLowerCase().includes(needle))),
    );
    const reqCols = [t("Target"), t("Requirement"), t("Result"), t("History")];
    const reqTable = h(
      "div",
      { class: "tbl-wrap" },
      h(
        "table",
        { class: "records" },
        h("thead", {}, h("tr", {}, ...reqCols.map((c) => h("th", {}, c)))),
        h(
          "tbody",
          {},
          ...reqs.map((r) =>
            h(
              "tr",
              {},
              h("td", {}, tname(r.target)),
              h("td", {}, h("span", { class: "mono" }, r.requirement), " ", (lang === "ja" && r.text_ja) || r.text),
              h("td", {}, h("a", { href: `/scans/${encodeURIComponent(r.scan)}` }, badge(r.result))),
              h("td", {}, ...r.history.map((x) => h("a", { href: `/scans/${encodeURIComponent(x.scan)}`, title: `${x.at} · ${t(x.result)}`, style: "margin-right:4px" }, badge(x.result)))),
            ),
          ),
        ),
      ),
    );
    const modeSeg = segmented(["table", "map"], f.view, (m) => ((f.view = m), draw()));
    // The map: every finding under its scans' targets on the ATT&CK matrix; a cell lists them with links to their scans.
    const mapItem = (x: Finding) => {
      const c = x as CrossFinding;
      return h(
        "div",
        { class: "finding" },
        h("h4", {}, badge(c.level), (lang === "ja" && c.ja?.title) || c.title),
        h("div", { class: "meta" }, h("code", {}, c.rule), ` · ${c.targets.map(tname).join(", ")} · `, badge(c.status === "open" ? "unresolved" : "resolved")),
        h("div", {}, ...c.scans.slice(-3).map((id) => h("a", { href: `/scans/${encodeURIComponent(id)}?tab=findings`, style: "margin-right:12px" }, `${tname(scanAt.get(id)?.target ?? id)} · ${scanAt.get(id) ? ago(scanAt.get(id)!.at) : ""}`))),
      );
    };
    if (f.view === "map")
      return wrap.replaceChildren(viewBar(modeSeg), rows.length ? attackMap(rows, mapItem) : h("div", { class: "empty" }, d.findings.length ? t("No findings match.") : t("No findings yet.")));
    wrap.replaceChildren(
      viewBar(modeSeg, grouping),
      rows.length
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records cross" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, foot))
        : h("div", { class: "empty" }, d.findings.length ? t("No findings match.") : t("No findings yet.")),
      h("h2", {}, t("Requirements"), " ", hint(t("Each target's latest result per requirement, and its result in every scan."))),
      reqTable,
    );
  };
  app.replaceChildren(h("h1", {}, t("Findings"), " ", hint(t("Every scan's findings, one entry per fingerprint. Unresolved means the latest scan of its target still reports it."))), controls, wrap);
  draw();
}
