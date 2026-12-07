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

/** Force-directed layout (deterministic): repulsion between all units, springs along links, a pull to the centre. */
export function layout(units: Unit[], links: Link[], iterations = 300): { width: number; height: number } {
  const n = units.length;
  if (!n) return { width: 0, height: 0 };
  const k = 60;
  const idx = new Map(units.map((u, i) => [u.id, i]));
  const r0 = Math.max(k, Math.sqrt(n) * k * 0.6);
  units.forEach((u, i) => {
    const a = (2 * Math.PI * i) / n;
    u.x = r0 * Math.cos(a) * (1 + (i % 3) * 0.1);
    u.y = r0 * Math.sin(a) * (1 + (i % 3) * 0.1);
  });
  const dx = new Float64Array(n);
  const dy = new Float64Array(n);
  let temp = r0;
  for (let it = 0; it < iterations; it++) {
    dx.fill(0);
    dy.fill(0);
    for (let i = 0; i < n; i++)
      for (let j = i + 1; j < n; j++) {
        let x = units[i].x - units[j].x;
        let y = units[i].y - units[j].y;
        let d2 = x * x + y * y;
        if (d2 < 0.01) (x = 0.1 * (i - j)), (y = 0.1), (d2 = x * x + y * y);
        // Repulsion only nearby: unrelated units do not drift apart and shrink the drawing.
        if (d2 > 16 * k * k) continue;
        const f = (k * k) / d2;
        dx[i] += x * f, dy[i] += y * f, dx[j] -= x * f, dy[j] -= y * f;
      }
    for (const l of links) {
      const i = idx.get(l.a)!;
      const j = idx.get(l.b)!;
      const x = units[i].x - units[j].x;
      const y = units[i].y - units[j].y;
      const d = Math.sqrt(x * x + y * y) || 0.01;
      const f = d / k;
      dx[i] -= x * f, dy[i] -= y * f, dx[j] += x * f, dy[j] += y * f;
    }
    for (let i = 0; i < n; i++) {
      dx[i] -= units[i].x * 0.06;
      dy[i] -= units[i].y * 0.06;
      const d = Math.sqrt(dx[i] * dx[i] + dy[i] * dy[i]) || 1;
      const step = Math.min(d, temp);
      units[i].x += (dx[i] / d) * step;
      units[i].y += (dy[i] / d) * step;
    }
    temp = Math.max(1, temp * 0.97);
  }
  const xs = units.map((u) => u.x);
  const ys = units.map((u) => u.y);
  const [minX, minY] = [Math.min(...xs), Math.min(...ys)];
  for (const u of units) (u.x -= minX), (u.y -= minY);
  return { width: Math.max(...xs) - minX, height: Math.max(...ys) - minY };
}
