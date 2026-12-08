// Queries behind /records and the dashboard charts: filters, paging and totals run in SQLite, not in the browser.
type Params = Record<string, string | number | null>;
export type Db = { all: <T>(sql: string, p?: Params) => T[]; one: <T>(sql: string, p?: Params) => T | null };

/** Group keys of /records; `group` picks one group's runs. */
const GROUPS: Record<string, string> = { scan: "coalesce(r.scan, '')", day: "substr(r.started, 1, 10)", phase: "r.phase", profile: "r.profile", model: "coalesce(r.model, '')" };
const FROM = "FROM runs r LEFT JOIN scans s ON s.id = r.scan";
const AGG = `count(*) AS n, sum(r.status != 'ok') AS failed, avg(r.latency_ms) AS latency_ms,
  sum(r.input_tokens) AS input_tokens, sum(r.output_tokens) AS output_tokens, sum(r.cache_read + r.cache_write) AS cache,
  sum(coalesce(r.cost_usd, 0)) AS cost_usd, max(r.started) AS last`;
const clamp = (v: string | null, def: number, max: number) => Math.min(Math.max(Number(v) || def, 1), max);

/** The /records filters as SQL, from the query string. */
function filter(u: URLSearchParams) {
  const conds = ["1"];
  const params: Params = {};
  for (const k of ["scan", "phase", "profile", "model", "status"]) {
    const v = u.get(k);
    if (v) (conds.push(`r.${k} = $${k}`), (params[k] = v));
  }
  const since = u.get("since");
  if (since) (conds.push("r.started >= $since"), (params.since = since));
  const q = u.get("q")?.trim().toLowerCase();
  if (q) {
    conds.push("instr(lower(coalesce(s.inputs, '') || ' ' || coalesce(r.scan, '') || ' ' || r.task || ' ' || r.phase || ' ' || r.profile || ' ' || coalesce(r.model, '') || ' ' || coalesce(r.error, '')), $q) > 0");
    params.q = q;
  }
  const by = u.get("by") ?? "";
  const group = u.get("group");
  if (GROUPS[by] && group !== null) (conds.push(`${GROUPS[by]} = $group`), (params.group = group));
  return { where: conds.join(" AND "), params };
}

/** One page of runs, newest first; `before` (a run id) for the next page. */
export function runsPage(db: Db, u: URLSearchParams) {
  const { where, params } = filter(u);
  const before = Number(u.get("before")) || 0;
  return db.all(`SELECT r.*, s.inputs ${FROM} WHERE ${where}${before ? " AND r.id < $before" : ""} ORDER BY r.id DESC LIMIT $limit`, {
    ...params,
    limit: clamp(u.get("limit"), 100, 500),
    ...(before ? { before } : {}),
  });
}

/** Totals per group and overall, and the values each filter offers; no run rows. */
export function runsSummary(db: Db, u: URLSearchParams) {
  const { where, params } = filter(u);
  const by = GROUPS[u.get("by") ?? ""] ? u.get("by")! : "scan";
  const facet = (col: string) => db.all<{ v: string }>(`SELECT DISTINCT ${col} AS v FROM runs r WHERE ${col} IS NOT NULL ORDER BY v`).map((x) => x.v);
  return {
    total: db.one(`SELECT ${AGG} ${FROM} WHERE ${where}`, params),
    groups: db.all(`SELECT ${GROUPS[by]} AS key, max(s.inputs) AS inputs, ${AGG} ${FROM} WHERE ${where} GROUP BY key ORDER BY ${by === "scan" || by === "day" ? "last DESC" : "cost_usd DESC"} LIMIT 500`, params),
    facets: {
      scans: db.all(`SELECT DISTINCT r.scan AS id, s.inputs ${FROM} WHERE r.scan IS NOT NULL`),
      phase: facet("r.phase"),
      profile: facet("r.profile"),
      model: facet("r.model"),
      status: facet("r.status"),
    },
  };
}

/** Tokens and cost per hour since a time (default 30 days): at most 24 rows a day. */
export function runsUsage(db: Db, u: URLSearchParams) {
  const since = u.get("since") ?? new Date(Date.now() - 30 * 864e5).toISOString().slice(0, 19) + "Z";
  return db.all(
    `SELECT substr(started, 1, 13) || ':00:00Z' AS started, sum(input_tokens) AS input_tokens, sum(output_tokens) AS output_tokens,
            sum(cache_read) AS cache_read, sum(cache_write) AS cache_write, sum(coalesce(cost_usd, 0)) AS cost_usd
     FROM runs WHERE started >= $since GROUP BY substr(started, 1, 13) ORDER BY 1`,
    { since },
  );
}
