// parsentry local screen. Plain DOM; routes: / (dashboard), /scans/:id,
// /records (every harness run), /harness (profiles, health, usage).

import { lang, t, setLang } from "./i18n";
import { STATIC, app, card, cleanup, disposeFields, h, table, setCleanup } from "./core";
import { dashboard } from "./dashboard";
import { block, scanPage } from "./scan";
import { overview } from "./views";
import { crossFindingsPage } from "./findings";
import { type Scopes, discoveryPage, every } from "./discovery";
import { harnessPage, recordsPage } from "./logs";

// ---- shell ------------------------------------------------------------------

const ICONS: Record<string, string> = {
  dashboard: '<svg viewBox="0 0 24 24"><rect x="3" y="3" width="7" height="9" rx="1"/><rect x="14" y="3" width="7" height="5" rx="1"/><rect x="14" y="12" width="7" height="9" rx="1"/><rect x="3" y="16" width="7" height="5" rx="1"/></svg>',
  findings: '<svg viewBox="0 0 24 24"><path d="M12 3 3 20h18z"/><path d="M12 10v4M12 17v.5"/></svg>',
  records: '<svg viewBox="0 0 24 24"><path d="M4 6h16M4 12h16M4 18h10"/></svg>',
  discovery: '<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/></svg>',
  harness: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M9 9h6v6H9z"/></svg>',
  sandbox: '<svg viewBox="0 0 24 24"><path d="M12 3 4 6v6c0 4.5 3.4 8.3 8 9 4.6-.7 8-4.5 8-9V6z"/></svg>',
};
export function nav(active: string) {
  const items: [string, string, string][] = [["/", t("Dashboard"), "dashboard"], ["/discovery", t("Discovery"), "discovery"], ["/findings", t("Findings"), "findings"], ["/records", t("Records"), "records"], ["/harness", t("Harness"), "harness"]];
  const n = document.getElementById("nav")!;
  n.replaceChildren(
    ...items.map(([href, label, icon]) => {
      const a = h("a", { href, class: active === icon ? "on" : "" });
      a.innerHTML = ICONS[icon];
      a.append(t(label));
      return a;
    }),
  );
}
document.getElementById("lang")!.addEventListener("click", () => {
  setLang(lang === "ja" ? "en" : "ja");
  document.documentElement.lang = lang;
  try {
    localStorage.setItem("parsentry-lang", lang);
  } catch {}
  route();
});
document.getElementById("theme")!.addEventListener("click", () => {
  const cur = document.documentElement.dataset.theme ?? (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  const next = cur === "dark" ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem("parsentry-theme", next);
  } catch {}
});

export const currentPath = () => (STATIC ? location.hash.slice(1).split("?")[0] || "/" : location.pathname);
export const currentQuery = () => new URLSearchParams(STATIC ? location.hash.split("?")[1] ?? "" : location.search);
export function navigate(path: string) {
  if (STATIC) {
    location.hash = path; // hashchange routes
    return;
  }
  history.pushState(null, "", path);
  route();
}
window.addEventListener("popstate", route);
window.addEventListener("hashchange", () => STATIC && route());
document.addEventListener("click", (e) => {
  const a = (e.target as HTMLElement).closest("a");
  // Only in-app links route here: not downloads, blob: URLs or other protocols.
  if (a && a.origin === location.origin && /^https?:$/.test(a.protocol) && !a.target && !a.hasAttribute("download") && !a.getAttribute("href")?.startsWith("#")) {
    e.preventDefault();
    navigate(a.pathname);
  }
});

export function route() {
  cleanup?.();
  setCleanup(null);
  queueMicrotask(disposeFields);
  const p = currentPath();
  const m = p.match(/^\/scans\/([^/]+)$/);
  if (m) {
    nav("dashboard");
    void scanPage(decodeURIComponent(m[1]));
  } else if (p === "/findings") {
    nav("findings");
    void crossFindingsPage();
  } else if (p === "/records") {
    nav("records");
    void recordsPage();
  } else if (p === "/discovery") {
    nav("discovery");
    void discoveryPage();
  } else if (p === "/sandbox") {
    navigate("/harness#logs");
  } else if (p === "/harness") {
    nav("harness");
    void harnessPage();
  } else {
    nav("dashboard");
    void dashboard();
  }
}

export const fail = (x: unknown) => app.replaceChildren(h("p", { class: "err-msg" }, String((x as Error).message ?? x)));

route();

// ---- demo tour (static demo only) -------------------------------------------
// A guided walk over the bundled scans: each step routes, waits for its target,
// rings it and explains it. Dismissal is remembered per browser.

