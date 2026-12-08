import { type Activity, type AssetResult, type Detail, type PathEdge, type PathNode, type Run } from "./types";
import { t, tx } from "./i18n";
import { type Child, STATIC, api, app, auditReport, badge, card, chip, cleanup, crumbs, dataUrl, fmt, h, hint, inputsLine, ms, short, table, usd, setCleanup } from "./core";
import { assetsPdOnly, assetsView, frameworksView, outputsView, overview, specView, threatsView } from "./views";
import { findingsView } from "./findings";
import { every } from "./discovery";
import { guardLine } from "./logs";
import { currentQuery, fail } from "./app";

// ---- scan detail ------------------------------------------------------------

export async function scanPage(id: string) {
  // Deep links: /scans/<id>?tab=assets
  let tab = currentQuery().get("tab") ?? "overview";
  let session: string | null = null;
  let assetMode: "table" | "map" = "table";
  let d: Detail;
  const activity: Activity[] = [];
  const seen = new Set<number>();
  try {
    d = await api<Detail>(`/api/scans/${encodeURIComponent(id)}`);
  } catch (x) {
    return fail(x);
  }
  crumbs.replaceChildren(h("a", { href: "/" }, t("Dashboard")), " / ", h("b", {}, d.model?.system ?? short(d.scan.inputs)));
  const head = h("div");
  const body = h("div");
  app.replaceChildren(head, body);

  const render = () => {
    const s = d.scan;
    const live = s.status === "running";
    const cost = d.runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0);
    const tokens = d.runs.reduce((a, r) => a + r.input_tokens + r.output_tokens, 0);
    head.replaceChildren(
      h(
        "div",
        { style: "display:flex;justify-content:space-between;gap:12px;align-items:flex-start;flex-wrap:wrap" },
        h("div", {}, h("h1", {}, d.model?.system ?? short(s.inputs)), h("div", { class: "sub mono", title: s.inputs.join("\n") }, inputsLine(s.inputs))),
        h(
          "div",
          { class: "head-actions" },
          h("a", { class: "btn outline sm", href: `/records?scan=${encodeURIComponent(id)}` }, t("Records")),
          s.status === "complete" &&
            h("button", { class: "btn sm", onclick: (e: Event) => auditReport(id, e.currentTarget as HTMLButtonElement) }, t("Audit report (PDF)")),
          live &&
            h("button", { class: "btn outline sm", onclick: async () => {
              await api(`/api/scans/${encodeURIComponent(id)}/cancel`, { method: "POST" }).catch(() => {});
              await refresh();
            } }, t("Cancel")),
        ),
      ),
      h(
        "div",
        { class: "kpis" },
        ...([
          [t("Status"), badge(s.status)],
          [t("Phase"), s.phase ?? "—"],
          [t("Evaluation"), s.result ? badge(s.result) : "—"],
          [t("Requirements"), fmt(d.evaluation?.length ?? null)],
          [t("Findings"), fmt(d.findings?.length ?? null)],
          [t("Agent runs"), `${d.runs.length} · ${fmt(tokens)} tok · ${usd(cost)}`],
        ] as [string, Child][]).map(([l, v]) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v", style: "font-size:15px" }, v))),
      ),
      s.message ? h("p", { class: "err-msg" }, s.message) : "",
    );
    const counts: Record<string, number | undefined> = {
      findings: d.findings?.length,
      sessions: d.tasks.length || undefined,
      threats: d.model?.threats?.length,
      assets: d.assets?.length,
    };
    const tabs = ["overview", "assets", "frameworks", "findings", "sessions", "threats", "spec", "outputs"];
    body.replaceChildren(
      h(
        "div",
        { class: "tabs" },
        ...tabs.map((x) =>
          h("button", { class: x === tab ? "on" : "", onclick: () => ((tab = x), render()) }, t(x), counts[x] ? h("span", { class: "count" }, counts[x]) : null),
        ),
      ),
      view(),
    );
  };

  const view = (): Node => {
    switch (tab) {
      case "overview":
        return overview(d);
      case "findings":
        return findingsView(d, id, refresh);
      case "frameworks":
        return frameworksView(d);
      case "assets":
      case "path": {
        // Assets as a table, or as the map the scan explored (the exploration path).
        if (tab === "path") (tab = "assets"), (assetMode = "map");
        const seg = h("div", { class: "seg", style: "margin-bottom:12px" }, ...(["table", "map"] as const).map((m) => h("button", { class: m === assetMode ? "on" : "", onclick: () => ((assetMode = m), render()) }, t(m))));
        return h("div", {}, seg, assetMode === "map" ? pathView() : assetsView(d));
      }
      case "sessions":
        return sessionsView();
      case "threats":
        return threatsView(d);
      case "spec":
        return specView(d, id);
      case "activity":
      case "broadcast":
        tab = "sessions";
        return sessionsView();
      case "outputs":
        return outputsView(id);
    }
    return h("div");
  };

  const openSession = (task: string) => {
    tab = "sessions";
    session = task;
    render();
  };
  const runState = (r: Run) => (r.status === "running" && d.scan.status !== "running" ? "interrupted" : r.status);

  /** Exploration path: one lane per phase; tasks hang from their phase, and the nodes agents add
   * (`parsentry path add`) grow to the right of the task that found them. */
  const pathView = (): Node => {
    const nodes = d.path?.nodes ?? [];
    if (!nodes.some((n) => n.kind !== "phase" && n.kind !== "task")) {
      return nodes.length || d.assets?.length ? graphView() : stagesView();
    }
    return graphView();
  };
  const graphView = (): Node => {
    // Dismissed leads are not shown: the map is what the scan stands on.
    const nodes = (d.path?.nodes ?? []).filter((n) => n.state !== "dismissed");
    // Assets: the rows of the asset table, one group per service (kind when none). Each group hangs
    // from the inventory that found it and links to the task that evaluated it (assets-<service>).
    const inv = nodes.find((n) => n.kind === "task" && n.label === "inventory") ?? nodes.find((n) => n.id === "phase:inventory");
    const rank = ["Failed", "Needs Review", "Not Run", "Passed"];
    const groups = new Map<string, AssetResult[]>();
    for (const a of (d.assets ?? []).filter((a) => !assetsPdOnly || a.asset.personal_data?.handles)) {
      const g = a.asset.service || t(a.asset.kind);
      groups.set(g, [...(groups.get(g) ?? []), a]);
    }
    const assetEdges: PathEdge[] = [];
    for (const [g, rows] of groups) {
      const id = `assets:${g}`;
      const kinds = [...new Set(rows.map((r) => t(r.asset.kind)))];
      const worst = rows.map((r) => r.result).sort((x, y) => (rank.indexOf(x) + 99) % 99 - ((rank.indexOf(y) + 99) % 99))[0] ?? "";
      nodes.push({ id, kind: "asset", label: `${g} (${rows.length})`, state: worst, task: null, note: [kinds.join(", "), ...rows.slice(0, 20).map((r) => r.asset.name), rows.length > 20 ? "…" : ""].filter(Boolean).join("\n"), ts: "" });
      if (inv) assetEdges.push({ src: inv.id, dst: id, rel: "found" });
      // Its review tasks: assets-<service>, or assets-<service>-NN when batched.
      const svc = rows[0].asset.service;
      for (const n of nodes) if (svc && n.kind === "task" && (n.label === `assets-${svc}` || new RegExp(`^assets-${svc.replace(/[^\w-]/g, "_")}-\\d+$`).test(n.label))) assetEdges.push({ src: id, dst: n.id, rel: "evaluated" });
    }
    const byId = new Map(nodes.map((n) => [n.id, n]));
    const edges = [...(d.path?.edges ?? []), ...assetEdges].filter((e) => byId.has(e.src) && byId.has(e.dst));
    const parent = new Map<string, string>();
    for (const e of edges) if (e.rel !== "next" && !parent.has(e.dst)) parent.set(e.dst, e.src);
    const place = new Map<string, { lane: string; depth: number }>();
    const locate = (id: string, seen = new Set<string>()): { lane: string; depth: number } => {
      const hit = place.get(id);
      if (hit) return hit;
      const n = byId.get(id)!;
      const p = parent.get(id);
      let at = { lane: id, depth: 0 };
      if (n.kind !== "phase" && p && !seen.has(p)) {
        seen.add(id);
        const up = locate(p, seen);
        at = { lane: up.lane, depth: up.depth + 1 };
      }
      place.set(id, at);
      return at;
    };
    nodes.forEach((n) => locate(n.id));
    const lanes = [...new Set(nodes.map((n) => place.get(n.id)!.lane))];
    const runsOf = (task: string) => d.runs.filter((r) => r.task === task);
    const nodeCard = (n: PathNode) => {
      const runs = n.kind === "task" ? runsOf(n.label) : n.kind === "phase" ? d.runs.filter((r) => r.phase === n.label) : [];
      const last = runs.at(-1);
      const live = d.scan.status === "running" && (n.kind === "task" ? last && runState(last) === "running" : n.id === `phase:${d.scan.phase}`);
      const meta =
        n.kind === "task" || n.kind === "phase"
          ? runs.length
            ? `${runs.length} ${t("runs")} · ${ms(runs.reduce((a, r) => a + (r.latency_ms ?? 0), 0))} · ${usd(runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0))}`
            : ""
          : n.kind === "asset"
            ? t(n.state)
            : n.state !== "open"
              ? t(n.state)
            : "";
      const el = h(
        n.kind === "task" || n.kind === "asset" ? "button" : "div",
        {
          class: `pnode k-${n.kind} st-${n.state}${live ? " live" : ""}`,
          "data-id": n.id,
          title: [n.label, n.note].filter(Boolean).join("\n"),
          ...(n.kind === "task" ? { onclick: () => openSession(n.label) } : n.kind === "asset" ? { onclick: () => ((assetMode = "table"), render()) } : {}),
        },
        h("span", { class: "pk" }, t(n.kind)),
        h("span", { class: "pl" }, n.kind === "phase" || (n.kind === "task" && n.label === "audit") ? t(n.label) : n.label),
        meta ? h("span", { class: "sub" }, meta) : "",
        n.task && n.kind !== "task" ? h("span", { class: "sub mono" }, n.task) : "",
      );
      return el;
    };
    const wrap = h("div", { class: "pgraph" });
    for (const lane of lanes) {
      const members = nodes.filter((n) => place.get(n.id)!.lane === lane);
      const depth = Math.max(...members.map((n) => place.get(n.id)!.depth));
      const cols = Array.from({ length: depth + 1 }, (_, i) => h("div", { class: "pcol" }, ...members.filter((n) => place.get(n.id)!.depth === i).map(nodeCard)));
      wrap.append(h("div", { class: "plane" }, ...cols));
    }
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("class", "pedges");
    wrap.prepend(svg);
    const draw = () => {
      if (!wrap.isConnected) return;
      const box = wrap.getBoundingClientRect();
      svg.setAttribute("width", String(wrap.scrollWidth));
      svg.setAttribute("height", String(wrap.scrollHeight));
      svg.replaceChildren();
      const at = (id: string) => wrap.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.getBoundingClientRect();
      for (const e of edges) {
        const a = at(e.src);
        const b = at(e.dst);
        if (!a || !b) continue;
        const down = e.rel === "next";
        const x1 = (down ? a.left + 24 : a.right) - box.left + wrap.scrollLeft;
        const y1 = (down ? a.bottom : a.top + a.height / 2) - box.top;
        const x2 = (down ? b.left + 24 : b.left) - box.left + wrap.scrollLeft;
        const y2 = (down ? b.top : b.top + b.height / 2) - box.top;
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        const c = down ? `M${x1},${y1} C${x1},${(y1 + y2) / 2} ${x2},${(y1 + y2) / 2} ${x2},${y2}` : `M${x1},${y1} C${x1 + 24},${y1} ${x2 - 24},${y2} ${x2},${y2}`;
        path.setAttribute("d", c);
        path.setAttribute("class", `r-${e.rel}`);
        svg.append(path);
      }
    };
    requestAnimationFrame(draw);
    new ResizeObserver(() => requestAnimationFrame(draw)).observe(wrap);
    const legend = h("div", { class: "plegend" }, ...["phase", "task", "asset", "goal", "intent", "fact", "finding", "hint"].map((k) => h("span", { class: `k-${k}` }, h("i"), t(k))));
    return card(t("Exploration path"), h("div", { class: "card-b" }, legend, wrap));
  };

  /** The stages the scan walked, in order, with what each produced (scans recorded before the path graph). */
  const stagesView = (): Node => {
    const live = d.scan.status === "running";
    const runs = [...d.runs].sort((a, b) => a.started.localeCompare(b.started));
    const checks = activity.filter((a) => a.kind === "check");
    const violations = checks.filter((a) => /violation/.test(a.summary)).length;
    const tlc = checks.filter((a) => /running/.test(a.summary)).length;
    type Stage = { key: string; runs: Run[]; at: string; out: Child[] };
    const stages: Stage[] = [];
    for (const r of runs) {
      let st = stages.find((x) => x.key === r.phase);
      if (!st) stages.push((st = { key: r.phase, runs: [], at: r.started, out: [] }));
      st.runs.push(r);
    }
    if (tlc) {
      const at = checks[0].ts;
      const i = stages.findIndex((x) => x.at > at);
      stages.splice(i < 0 ? stages.length : i, 0, { key: "check", runs: [], at, out: [] });
    }
    const counts: Record<string, Child[]> = {
      inventory: [`${fmt(d.assets?.length ?? null)} ${t("assets")}`],
      model: [`${fmt(d.model?.threats?.length ?? null)} ${t("threats")}`, `${fmt(d.model?.requirements?.length ?? null)} ${t("Requirements")}`],
      check: [`${tlc} TLC`, `${violations} ${t("violations")}`],
      conformance: [`${fmt(d.findings?.length ?? null)} ${t("findings")}`],
      translate: [t("Japanese")],
    };
    if (!stages.length) return h("div", { class: "card empty" }, t("No agent sessions yet. In skill mode the calling agent's own transcript is not recorded here."));
    const node = (st: Stage, i: number) => {
      const states = st.runs.map(runState);
      const running = live && i === stages.length - 1;
      const failed = states.some((x) => x === "failed" || x === "error");
      const dur = st.runs.reduce((a, r) => a + (r.latency_ms ?? 0), 0);
      const cost = st.runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0);
      const tasks = [...new Set(st.runs.map((r) => r.task))];
      return h(
        "div",
        { class: `stage${running ? " live" : ""}${failed ? " bad" : ""}` },
        h("div", { class: "stage-h" }, h("span", { class: "stage-n" }, i + 1), h("b", {}, t(st.key)), h("span", { class: "sub mono" }, st.at.slice(11, 19))),
        h("div", { class: "stage-out" }, ...(counts[st.key] ?? []).map((c) => h("span", {}, c))),
        st.runs.length ? h("div", { class: "sub" }, `${st.runs.length} ${t("runs")} · ${ms(dur)} · ${usd(cost)}`) : "",
        tasks.length > 1 || (tasks.length === 1 && tasks[0] !== st.key)
          ? h(
              "div",
              { class: "stage-tasks" },
              ...tasks.map((x) => {
                const last = st.runs.filter((r) => r.task === x).at(-1)!;
                return h("button", { class: `task-chip s-${runState(last)}`, title: `${x} · ${t(runState(last))}`, onclick: () => openSession(x) }, x);
              }),
            )
          : st.runs.length
            ? h("button", { class: "btn outline sm", onclick: () => openSession(tasks[0]) }, t("Open session"))
            : "",
      );
    };
    return card(t("Exploration path"), h("div", { class: "card-b path" }, ...stages.map((st, i) => h("div", { class: "path-step" }, i ? h("span", { class: "path-arrow", "aria-hidden": "true" }, "→") : "", node(st, i)))));
  };

  /** Transcript per task: tool_use paired with its tool_result. */
  const sessionsView = (): Node => {
    const tasks = d.tasks.length ? d.tasks : [...new Set(activity.filter((a) => a.task).map((a) => a.task!))].map((t) => ({ id: t, phase: "", state: "", profile: null, attempts: 0 }));
    // Newest first: by the last run (or activity) of each task.
    const lastAt = (id: string) => d.runs.filter((r) => r.task === id).reduce((m, r) => (r.started > m ? r.started : m), activity.filter((a) => a.task === id).at(-1)?.ts ?? "");
    tasks.sort((a, b) => lastAt(b.id).localeCompare(lastAt(a.id)));
    if (!tasks.length) return h("div", { class: "card empty" }, t("No agent sessions yet. In skill mode the calling agent's own transcript is not recorded here."));
    // "All" gathers what agents reported with `parsentry broadcast`, across every task.
    const reports = activity.filter((a) => a.kind === "broadcast").sort((x, y) => x.seq - y.seq);
    session ??= "*";
    const list = h(
      "div",
      { class: "session-list" },
      h(
        "button",
        { class: session === "*" ? "on" : "", onclick: () => ((session = "*"), render()) },
        h("span", {}, h("b", {}, t("All"))),
        reports.length ? h("span", { class: "sub" }, `${reports.length}`) : null,
      ),
      ...tasks.map((t) => {
        const runs = d.runs.filter((r) => r.task === t.id);
        return h(
          "button",
          { class: t.id === session ? "on" : "", onclick: () => ((session = t.id), render()) },
          h("span", {}, chip(t.id === "audit" ? tx("audit") : t.id), " ", h("span", { class: "sub" }, tx(t.phase))),
          h("span", {}, t.state ? badge(t.state) : null, runs.length ? h("span", { class: "sub" }, ` ${runs.length}×`) : null),
        );
      }),
    );
    if (session === "*") {
      const tr = h(
        "div",
        { class: "transcript" },
        ...(reports.length
          ? reports.map((a) =>
              h(
                "div",
                { class: "step" },
                h("span", { class: "ts" }, a.ts.slice(11, 19)),
                h("div", { class: "report" }, a.task ? h("button", { class: "task-chip", onclick: () => ((session = a.task!), render()) }, a.task) : "", a.tool ? h("span", { class: `bc-chip s-${a.tool}` }, t(a.tool)) : "", md(a.summary, "md tight")),
              ),
            )
          : [h("div", { class: "empty" }, "—")]),
        d.scan.status === "running" ? h("div", { class: "live" }, h("i"), h("i"), h("i"), " streaming") : null,
      );
      requestAnimationFrame(() => (tr.scrollTop = tr.scrollHeight));
      return h("div", { class: "card sessions" }, list, tr);
    }
    const steps = activity.filter((a) => a.task === session && a.kind !== "path");
    const results = new Map(steps.filter((a) => a.kind === "tool_result" && a.tool_use_id).map((a) => [a.tool_use_id!, a]));
    const runs = d.runs.filter((r) => r.task === session);
    const tr = h(
      "div",
      { class: "transcript" },
      runs.length
        ? h(
            "div",
            { class: "meta", style: "padding:8px 0" },
            ...runs.map((r) => h("div", {}, `run #${r.id} · `, chip(r.profile), ` ${r.model ?? ""} · `, badge(r.status), ` · ${ms(r.latency_ms)} · ${fmt(r.input_tokens)} in / ${fmt(r.output_tokens)} out · ${usd(r.cost_usd)}`, r.error ? h("div", { class: "err-msg" }, r.error) : null)),
          )
        : null,
      ...steps
        .filter((a) => !(a.kind === "tool_result" && a.tool_use_id && steps.some((u) => u.kind === "tool_use" && u.tool_use_id === a.tool_use_id)))
        .map((a) => h("div", { class: "step" }, h("span", { class: "ts" }, a.ts.slice(11, 19)), block(a, results.get(a.tool_use_id ?? "")))),
      d.scan.status === "running" && d.tasks.find((t) => t.id === session)?.state === "running" ? h("div", { class: "live" }, h("i"), h("i"), h("i"), " streaming") : null,
    );
    requestAnimationFrame(() => (tr.scrollTop = tr.scrollHeight));
    // Input below the transcript when the session can be continued: a finished Claude session.
    const canReply = d.scan.status !== "running" && runs.some((r) => r.session && /claude/i.test(`${r.model ?? ""} ${r.profile}`));
    if (!canReply) return h("div", { class: "card sessions" }, list, tr);
    const box = h("textarea", { rows: "3", placeholder: t("Message to continue this session"), class: "reply-in" }) as HTMLTextAreaElement;
    const send = h("button", { class: "btn sm" }, t("Send")) as HTMLButtonElement;
    send.onclick = async () => {
      const message = box.value.trim();
      if (!message) return;
      send.disabled = true;
      try {
        await api(`/api/scans/${encodeURIComponent(id)}/sessions/${encodeURIComponent(session!)}/reply`, { method: "POST", headers: { "content-type": "application/json", "x-parsentry": "1" }, body: JSON.stringify({ message }) });
        box.value = "";
        setTimeout(refresh, 1500);
      } catch (e) {
        alert(String((e as Error).message ?? e));
      } finally {
        send.disabled = false;
      }
    };
    return h("div", { class: "card sessions" }, list, h("div", { class: "session-main" }, tr, h("div", { class: "reply" }, box, send)));
  };

  const refresh = async () => {
    try {
      d = await api<Detail>(`/api/scans/${encodeURIComponent(id)}`);
      render();
    } catch {}
  };
  render();

  // Live: SSE replay + tail; reconnects resume from the last seq.
  // ?still renders the current state once (screenshots, printing).
  if (STATIC || currentQuery().has("still")) {
    const r = await fetch(dataUrl(`/api/scans/${encodeURIComponent(id)}/activity`));
    if (r.ok) for (const a of (await r.json()) as Activity[]) if (!seen.has(a.seq)) (seen.add(a.seq), activity.push(a));
    render();
    return;
  }
  const es = new EventSource(`/api/scans/${encodeURIComponent(id)}/stream`);
  let pending: ReturnType<typeof setTimeout> | null = null;
  es.addEventListener("activity", (e) => {
    const a = JSON.parse((e as MessageEvent).data) as Activity;
    if (seen.has(a.seq)) return;
    seen.add(a.seq);
    activity.push(a);
    if (!pending) {
      pending = setTimeout(async () => {
        pending = null;
        if (activity.some((x) => ["phase", "check", "complete", "failover", "path"].includes(x.kind))) await refresh();
        else render();
      }, 300);
    }
  });
  setCleanup(() => es.close());
}

