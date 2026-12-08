import { type Run, type Scan } from "./types";
import { t } from "./i18n";
import { type Child, STATIC, ago, api, app, badge, card, cleanup, crumbs, fmt, h, num, short, table, usd, setCleanup } from "./core";
import { type Scopes, scopesCard } from "./discovery";
import { bytes } from "./logs";
import { fail, route } from "./app";

// ---- dashboard --------------------------------------------------------------

/** Bars over time, ledger-style: one bar per bucket, stacked by series; hover shows each part. */
export function barChart(title: string, series: { name: string; cls: string }[], buckets: { at: number; v: number[] }[], width: number, fmtV: (n: number) => string, label: (at: number) => string): Node {
  const tot = (b: { v: number[] }) => b.v.reduce((a, x) => a + x, 0);
  const max = Math.max(1, ...buckets.map(tot));
  const H = 120;
  const bw = width / buckets.length;
  const el = (tag: string, attrs: Record<string, string | number>, text?: string) => {
    const n = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
    if (text) n.textContent = text;
    return n;
  };
  const svg = el("svg", { viewBox: `0 0 ${width} ${H + 18}`, class: "bars", role: "img", "aria-label": title });
  buckets.forEach((b, i) => {
    const g = el("g", {});
    let y = H;
    b.v.forEach((v, j) => {
      if (!v) return;
      const hgt = Math.max(1, (v / max) * H);
      y -= hgt;
      g.append(el("rect", { x: i * bw + bw * 0.15, y, width: Math.max(1, bw * 0.7), height: hgt, class: series[j].cls }));
    });
    g.append(el("title", {}, [label(b.at), ...series.map((s2, j) => `${s2.name} ${fmtV(b.v[j])}`)].join("\n")));
    svg.append(g);
  });
  svg.append(el("line", { x1: 0, x2: width, y1: H + 0.5, y2: H + 0.5, class: "axis" }));
  for (const i of [0, Math.floor(buckets.length / 2), buckets.length - 1]) svg.append(el("text", { x: i * bw + bw / 2, y: H + 14, "text-anchor": i === 0 ? "start" : i === buckets.length - 1 ? "end" : "middle" }, label(buckets[i].at)));
  const total = buckets.reduce((a, b) => a + tot(b), 0);
  return h(
    "figure",
    { class: "chart" },
    h("figcaption", {}, h("span", {}, title, ...(series.length > 1 ? series.map((s2) => h("span", { class: `key ${s2.cls}` }, s2.name)) : [])), h("b", {}, fmtV(total))),
    svg,
  );
}

export let chartRange: "24h" | "7d" | "30d" = "24h";
/** Token and cost use per hour (24h) or per day (7d, 30d), from the harness runs. */
export function usageCharts(runs: Run[], net: { ts: string; up: number; down: number }[]): Node {
  const wrap = h("div", { class: "charts" });
  const draw = () => {
    const hour = 36e5;
    const step = chartRange === "24h" ? hour : 24 * hour;
    const n = chartRange === "24h" ? 24 : chartRange === "7d" ? 7 : 30;
    const end = Math.floor(Date.now() / step) * step;
    const at = Array.from({ length: n }, (_, i) => end - (n - 1 - i) * step);
    const netBucket = () => {
      const out = at.map((a) => ({ at: a, v: [0, 0] }));
      for (const r of net) {
        const i = Math.floor((Math.floor(Date.parse(r.ts) / step) * step - at[0]) / step);
        if (i >= 0 && i < n) (out[i].v[0] += r.up), (out[i].v[1] += r.down);
      }
      return out;
    };
    const bucket = (vs: ((r: Run) => number)[]) => {
      const out = at.map((a) => ({ at: a, v: vs.map(() => 0) }));
      for (const r of runs) {
        const i = Math.floor((Math.floor(Date.parse(r.started) / step) * step - at[0]) / step);
        if (i >= 0 && i < n) vs.forEach((v, j) => (out[i].v[j] += v(r)));
      }
      return out;
    };
    const lab = (a: number) => {
      const d = new Date(a);
      return chartRange === "24h" ? `${String(d.getHours()).padStart(2, "0")}:00` : `${d.getMonth() + 1}/${d.getDate()}`;
    };
    const range = h("div", { class: "seg" }, ...(["24h", "7d", "30d"] as const).map((r) => h("button", { class: r === chartRange ? "on" : "", onclick: () => ((chartRange = r), draw()) }, r)));
    wrap.replaceChildren(
      h("div", { class: "charts-bar" }, range),
      h(
        "div",
        { class: "charts-row" },
        barChart(
          t("Tokens"),
          [
            { name: t("In"), cls: "s1" },
            { name: t("Out"), cls: "s2" },
            { name: t("Cache read"), cls: "s3" },
            { name: t("Cache write"), cls: "s4" },
          ],
          bucket([(r) => r.input_tokens, (r) => r.output_tokens, (r) => r.cache_read, (r) => r.cache_write]),
          960,
          fmt,
          lab,
        ),
        barChart(t("Cost"), [{ name: t("Cost"), cls: "s1" }], bucket([(r) => r.cost_usd ?? 0]), 480, usd, lab),
        barChart(t("Network"), [{ name: t("Sent"), cls: "s1" }, { name: t("Received"), cls: "s2" }], netBucket(), 480, (n) => bytes(n) || "0 B", lab),
      ),
    );
  };
  draw();
  return wrap;
}

