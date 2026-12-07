// Discovery as an ontology on screen: the worker's graph (`parsentry discover graph --json`)
// folded into units and laid out with a small force simulation. Pure, so it is tested
// without a browser.

export type Entity = { id: string; type: string; name: string; source: string; key: string; input: string | null; tags: string[] };
export type Relation = { src: string; rel: string; dst: string; source: string; evidence: string };
export type Group = { id: string; kind: "same-as" | "component" | "tag"; label: string; members: string[]; inputs: string[] };
export type Graph = { nodes: Entity[]; edges: Relation[]; groups: Group[] };

/** What is drawn: one identity (same-as merged), or a folded component. */
export type Unit = { id: string; label: string; type: string; entities: Entity[]; inputs: string[]; component?: string; folded: boolean; x: number; y: number };
export type Link = { a: string; b: string; rels: Relation[] };

/** Components with more identities than this start folded. */
export const FOLD_OVER = 6;

const uniq = (xs: string[]) => [...new Set(xs)].sort();

/**
 * Fold the graph: same-as entities are one unit; a component with more than FOLD_OVER
 * identities is one unit unless toggled open (smaller ones start open; toggling folds them).
 */
export function fold(g: Graph, toggled: Set<string>): { units: Unit[]; links: Link[] } {
  const byId = new Map(g.nodes.map((e) => [e.id, e]));
  const identity = new Map<string, string>();
  const ident = new Map<string, Group>();
  for (const s of g.groups.filter((x) => x.kind === "same-as")) {
    ident.set(s.id, s);
    for (const m of s.members) identity.set(m, s.id);
  }
  const idOf = (e: string) => identity.get(e) ?? e;
  const unitOf = new Map<string, string>();
  const units = new Map<string, Unit>();
  for (const c of g.groups.filter((x) => x.kind === "component")) {
    const ids = new Set(c.members.map(idOf));
    const folded = ids.size > FOLD_OVER !== toggled.has(c.id);
    if (!folded) {
      for (const m of c.members) unitOf.set(m, idOf(m)), units.has(idOf(m)) || units.set(idOf(m), { id: idOf(m), label: "", type: "", entities: [], inputs: [], component: c.id, folded: false, x: 0, y: 0 });
      continue;
    }
    units.set(c.id, { id: c.id, label: c.label, type: "group", entities: c.members.map((m) => byId.get(m)!).filter(Boolean), inputs: c.inputs, component: c.id, folded: true, x: 0, y: 0 });
    for (const m of c.members) unitOf.set(m, c.id);
  }
  for (const e of g.nodes) {
    const u = unitOf.get(e.id) ?? idOf(e.id);
    unitOf.set(e.id, u);
    const unit = units.get(u) ?? { id: u, label: "", type: "", entities: [], inputs: [], folded: false, x: 0, y: 0 };
    units.set(u, unit);
    if (!unit.folded) unit.entities.push(e);
  }
  for (const u of units.values()) {
    if (u.folded) continue;
    const s = ident.get(u.id);
    const first = u.entities[0];
    u.label = s ? s.label : (first?.name ?? u.id);
    u.type = first?.type ?? "";
    u.inputs = s ? s.inputs : uniq(u.entities.flatMap((e) => (e.input ? [e.input] : [])));
  }
  const links = new Map<string, Link>();
  for (const r of g.edges) {
    const a = unitOf.get(r.src);
    const b = unitOf.get(r.dst);
    if (!a || !b || a === b) continue;
    const k = a < b ? `${a}\n${b}` : `${b}\n${a}`;
    const l = links.get(k) ?? { a, b, rels: [] };
    l.rels.push(r);
    links.set(k, l);
  }
  return { units: [...units.values()].sort((x, y) => x.id.localeCompare(y.id)), links: [...links.values()] };
}

/** Label size on screen, in px; the layout reserves room for it so labels never overlap. */
export const FONT = 12;
const CHAR = FONT * 0.62;
const GAP = 48;