export function block(a: Activity, result?: Activity): Node {
  switch (a.kind) {
    case "tool_use": {
      const det = h("details", { class: "tool" }, h("summary", {}, h("b", {}, a.tool ?? "tool"), h("span", { class: "mono sub" }, a.summary.replace(a.tool ?? "", "").trim()), result ? badge(result.is_error ? "error" : "ok") : h("span", { class: "sub" }, "…")));
      det.addEventListener("toggle", async () => {
        if (!det.open || det.querySelector("pre")) return;
        const [u, r] = await Promise.all([api<any>(`/api/activity/${a.seq}`), result ? api<any>(`/api/activity/${result.seq}`) : null]);
        det.append(h("pre", {}, pretty(u.detail)), r ? h("pre", {}, r.detail ?? r.summary) : "");
      }, { once: false });
      return det;
    }
    case "broadcast":
      return h("div", { class: "report" }, a.tool ? h("span", { class: `bc-chip s-${a.tool}` }, t(a.tool)) : "", md(a.summary, "md tight"));
    case "thinking":
      return lazyText(a, "thinking");
    case "text":
      return lazyText(a, "textblock");
    case "result":
      return h("div", { class: `result ${a.is_error ? "err" : ""}` }, md(a.summary, "md tight"));
    case "tool_result":
      return h("div", { class: a.is_error ? "err-msg" : "sub" }, a.summary);
    case "guard":
      return guardLine(a.summary);
    default:
      return h("div", { class: "sub mono" }, a.summary);
  }
}
export function lazyText(a: Activity, cls: string) {
  const el = h("div", { class: cls }, md(a.summary, "md tight"));
  if (a.summary.length >= 190 || a.summary.endsWith("…")) {
    const more = h("button", { class: "btn outline sm", style: "margin-top:4px", onclick: async () => {
      const full = await api<any>(`/api/activity/${a.seq}`);
      el.replaceChildren(md(full.detail ?? a.summary, "md tight"));
    } }, "more");
    return h("div", {}, el, more);
  }
  return el;
}
export const pretty = (s: string | null) => {
  try {
    return JSON.stringify(JSON.parse(s ?? ""), null, 2);
  } catch {
    return s ?? "";
  }
};

