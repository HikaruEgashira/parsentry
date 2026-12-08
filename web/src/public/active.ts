import { t } from "./i18n";
import { api, badge, h, hint } from "./core";
import { every } from "./discovery";

// ---- Active verification: opt-in targets for one scan ----------------------------------
export type ActiveTarget = { target: string; level: "read" | "probe-unauth" };
export type ActiveGroup = { id: string; label: string; kind: string; targets: string[] };

/** The host of a URL or `url:` input, or a bare host. */
export function hostOf(s: string): string | null {
  const u = s.replace(/^url:/, "");
  if (/^https?:\/\//i.test(u)) {
    try {
      return new URL(u).host.toLowerCase();
    } catch {
      return null;
    }
  }
  return /^(\*\.)?[a-z0-9-]+(\.[a-z0-9-]+)+(:\d{1,5})?$/i.test(u) ? u.toLowerCase() : null;
}

/** Candidate targets, grouped: by discovery group (component / tag) and by host. */
export function activeGroups(inputs: string[], graph: { nodes: { id: string; name: string; key: string; input: string | null }[]; groups: { id: string; kind: string; label: string; members: string[] }[] } | null): ActiveGroup[] {
  const hostsOf = (vals: (string | null | undefined)[]) => [...new Set(vals.map((v) => (v ? hostOf(v) : null)).filter((h): h is string => !!h))];
  const fromInputs = hostsOf(inputs);
  const out: ActiveGroup[] = [];
  const byId = new Map((graph?.nodes ?? []).map((n) => [n.id, n]));
  for (const g of graph?.groups ?? []) {
    if (g.kind === "same-as") continue;
    const targets = hostsOf(g.members.flatMap((m) => [byId.get(m)?.input, byId.get(m)?.key, byId.get(m)?.name]));
    if (targets.length) out.push({ id: `g:${g.id}`, label: g.label, kind: g.kind, targets });
  }
  const all = [...new Set([...fromInputs, ...out.flatMap((g) => g.targets)])].sort();
  for (const h of all) out.push({ id: `h:${h}`, label: h, kind: "host", targets: [h] });
  return out;
}

/** The "Active" section of the start dialog: nothing selected by default. */
export function activeSection(inputs: () => string[]): { el: HTMLElement; selected: () => ActiveTarget[] } {
  const chosen = new Map<string, ActiveTarget["level"]>();
  let groups: ActiveGroup[] = [];
  const body = h("div", { style: "display:grid;gap:4px" });
  const draw = () => {
    const allOn = groups.length > 0 && groups.every((g) => chosen.has(g.id));
    body.replaceChildren(
      groups.length
        ? h("label", { style: "display:flex;gap:6px;align-items:center;font-weight:400" }, h("input", { type: "checkbox", checked: allOn, onchange: (e: Event) => ((e.target as HTMLInputElement).checked ? groups.forEach((g) => chosen.set(g.id, chosen.get(g.id) ?? "read")) : chosen.clear(), draw()) }), t("Select all"))
        : h("span", { class: "sub" }, t("No hosts or URLs among the inputs or the discovery groups.")),
      ...groups.map((g) => {
        const level = h("select", { disabled: !chosen.has(g.id), onchange: (e: Event) => chosen.set(g.id, (e.target as HTMLSelectElement).value as ActiveTarget["level"]) }, ...(["read", "probe-unauth"] as const).map((l) => h("option", { value: l, selected: chosen.get(g.id) === l }, t(l))));
        return h(
          "div",
          { style: "display:flex;gap:8px;align-items:center;flex-wrap:wrap" },
          h("label", { style: "display:flex;gap:6px;align-items:center;font-weight:400;margin:0" }, h("input", { type: "checkbox", checked: chosen.has(g.id), onchange: (e: Event) => ((e.target as HTMLInputElement).checked ? chosen.set(g.id, "read") : chosen.delete(g.id), draw()) }), h("span", { class: "badge plain" }, t(g.kind)), h("b", {}, g.label)),
          level,
          h("span", { class: "sub mono" }, g.targets.join(", ")),
        );
      }),
    );
  };
  const load = async () => {
    const graph = await api<any>("/api/graph").catch(() => null);
    groups = activeGroups(inputs(), graph);
    draw();
  };
  load();
  const el = h(
    "details",
    {},
    h("summary", {}, h("b", {}, t("Active verification")), " ", hint(t("Off by default. Only the selected targets, only GET / HEAD / OPTIONS without credentials, rate-limited; probe-unauth also checks that protected endpoints refuse requests without credentials."))),
    h("div", { style: "display:flex;gap:6px;margin:6px 0" }, h("button", { class: "btn outline sm", onclick: load }, t("Refresh from inputs"))),
    body,
  );
  const selected = (): ActiveTarget[] => {
    const best = new Map<string, ActiveTarget["level"]>();
    for (const g of groups) {
      const l = chosen.get(g.id);
      if (!l) continue;
      for (const x of g.targets) if (best.get(x) !== "probe-unauth") best.set(x, l);
    }
    return [...best].map(([target, level]) => ({ target, level }));
  };
  return { el, selected };
}