/** The name shown on the graph: the host is dropped, and a member of an org drops the org. */
export function shortLabel(u: Pick<Unit, "label" | "type" | "folded">): string {
  const l = u.label.replace(/^https?:\/\//, "").replace(/^(github\.com|gitlab\.com)\//, "");
  return u.type === "repository" && !u.folded ? l.slice(l.lastIndexOf("/") + 1) || l : l;
}

/** Radius of a unit's mark: a folded group grows with its size. */
export const radius = (u: Pick<Unit, "folded" | "entities">) => (u.folded ? 13 + Math.min(11, Math.sqrt(u.entities.length) * 1.6) : 6);

/** The box a unit takes: its mark and its label to the right. */
export function box(u: Unit): { x0: number; y0: number; x1: number; y1: number } {
  const r = radius(u);
  return { x0: u.x - r - 3, y0: u.y - Math.max(r, FONT * 0.75) - 3, x1: u.x + r + 6 + shortLabel(u).length * CHAR, y1: u.y + Math.max(r, FONT * 0.75) + 3 };
}

/** Connected components of the units under the links, largest first. */
export function components(units: Unit[], links: Link[]): Unit[][] {
  const parent = new Map(units.map((u) => [u.id, u.id]));
  const find = (x: string): string => (parent.get(x) === x ? x : (parent.set(x, find(parent.get(x)!)), parent.get(x)!));
  for (const l of links) if (parent.has(l.a) && parent.has(l.b)) parent.set(find(l.a), find(l.b));
  const out = new Map<string, Unit[]>();
  for (const u of units) out.set(find(u.id), [...(out.get(find(u.id)) ?? []), u]);
  return [...out.values()].sort((a, b) => b.length - a.length || a[0].id.localeCompare(b[0].id));
}

/** Force layout of one connected component (deterministic), then labels pushed apart. */
function solve(units: Unit[], links: Link[], iterations: number) {
  const n = units.length;
  const k = 70;
  const idx = new Map(units.map((u, i) => [u.id, i]));
  const r0 = Math.max(k, Math.sqrt(n) * k * 0.6);
  units.forEach((u, i) => {
    const a = (2 * Math.PI * i) / n;
    u.x = n === 1 ? 0 : r0 * Math.cos(a) * (1 + (i % 3) * 0.1);
    u.y = n === 1 ? 0 : r0 * Math.sin(a) * (1 + (i % 3) * 0.1);
  });
  const dx = new Float64Array(n);
  const dy = new Float64Array(n);
  let temp = r0;
  for (let it = 0; it < iterations && n > 1; it++) {
    dx.fill(0);
    dy.fill(0);
    for (let i = 0; i < n; i++)
      for (let j = i + 1; j < n; j++) {
        let x = units[i].x - units[j].x;
        let y = units[i].y - units[j].y;
        let d2 = x * x + y * y;
        if (d2 < 0.01) (x = 0.1 * (i - j)), (y = 0.1), (d2 = x * x + y * y);
        const f = (k * k) / d2;
        (dx[i] += x * f), (dy[i] += y * f), (dx[j] -= x * f), (dy[j] -= y * f);
      }
    for (const l of links) {
      const i = idx.get(l.a);
      const j = idx.get(l.b);
      if (i === undefined || j === undefined) continue;
      const x = units[i].x - units[j].x;
      const y = units[i].y - units[j].y;
      const d = Math.sqrt(x * x + y * y) || 0.01;
      const f = d / k;
      (dx[i] -= x * f), (dy[i] -= y * f), (dx[j] += x * f), (dy[j] += y * f);
    }
    for (let i = 0; i < n; i++) {
      dx[i] -= units[i].x * 0.02;
      dy[i] -= units[i].y * 0.02;
      const d = Math.sqrt(dx[i] * dx[i] + dy[i] * dy[i]) || 1;
      const step = Math.min(d, temp);
      units[i].x += (dx[i] / d) * step;
      units[i].y += (dy[i] / d) * step;
    }
    temp = Math.max(1, temp * 0.97);
  }
  // Labels: push overlapping boxes apart along the shorter overlap until none overlap.
  for (let it = 0; it < 400; it++) {
    let moved = false;
    for (let i = 0; i < n; i++)
      for (let j = i + 1; j < n; j++) {
        const a = box(units[i]);
        const b = box(units[j]);
        const ox = Math.min(a.x1, b.x1) - Math.max(a.x0, b.x0);
        const oy = Math.min(a.y1, b.y1) - Math.max(a.y0, b.y0);
        if (ox <= 0 || oy <= 0) continue;
        moved = true;
        const s = (units[i].y < units[j].y || (units[i].y === units[j].y && i < j) ? -1 : 1) * (oy / 2 + 0.5);
        const t = (units[i].x < units[j].x ? -1 : 1) * (ox / 2 + 0.5);
        if (oy <= ox) (units[i].y += s), (units[j].y -= s);
        else (units[i].x += t), (units[j].x -= t);
      }
    if (!moved) break;
  }
}

/**
 * Layout: each connected component is solved on its own, then the components are packed
 * in rows (largest first) toward the given width/height ratio. Coordinates start at 0.
 */
export function layout(units: Unit[], links: Link[], aspect = 1.6, iterations = 300): { width: number; height: number } {
  if (!units.length) return { width: 0, height: 0 };
  const parts = components(units, links).map((us) => {
    const ids = new Set(us.map((u) => u.id));
    solve(us, links.filter((l) => ids.has(l.a) && ids.has(l.b)), iterations);
    const bs = us.map(box);
    const x0 = Math.min(...bs.map((b) => b.x0));
    const y0 = Math.min(...bs.map((b) => b.y0));
    for (const u of us) (u.x -= x0), (u.y -= y0);
    return { us, w: Math.max(...bs.map((b) => b.x1)) - x0, h: Math.max(...bs.map((b) => b.y1)) - y0 };
  });
  parts.sort((a, b) => b.h - a.h || b.w - a.w);
  const area = parts.reduce((s, p) => s + (p.w + GAP) * (p.h + GAP), 0);
  const rowW = Math.max(...parts.map((p) => p.w), Math.sqrt(area * aspect));
  let x = 0;
  let y = 0;
  let rowH = 0;
  let width = 0;
  for (const p of parts) {
    if (x > 0 && x + p.w > rowW) (x = 0), (y += rowH + GAP), (rowH = 0);
    for (const u of p.us) (u.x += x), (u.y += y);
    width = Math.max(width, x + p.w);
    rowH = Math.max(rowH, p.h);
    x += p.w + GAP;
  }
  return { width, height: y + rowH };
}
