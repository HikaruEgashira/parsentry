// parsentry web client: plain DOM, no framework. Routes: "/" (new scan +
// list) and "/scans/:id" (detail with live events).

type Scan = {
  id: string;
  created: string;
  inputs: string[];
  status: string;
  result: string | null;
  findings: number | null;
  errors: number | null;
  message: string | null;
};
type State = { index: number; action: string; vars: [string, string][] };
type Finding = {
  id: string;
  rule: string;
  level: string;
  title: string;
  message: string;
  requirements: string[];
  threats: string[];
  spec: { module: string; config: string; property: string | null } | null;
  trace: State[];
  location: { artifact: string; line: number | null } | null;
  cwe: string[];
};
type ReqResult = { requirement: string; text: string; result: string; reasons: string[]; findings: string[] };
type Detail = {
  scan: Scan;
  model: any;
  findings: Finding[] | null;
  evaluation: ReqResult[] | null;
  check: { runs: { module: string; config: string; expect: string; property: string | null; result: any }[] } | null;
};

const app = document.getElementById("app")!;
let stopStream: (() => void) | null = null;

const token = () => {
  try {
    return localStorage.getItem("parsentry-token") ?? "";
  } catch {
    return "";
  }
};
const headers = (extra: Record<string, string> = {}) => {
  const h: Record<string, string> = { "x-parsentry": "1", ...extra };
  if (token()) h.authorization = `Bearer ${token()}`;
  return h;
};

async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  const res = await fetch(path, { ...init, headers: headers((init.headers as Record<string, string>) ?? {}) });
  if (res.status === 401) {
    document.getElementById("token-btn")!.hidden = false;
    throw new Error("unauthorized: set the API token");
  }
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(body.error ?? res.statusText);
  return body as T;
}

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | boolean | ((e: Event) => void)> = {},
  ...children: (Node | string | null | undefined | false)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (typeof v === "function") el.addEventListener(k.replace(/^on/, ""), v);
    else if (typeof v === "boolean") (el as any)[k] = v;
    else el.setAttribute(k, v);
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}
const cls = (s: string | null | undefined) => (s ?? "").replace(/\s+/g, "-");
const pill = (s: string | null | undefined) => h("span", { class: `pill ${cls(s)}` }, s ?? "—");

function navigate(path: string) {
  history.pushState(null, "", path);
  route();
}
window.addEventListener("popstate", route);
document.addEventListener("click", (e) => {
  const a = (e.target as HTMLElement).closest("a");
  if (a && a.origin === location.origin && !a.hasAttribute("download") && !a.target) {
    e.preventDefault();
    navigate(a.pathname);
  }
});
document.getElementById("token-btn")!.addEventListener("click", () => {
  const form = h(
    "form",
    { class: "card" },
    h("label", {}, "API token"),
    h("input", { type: "text", name: "t", value: token(), autocomplete: "off" }),
    h("p", {}, h("button", { type: "submit" }, "Save")),
  );
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    try {
      localStorage.setItem("parsentry-token", (form.elements.namedItem("t") as HTMLInputElement).value.trim());
    } catch {}
    route();
  });
  app.replaceChildren(form);
});

function route() {
  stopStream?.();
  stopStream = null;
  const m = location.pathname.match(/^\/scans\/([0-9a-f-]+)$/);
  if (m) void detailPage(m[1]);
  else void homePage();
}

