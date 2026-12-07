import { expect, test } from "bun:test";
import { FOLD_OVER, box, components, fold, layout, shortLabel, type Graph } from "../src/public/ontology";

const e = (id: string, type: string, name: string, source: string, input: string | null = null, tags: string[] = []) => ({ id, type, name, source, key: name, input, tags });

test("same-as entities are one unit that scans from the local clone", () => {
  const g: Graph = {
    nodes: [e("a", "repository", "acme/pay", "github", "acme/pay"), e("b", "repository", "github.com/acme/pay", "local", "/src/pay"), e("o", "org", "github.com/acme", "github")],
    edges: [
      { src: "a", rel: "same-as", dst: "b", source: "auto", evidence: "same key" },
      { src: "o", rel: "owns", dst: "a", source: "auto", evidence: "owner" },
    ],
    groups: [
      { id: "same-as:repository:github.com/acme/pay", kind: "same-as", label: "github.com/acme/pay", members: ["a", "b"], inputs: ["/src/pay"] },
      { id: "component:o", kind: "component", label: "github.com/acme", members: ["a", "b", "o"], inputs: ["/src/pay"] },
    ],
  };
  const { units, links } = fold(g, new Set());
  expect(units.map((u) => u.label).sort()).toEqual(["github.com/acme", "github.com/acme/pay"]);
  expect(units.find((u) => u.label === "github.com/acme/pay")!.inputs).toEqual(["/src/pay"]);
  expect(links).toHaveLength(1);
  // Toggling a small component folds it into one unit.
  const folded = fold(g, new Set(["component:o"]));
  expect(folded.units).toHaveLength(1);
  expect(folded.units[0].folded).toBe(true);
  expect(folded.units[0].inputs).toEqual(["/src/pay"]);
});

test("large components start folded and the layout separates units", () => {
  const n = FOLD_OVER + 3;
  const nodes = Array.from({ length: n }, (_, i) => e(`r${i}`, "repository", `acme/r${i}`, "github", `acme/r${i}`));
  const g: Graph = {
    nodes: [...nodes, e("o", "org", "github.com/acme", "github"), e("x", "domain", "example.com", "agent")],
    edges: nodes.map((r) => ({ src: "o", rel: "owns", dst: r.id, source: "auto", evidence: "owner" })),
    groups: [{ id: "component:o", kind: "component", label: "github.com/acme", members: ["o", ...nodes.map((r) => r.id)], inputs: nodes.map((r) => r.input!) }],
  };
  const { units, links } = fold(g, new Set());
  expect(units).toHaveLength(2);
  const open = fold(g, new Set(["component:o"]));
  expect(open.units).toHaveLength(n + 2);
  const { width, height } = layout(open.units, open.links);
  expect(width).toBeGreaterThan(0);
  expect(height).toBeGreaterThan(0);
  for (let i = 0; i < open.units.length; i++)
    for (let j = i + 1; j < open.units.length; j++) expect(Math.hypot(open.units[i].x - open.units[j].x, open.units[i].y - open.units[j].y)).toBeGreaterThan(5);
  expect(layout(units, links).width).toBeGreaterThan(0);
});

test("components are packed apart and no two labels overlap", () => {
  // Two orgs with many repositories each, plus loose units: every connected component is laid out on its own.
  const nodes = [e("o1", "org", "github.com/acme", "github"), e("o2", "org", "github.com/beta", "github"), e("d", "domain", "example.com", "agent")];
  const edges = [];
  for (const [o, owner] of [["o1", "acme"], ["o2", "beta"]] as const)
    for (let i = 0; i < 14; i++) {
      nodes.push(e(`${o}r${i}`, "repository", `${owner}/repository-${i}`, "github", `${owner}/repository-${i}`));
      edges.push({ src: o, rel: "owns", dst: `${o}r${i}`, source: "auto", evidence: "owner" });
    }
  const g: Graph = { nodes, edges, groups: [] };
  const { units, links } = fold(g, new Set());
  expect(components(units, links).map((c) => c.length)).toEqual([15, 15, 1]);
  const { width, height } = layout(units, links, 1.6);
  const bs = units.map(box);
  for (let i = 0; i < bs.length; i++)
    for (let j = i + 1; j < bs.length; j++) {
      const ox = Math.min(bs[i].x1, bs[j].x1) - Math.max(bs[i].x0, bs[j].x0);
      const oy = Math.min(bs[i].y1, bs[j].y1) - Math.max(bs[i].y0, bs[j].y0);
      expect(ox <= 0.5 || oy <= 0.5).toBe(true);
    }
  // Everything sits inside the reported extent, so a fit shows all of it.
  for (const b of bs) expect(b.x0 >= -0.5 && b.y0 >= -0.5 && b.x1 <= width + 0.5 && b.y1 <= height + 0.5).toBe(true);
  expect(width / height).toBeLessThan(6);
  expect(shortLabel(units.find((u) => u.id === "o1r3")!)).toBe("repository-3");
  expect(shortLabel(units.find((u) => u.id === "o1")!)).toBe("acme");
});
