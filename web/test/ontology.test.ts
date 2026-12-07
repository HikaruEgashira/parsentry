import { expect, test } from "bun:test";
import { FOLD_OVER, fold, layout, type Graph } from "../src/public/ontology";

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

test("unrelated units stay close enough to read", () => {
  const g: Graph = { nodes: Array.from({ length: 8 }, (_, i) => e(`n${i}`, "domain", `d${i}.example`, "agent")), edges: [], groups: [] };
  const { units, links } = fold(g, new Set());
  const { width, height } = layout(units, links);
  expect(Math.max(width, height)).toBeLessThan(600);
});