async function homePage() {
  const err = h("p", { class: "err-msg" });
  const inputs = h("textarea", {
    name: "inputs",
    placeholder: "owner/repo\nhttps://github.com/org/repo.git\n/abs/path/under/input/roots",
  });
  const files = h("input", { type: "file", name: "files", multiple: true });
  const dir = h("input", { type: "file", name: "dir", multiple: true });
  dir.setAttribute("webkitdirectory", "");
  const submit = h("button", { type: "submit" }, "Start scan");
  const form = h(
    "form",
    { class: "card" },
    h("h1", {}, "New scan"),
    h(
      "p",
      { class: "hint" },
      "Give parsentry anything that describes the system: controls catalogs, specifications, design docs (md, docx, pptx, pdf), IaC, CI workflows, API definitions, source repositories. It writes a TLA+ threat model, model-checks every requirement, and reviews the implementation against the spec's assumptions.",
    ),
    h("label", {}, "Repositories or paths (one per line)"),
    inputs,
    h("label", {}, "Files"),
    files,
    h("label", {}, "Or a folder"),
    dir,
    h("p", {}, submit),
    err,
  );
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    submit.disabled = true;
    err.textContent = "";
    const fd = new FormData();
    fd.set("inputs", inputs.value);
    for (const f of [...(files.files ?? []), ...(dir.files ?? [])]) {
      fd.append("files", f, (f as any).webkitRelativePath || f.name);
    }
    try {
      const { id } = await api<{ id: string }>("/api/scans", { method: "POST", body: fd });
      navigate(`/scans/${id}`);
    } catch (x) {
      err.textContent = String((x as Error).message);
      submit.disabled = false;
    }
  });

  const list = h("div", { class: "card scroll" }, "Loading…");
  app.replaceChildren(h("div", { class: "grid" }, form, h("div", {}, h("h1", {}, "Scans"), list)));
  try {
    const scans = await api<Scan[]>("/api/scans");
    list.replaceChildren(
      scans.length
        ? h(
            "table",
            {},
            h("tr", {}, h("th", {}, "Inputs"), h("th", {}, "Status"), h("th", {}, "Evaluation"), h("th", {}, "Findings")),
            ...scans.map((s) =>
              h(
                "tr",
                {},
                h(
                  "td",
                  {},
                  h("a", { href: `/scans/${s.id}` }, s.inputs.map((i) => i.split("/").slice(-2).join("/")).join(", ")),
                  h("div", { class: "meta" }, new Date(s.created).toLocaleString()),
                ),
                h("td", {}, pill(s.status)),
                h("td", {}, s.result ? pill(s.result) : "—"),
                h("td", {}, s.findings === null ? "—" : `${s.findings} (${s.errors} error)`),
              ),
            ),
          )
        : h("p", { class: "hint" }, "No scans yet."),
    );
  } catch (x) {
    list.replaceChildren(h("p", { class: "err-msg" }, String((x as Error).message)));
  }
}

async function detailPage(id: string) {
  const log = h("div", { class: "log" });
  const body = h("div", {}, "Loading…");
  const head = h("div", {});
  app.replaceChildren(h("p", {}, h("a", { href: "/" }, "← scans")), head, body);
  let tab = "evaluation";
  let detail: Detail | null = null;

  const render = () => {
    if (!detail) return;
    const s = detail.scan;
    const cancel = h("button", { class: "ghost", onclick: async () => {
      await api(`/api/scans/${id}/cancel`, { method: "POST" }).catch(() => {});
    } }, "Cancel");
    head.replaceChildren(
      h("h1", {}, detail.model?.system ?? s.inputs.join(", ")),
      h("div", { class: "meta" }, s.inputs.join(" · ")),
      h(
        "div",
        { class: "stats" },
        h("div", {}, h("span", { class: "meta" }, "Status"), h("b", {}, pill(s.status))),
        h("div", {}, h("span", { class: "meta" }, "Evaluation"), h("b", {}, s.result ? pill(s.result) : "—")),
        h("div", {}, h("span", { class: "meta" }, "Requirements"), h("b", {}, String(detail.evaluation?.length ?? "—"))),
        h("div", {}, h("span", { class: "meta" }, "Findings"), h("b", {}, String(detail.findings?.length ?? "—"))),
        (s.status === "running" || s.status === "queued") && h("div", {}, cancel),
      ),
      s.message ? h("p", { class: "err-msg" }, s.message) : null,
    );
    const tabs = ["evaluation", "findings", "threats", "spec", "events", "outputs"];
    const bar = h(
      "div",
      { class: "tabs" },
      ...tabs.map((t) => h("button", { class: t === tab ? "on" : "", onclick: () => ((tab = t), render()) }, t)),
    );
    body.replaceChildren(bar, tabView(tab, detail, log, id));
  };

  const load = async () => {
    try {
      detail = await api<Detail>(`/api/scans/${id}`);
      render();
    } catch (x) {
      body.replaceChildren(h("p", { class: "err-msg" }, String((x as Error).message)));
    }
  };
  await load();
  let refresh: ReturnType<typeof setTimeout> | null = null;
  const soon = () => {
    if (refresh) return;
    refresh = setTimeout(() => ((refresh = null), void load()), 400);
  };
  stopStream = streamEvents(id, (e) => {
    log.append(eventLine(e));
    log.scrollTop = log.scrollHeight;
    if (["phase", "check", "complete", "status", "started", "canceled"].includes(e.type)) soon();
  });
}