export async function dashboard() {
  crumbs.replaceChildren(h("b", {}, t("Dashboard")));
  const [scans, sum, sc] = await Promise.all([
    api<Scan[]>("/api/scans"),
    api<{ scans: any; runs: any }>("/api/summary"),
    api<Scopes>("/api/scopes").catch(() => ({ scopes: [] }) as Scopes),
  ]).catch((x) => (fail(x), [null, null, null] as const));
  if (!scans || !sum || !sc) return;
  const kpi = (l: string, v: Child) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v" }, v));
  const [runs, net] = await Promise.all([
    api<Run[]>("/api/runs/usage").catch(() => [] as Run[]),
    STATIC ? Promise.resolve([]) : api<{ ts: string; up: number; down: number }[]>("/api/bandwidth").catch(() => []),
  ]);
  app.replaceChildren(
    h("h1", {}, t("Dashboard")),
    usageCharts(runs, net),
    h(
      "div",
      { class: "kpis" },
      kpi(t("Scans"), fmt(sum.scans?.n ?? 0)),
      kpi(t("Failed evaluations"), fmt(sum.scans?.failed ?? 0)),
      kpi(t("Findings"), fmt(sum.scans?.findings ?? 0)),
      kpi(t("Harness runs"), fmt(sum.runs?.n ?? 0)),
      kpi(t("Tokens (in / out)"), `${fmt(sum.runs?.input_tokens ?? 0)} / ${fmt(sum.runs?.output_tokens ?? 0)}`),
      kpi(t("Cost"), usd(sum.runs?.cost_usd ?? 0)),
    ),
    h(
      "div",
      { class: "grid cols-main" },
      card(
        t("Scans"),
        scans.length
          ? table(
              [t("Inputs"), t("Status"), t("Phase"), t("Evaluation"), [t("Findings"), "num"], t("Updated")],
              scans.map((s) => [
                h("a", { href: `/scans/${encodeURIComponent(s.id)}` }, short(s.inputs)),
                badge(s.status),
                s.phase ?? "—",
                s.result ? badge(s.result) : "—",
                num(s.findings === null ? "—" : `${s.findings}${s.errors ? ` (${s.errors} err)` : ""}`),
                h("span", { class: "sub" }, ago(s.updated)),
              ]),
            )
          : h("div", { class: "empty" }, t("No scans yet.")),
        h("a", { href: "/records", class: "sub" }, `${t("Records")} →`),
      ),
      STATIC ? card(t("Scopes"), h("div", { class: "card-b sub" }, t("This is a read-only demo of scans run on the bundled examples. Install parsentry to scan your own systems."))) : scopesCard(sc, true),
    ),
  );
  const timer = setInterval(async () => {
    if (scans.some((s) => s.status === "running")) route();
  }, 3000);
  setCleanup(() => clearInterval(timer));
}
