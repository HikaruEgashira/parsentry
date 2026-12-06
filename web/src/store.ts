// Scan registry backed by bun:sqlite. The worker owns everything inside a
// scan's work directory; this table only records what the UI needs to list
// scans and to know which ones are still running.
import { Database } from "bun:sqlite";

export type ScanStatus = "queued" | "running" | "complete" | "failed" | "canceled";

export interface ScanRow {
  id: string;
  created: string;
  inputs: string[];
  agent: string | null;
  status: ScanStatus;
  result: string | null;
  findings: number | null;
  errors: number | null;
  message: string | null;
}

interface Raw {
  id: string;
  created: string;
  inputs: string;
  agent: string | null;
  status: ScanStatus;
  result: string | null;
  findings: number | null;
  errors: number | null;
  message: string | null;
}

export class Store {
  db: Database;

  constructor(path: string) {
    this.db = new Database(path, { create: true, strict: true });
    this.db.exec("PRAGMA journal_mode = WAL");
    this.db.exec(`CREATE TABLE IF NOT EXISTS scans (
      id TEXT PRIMARY KEY,
      created TEXT NOT NULL,
      inputs TEXT NOT NULL,
      agent TEXT,
      status TEXT NOT NULL,
      result TEXT,
      findings INTEGER,
      errors INTEGER,
      message TEXT
    )`);
    // A server restart orphans running workers' bookkeeping; mark them failed
    // so the UI does not show a scan as running forever.
    this.db.run(
      "UPDATE scans SET status = 'failed', message = 'server restarted during the scan' WHERE status IN ('queued', 'running')",
    );
  }

  create(id: string, inputs: string[], agent: string | null): ScanRow {
    const created = new Date().toISOString();
    this.db
      .query("INSERT INTO scans (id, created, inputs, agent, status) VALUES ($id, $created, $inputs, $agent, 'queued')")
      .run({ id, created, inputs: JSON.stringify(inputs), agent });
    return this.get(id)!;
  }

  update(id: string, patch: Partial<Omit<ScanRow, "id" | "created" | "inputs">>) {
    const keys = Object.keys(patch) as (keyof typeof patch)[];
    if (!keys.length) return;
    const set = keys.map((k) => `${k} = $${k}`).join(", ");
    this.db.query(`UPDATE scans SET ${set} WHERE id = $id`).run({ id, ...patch } as Record<string, string | number | null>);
  }

  get(id: string): ScanRow | null {
    const r = this.db.query<Raw, { id: string }>("SELECT * FROM scans WHERE id = $id").get({ id });
    return r ? { ...r, inputs: JSON.parse(r.inputs) } : null;
  }

  list(limit = 100): ScanRow[] {
    return this.db
      .query<Raw, { limit: number }>("SELECT * FROM scans ORDER BY created DESC LIMIT $limit")
      .all({ limit })
      .map((r) => ({ ...r, inputs: JSON.parse(r.inputs) }));
  }
}