function eventLine(e: { ts: string; type: string; data: any }) {
  const d = e.data ?? {};
  let text: string;
  switch (e.type) {
    case "ingest":
      text = `ingested ${d.artifacts} artifacts ${JSON.stringify(d.kinds)}`;
      break;
    case "phase":
      text = `phase ${d.phase}${d.errors?.length ? ` (${d.errors.length} model errors)` : ""}${d.pending ? `: ${d.pending.join(", ")}` : ""}`;
      break;
    case "check":
      text = `TLC ${d.config}: ${d.status}${d.violated ? ` — ${d.violated}` : ""}${d.states ? ` (${d.states} states, ${d.seconds?.toFixed(1)}s)` : ""}`;
      break;
    case "agent":
      text = `agent ${d.task} ${d.status}`;
      break;
    case "log":
    case "stderr":
      text = `${d.task ? `[${d.task}] ` : ""}${d.line}`;
      break;
    case "finding":
      text = `finding [${d.level}] ${d.title}`;
      break;
    default:
      text = `${e.type} ${JSON.stringify(d)}`;
  }
  return h("div", {}, h("span", { class: "meta" }, e.ts.slice(11, 19), " "), text);
}

/** SSE over fetch so the Authorization header can be sent. */
function streamEvents(id: string, on: (e: any) => void): () => void {
  const ctl = new AbortController();
  (async () => {
    try {
      const res = await fetch(`/api/scans/${id}/events`, { headers: headers(), signal: ctl.signal });
      const reader = res.body!.pipeThrough(new TextDecoderStream()).getReader();
      let buf = "";
      for (;;) {
        const { value, done } = await reader.read();
        if (done) break;
        buf += value;
        let i: number;
        while ((i = buf.indexOf("\n\n")) >= 0) {
          const block = buf.slice(0, i);
          buf = buf.slice(i + 2);
          const type = block.match(/^event: (.*)$/m)?.[1];
          const data = block.match(/^data: (.*)$/m)?.[1];
          if (type === "event" && data) on(JSON.parse(data));
        }
      }
    } catch {}
  })();
  return () => ctl.abort();
}

