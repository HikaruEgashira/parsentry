

export type Scan = {
  id: string;
  workdir: string;
  created: string;
  updated: string;
  inputs: string[];
  status: string;
  phase: string | null;
  result: string | null;
  requirements: number | null;
  findings: number | null;
  errors: number | null;
  message: string | null;
};
export type State = { index: number; action: string; vars: [string, string][] };
export type Finding = {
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
  attack?: Technique[];
  ja?: { title?: string; description?: string; summary?: string; message?: string };
};
export type Technique = { id: string; name: string; ja?: string; tactic: string };
/** MITRE ATT&CK Enterprise tactics in kill-chain order (the worker validates against the same list). */
export const TACTIC_JA: Record<string, string> = {
  reconnaissance: "偵察", "resource-development": "リソース開発", "initial-access": "初期アクセス", execution: "実行",
  persistence: "永続化", "privilege-escalation": "権限昇格", "defense-evasion": "防御回避", "credential-access": "認証情報アクセス",
  discovery: "探索", "lateral-movement": "水平移動", collection: "収集", "command-and-control": "C2", exfiltration: "持ち出し", impact: "影響",
};
export const TACTICS: [string, string, string][] = [
  ["reconnaissance", "TA0043", "Reconnaissance"],
  ["resource-development", "TA0042", "Resource Development"],
  ["initial-access", "TA0001", "Initial Access"],
  ["execution", "TA0002", "Execution"],
  ["persistence", "TA0003", "Persistence"],
  ["privilege-escalation", "TA0004", "Privilege Escalation"],
  ["defense-evasion", "TA0005", "Defense Evasion"],
  ["credential-access", "TA0006", "Credential Access"],
  ["discovery", "TA0007", "Discovery"],
  ["lateral-movement", "TA0008", "Lateral Movement"],
  ["collection", "TA0009", "Collection"],
  ["command-and-control", "TA0011", "Command and Control"],
  ["exfiltration", "TA0010", "Exfiltration"],
  ["impact", "TA0040", "Impact"],
];
export type ReqResult = { requirement: string; text: string; result: string; reasons: string[]; findings: string[]; text_ja?: string; reasons_ja?: string[] };
export type Task = { id: string; phase: string; state: string; profile: string | null; attempts: number };
export type Run = {
  id: number;
  scan?: string;
  task: string;
  phase: string;
  profile: string;
  model: string | null;
  session?: string | null;
  started: string;
  latency_ms: number | null;
  status: string;
  input_tokens: number;
  output_tokens: number;
  cache_read: number;
  cache_write: number;
  cost_usd: number | null;
  error: string | null;
  inputs?: string;
};
export type Activity = {
  seq: number;
  task: string | null;
  run: number | null;
  ts: string;
  kind: string;
  tool: string | null;
  tool_use_id: string | null;
  is_error: number;
  summary: string;
};
export type AssetResult = {
  asset: { id: string; kind: string; name: string; service?: string | null; location?: { artifact: string; locator: string } | null; personal_data?: { handles?: boolean; categories?: string[]; operations?: string[] }; description?: string };
  result: string;
  verdicts: { asset: string; requirement: string; verdict: string; evidence: string; evidence_ja?: string; artifact?: string | null; line?: number | null }[];
  findings: string[];
};
export type Detail = {
  scan: Scan;
  model: any;
  findings: Finding[] | null;
  evaluation: ReqResult[] | null;
  check: { runs: { module: string; config: string; expect: string; property: string | null; result: any }[] } | null;
  tasks: Task[];
  runs: Run[];
  feedback: { finding: string; verdict: string; note: string }[];
  assets: AssetResult[] | null;
  frameworks: { framework: string; criterion: string; title: string; result: string; requirements: string[] }[] | null;
  path?: { nodes: PathNode[]; edges: { src: string; dst: string; rel: string }[] };
};
export type PathNode = { id: string; kind: string; label: string; state: string; task: string | null; note: string | null; ts: string };
export type PathEdge = { src: string; dst: string; rel: string };