/** Minimal Markdown for agent-written text: headings, bullets, numbered lists, fences, paragraphs,
 * **bold**, *italic*, `code`. Builds DOM text nodes only, so agent output never becomes HTML. */
export function md(src: string, cls = "md"): HTMLElement {
  const inline = (line: string): Node[] =>
    line
      .split(/(\*\*[^*]+\*\*|`[^`]+`|(?<![\w*])\*[^*\s][^*]*\*(?![\w*]))/)
      .filter(Boolean)
      .map((p) =>
        p.length > 4 && p.startsWith("**") && p.endsWith("**")
          ? h("b", {}, p.slice(2, -2))
          : p.length > 2 && p.startsWith("`") && p.endsWith("`")
            ? h("code", {}, p.slice(1, -1))
            : p.length > 2 && p.startsWith("*") && p.endsWith("*")
              ? h("i", {}, p.slice(1, -1))
              : document.createTextNode(p),
      );
  const out = h("div", { class: cls });
  let list: HTMLElement | null = null;
  let fence: string[] | null = null;
  for (const raw of src.split("\n")) {
    const line = raw.trimEnd();
    if (/^\s*```/.test(line)) {
      if (fence) out.append(h("pre", {}, fence.join("\n"))), (fence = null);
      else (fence = []), (list = null);
      continue;
    }
    if (fence) {
      fence.push(raw);
      continue;
    }
    const b = /^\s*(?:[-*]|(\d+)\.) (.*)$/.exec(line);
    if (b) {
      const tag = b[1] ? "ol" : "ul";
      if (!list || list.tagName.toLowerCase() !== tag) out.append((list = h(tag)));
      list.append(h("li", {}, ...inline(b[2])));
      continue;
    }
    list = null;
    const hd = /^(#{1,4}) (.*)$/.exec(line);
    if (hd) out.append(h(hd[1].length === 1 ? "h2" : "h3", {}, ...inline(hd[2])));
    else if (line.trim()) out.append(h("p", {}, ...inline(line)));
  }
  if (fence) out.append(h("pre", {}, fence.join("\n")));
  return out;
}