function tabView(tab: string, d: Detail, log: HTMLElement, id: string): Node {
  switch (tab) {
    case "evaluation":
      if (!d.evaluation) return h("p", { class: "hint" }, "Evaluation appears when the scan completes.");
      return h(
        "div",
        { class: "card scroll" },
        h(
          "table",
          {},
          h("tr", {}, h("th", {}, "Requirement"), h("th", {}, "Result"), h("th", {}, "Why")),
          ...d.evaluation.map((r) =>
            h(
              "tr",
              {},
              h("td", {}, h("b", {}, r.requirement), h("div", {}, r.text)),
              h("td", {}, pill(r.result)),
              h("td", { class: "meta" }, r.reasons.join("; ")),
            ),
          ),
        ),
      );
    case "findings": {
      if (!d.findings) return h("p", { class: "hint" }, "Findings appear when the scan completes.");
      const order: Record<string, number> = { error: 0, warning: 1, note: 2 };
      const fs = [...d.findings].sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3));
      return h("div", {}, ...fs.map(findingView));
    }
    case "threats":
      if (!d.model) return h("p", { class: "hint" }, "The threat model appears after the model phase.");
      return h(
        "div",
        {},
        h("p", {}, d.model.summary ?? ""),
        h(
          "div",
          { class: "card scroll" },
          h(
            "table",
            {},
            h("tr", {}, h("th", {}, "Threat"), h("th", {}, "Severity"), h("th", {}, "STRIDE"), h("th", {}, "Requirements"), h("th", {}, "Properties")),
            ...(d.model.threats ?? []).map((t: any) =>
              h(
                "tr",
                {},
                h("td", {}, h("b", {}, t.id), " ", t.title, h("div", { class: "meta" }, t.description)),
                h("td", {}, h("span", { class: `pill ${t.severity === "critical" || t.severity === "high" ? "error" : t.severity === "medium" ? "warning" : "note"}` }, t.severity)),
                h("td", {}, (t.stride ?? []).join(", ")),
                h("td", {}, (t.requirements ?? []).join(", ")),
                h("td", {}, h("code", {}, (t.properties ?? []).join(", "))),
              ),
            ),
          ),
        ),
        h("h2", {}, "Requirements"),
        h(
          "div",
          { class: "card scroll" },
          h(
            "table",
            {},
            ...(d.model.requirements ?? []).map((r: any) =>
              h("tr", {}, h("td", {}, h("b", {}, r.id)), h("td", {}, r.text), h("td", { class: "meta" }, r.source ? `${r.source.artifact} ${r.source.locator ?? ""}` : "")),
            ),
          ),
        ),
      );
    case "spec": {
      if (!d.model) return h("p", { class: "hint" }, "The specification appears after the model phase.");
      const wrap = h("div", {});
      const runs = d.check?.runs ?? [];
      wrap.append(
        h(
          "div",
          { class: "card scroll" },
          h(
            "table",
            {},
            h("tr", {}, h("th", {}, "Model"), h("th", {}, "Expect"), h("th", {}, "TLC"), h("th", {}, "States")),
            ...runs.map((r) =>
              h(
                "tr",
                {},
                h("td", {}, h("code", {}, r.config)),
                h("td", {}, r.expect, r.property ? ` ${r.property}` : ""),
                h("td", {}, pill(r.result.outcome), r.result.violated ? ` ${r.result.violated}` : ""),
                h("td", {}, String(r.result.distinct_states ?? "—")),
              ),
            ),
          ),
        ),
      );
      const files = new Set<string>();
      for (const s of d.model.specs ?? []) {
        files.add(s.module);
        for (const m of s.models ?? []) files.add(m.config);
      }
      for (const f of files) {
        const pre = h("pre", {}, "…");
        wrap.append(h("h2", {}, f), pre);
        fetch(`/api/scans/${id}/files/model/${f}`, { headers: headers() })
          .then((r) => (r.ok ? r.text() : `(${r.status})`))
          .then((t) => (pre.textContent = t));
      }
      return wrap;
    }
    case "events":
      return h("div", { class: "card" }, log);
    case "outputs": {
      const files = ["report.md", "findings.sarif.json", "evaluation-log.yaml", "findings.json", "evaluation.json", "corpus.json"];
      const pre = h("pre", {}, "Select an output.");
      return h(
        "div",
        {},
        h(
          "p",
          {},
          ...files.map((f) =>
            h("button", { class: "ghost", onclick: async () => {
              const r = await fetch(`/api/scans/${id}/files/${f}`, { headers: headers() });
              pre.textContent = r.ok ? await r.text() : `(${r.status})`;
            } }, f),
          ),
        ),
        pre,
      );
    }
  }
  return h("div");
}

function findingView(f: Finding): Node {
  const meta = [
    f.rule,
    f.requirements.length ? `requirements ${f.requirements.join(", ")}` : "",
    f.threats.length ? `threats ${f.threats.join(", ")}` : "",
    f.spec ? `${f.spec.module} · ${f.spec.config}` : "",
    f.location ? `${f.location.artifact}${f.location.line ? `:${f.location.line}` : ""}` : "",
    f.cwe.join(", "),
  ].filter(Boolean);
  return h(
    "div",
    { class: `finding ${f.level}` },
    h("h3", {}, pill(f.level), " ", f.title),
    h("div", { class: "meta" }, meta.join(" · ")),
    h("p", {}, f.message),
    f.trace.length ? traceView(f.trace) : null,
  );
}

/** Counterexample as a table: one column per state, changed values highlighted. */
function traceView(trace: State[]): Node {
  const names = [...new Set(trace.flatMap((s) => s.vars.map(([k]) => k)))];
  const val = (s: State, k: string) => s.vars.find(([n]) => n === k)?.[1] ?? "";
  return h(
    "details",
    { open: true },
    h("summary", {}, `Counterexample (${trace.length} states)`),
    h(
      "div",
      { class: "scroll" },
      h(
        "table",
        { class: "trace" },
        h("tr", {}, h("th", {}, ""), ...trace.map((s) => h("th", { class: "step", title: s.action }, `${s.index}. ${s.action.split(" line ")[0]}`))),
        ...names.map((k) =>
          h(
            "tr",
            {},
            h("th", {}, k),
            ...trace.map((s, i) => h("td", { class: i > 0 && val(trace[i - 1], k) !== val(s, k) ? "changed" : "" }, val(s, k))),
          ),
        ),
      ),
    ),
  );
}

route();