const TOUR: { path: string; sel: string; en: [string, string]; ja: [string, string] }[] = [
  { path: "/", sel: "#app table", en: ["Scans", "Each row is a scan of a bundled example. Open one to see its evidence."], ja: ["スキャン", "同梱の例をスキャンした結果です。開くと根拠まで辿れます。"] },
  { path: "/scans/privacy-service-943ce0ddb2?tab=overview", sel: ".tabs", en: ["One scan", "Tabs go from requirements to evidence: assets, frameworks, findings, the model and every agent session."], ja: ["1 件のスキャン", "タブは要件から根拠へ進みます。資産、基準、指摘、モデル、エージェントの記録。"] },
  { path: "/scans/privacy-service-943ce0ddb2?tab=assets", sel: "#app .card", en: ["Assets", "Every endpoint and table that handles personal data, judged against each rule of the privacy policy."], ja: ["資産", "個人情報を扱うエンドポイントとテーブルを、プライバシーポリシーの規則ごとに判定します。"] },
  { path: "/scans/privacy-service-943ce0ddb2?tab=frameworks", sel: "#app .card", en: ["Frameworks", "The same results, rolled up per criterion of SOC 2, ISO/IEC 42001, FedRAMP and more."], ja: ["基準", "同じ結果を SOC 2、ISO/IEC 42001、FedRAMP などの基準ごとに集計します。"] },
  { path: "/scans/release-pipeline-bd7eca64d8?tab=findings", sel: "#app .card", en: ["Findings", "A broken requirement comes with the exact steps that break it. Open one to replay the counterexample."], ja: ["指摘", "破れた要件には、破れる手順が付きます。開くと反例を再生できます。"] },
  { path: "/scans/release-pipeline-bd7eca64d8?tab=spec", sel: "#app .card", en: ["Spec", "The TLA+ model the agent wrote, for the design and for the code. The model checker runs on these."], ja: ["仕様", "エージェントが書いた TLA+ のモデルです。設計とコードの両方。モデル検査器はこれを検査します。"] },
  { path: "/scans/release-pipeline-bd7eca64d8?tab=sessions", sel: "#app .card", en: ["Sessions", "Every agent session, tool call and token, recorded on your machine."], ja: ["セッション", "エージェントのセッション、ツール呼び出し、トークンをすべて手元に記録します。"] },
  { path: "/discovery", sel: "#app .card", en: ["Discovery", "Scopes (paths, repositories, organisations, URLs, keywords) are explored passively; what they turn up becomes candidates. A human picks what to scan."], ja: ["自動探索", "スコープ (パス・リポジトリ・組織・URL・キーワード) を受動的に探索し、見つかったものが候補になります。何をスキャンするかは人が選びます。"] },
];

function tour(start = 0) {
  let i = start;
  const veil = h("div", { class: "tour-ring" });
  const pop = h("div", { class: "tour-pop", role: "dialog" });
  document.body.append(veil, pop);
  const end = () => {
    veil.remove();
    pop.remove();
    removeEventListener("resize", place);
    removeEventListener("keydown", key);
    try {
      localStorage.setItem("parsentry-tour", "done");
    } catch {}
  };
  let target: Element | null = null;
  function place() {
    if (!target) return;
    const r = target.getBoundingClientRect();
    const pad = 6;
    Object.assign(veil.style, { top: `${r.top - pad}px`, left: `${r.left - pad}px`, width: `${r.width + pad * 2}px`, height: `${Math.min(r.height, innerHeight * 0.6) + pad * 2}px` });
    const w = Math.min(340, innerWidth - 32);
    const below = r.top + Math.min(r.height, innerHeight * 0.6) + 18;
    const top = below + 180 < innerHeight ? below : Math.max(16, r.top - 190);
    Object.assign(pop.style, { width: `${w}px`, top: `${top}px`, left: `${Math.min(Math.max(16, r.left), innerWidth - w - 16)}px` });
  }
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") end();
    if (e.key === "ArrowRight") go(i + 1);
    if (e.key === "ArrowLeft") go(i - 1);
  };
  addEventListener("resize", place);
  addEventListener("keydown", key);
  async function go(n: number) {
    if (n < 0) return;
    if (n >= TOUR.length) return end();
    i = n;
    const s = TOUR[i];
    if (location.hash.slice(1) !== s.path) navigate(s.path);
    pop.classList.remove("in");
    veil.classList.remove("in");
    for (let k = 0; k < 60; k++) {
      await new Promise((r) => setTimeout(r, 50));
      target = document.querySelector(s.sel);
      if (target && (k > 4 || location.hash.slice(1) === s.path)) break;
    }
    if (!target) return go(i + 1);
    target.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    await new Promise((r) => setTimeout(r, 350));
    const [title, body] = lang === "ja" ? s.ja : s.en;
    pop.replaceChildren(
      h("div", { class: "tour-step" }, `${i + 1} / ${TOUR.length}`),
      h("b", {}, title),
      h("p", {}, body),
      h(
        "div",
        { class: "tour-actions" },
        h("button", { class: "btn outline sm", onclick: end }, t("Skip")),
        h("span", { style: "flex:1" }),
        i > 0 ? h("button", { class: "btn outline sm", onclick: () => go(i - 1) }, t("Back")) : "",
        h("button", { class: "btn sm", onclick: () => go(i + 1) }, i === TOUR.length - 1 ? t("Done") : t("Next")),
      ),
    );
    place();
    veil.classList.add("in");
    pop.classList.add("in");
  }
  void go(i);
}

if (STATIC) {
  // A way back to the landing page, and the tour.
  const back = h("a", { href: "../", target: "_self", class: "btn outline sm back-site" }, t("← Back to site"));
  const again = h("button", { class: "btn sm", onclick: () => tour(0) }, t("Tour"));
  const bar = document.querySelector(".topbar")!;
  bar.append(h("span", { style: "flex:1" }), h("span", { class: "demo-tag" }, t("Read-only demo")), again, back);
  let seen = false;
  try {
    seen = localStorage.getItem("parsentry-tour") === "done";
  } catch {}
  if (!seen && !currentQuery().has("still")) setTimeout(() => tour(0), 600);
}
