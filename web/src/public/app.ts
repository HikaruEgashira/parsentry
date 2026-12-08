// parsentry local screen. Plain DOM; routes: / (dashboard), /scans/:id,
// /records (every harness run), /harness (profiles, health, usage).

type Scan = {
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
  attack?: Technique[];
  ja?: { title?: string; description?: string; summary?: string; message?: string };
};
type Technique = { id: string; name: string; tactic: string };
/** MITRE ATT&CK Enterprise tactics in kill-chain order (the worker validates against the same list). */
const TACTIC_JA: Record<string, string> = {
  reconnaissance: "偵察", "resource-development": "リソース開発", "initial-access": "初期アクセス", execution: "実行",
  persistence: "永続化", "privilege-escalation": "権限昇格", "defense-evasion": "防御回避", "credential-access": "認証情報アクセス",
  discovery: "探索", "lateral-movement": "水平移動", collection: "収集", "command-and-control": "C2", exfiltration: "持ち出し", impact: "影響",
};
const TACTICS: [string, string, string][] = [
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
type ReqResult = { requirement: string; text: string; result: string; reasons: string[]; findings: string[]; text_ja?: string; reasons_ja?: string[] };
type Task = { id: string; phase: string; state: string; profile: string | null; attempts: number };
type Run = {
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
type Activity = {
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
type AssetResult = {
  asset: { id: string; kind: string; name: string; service?: string | null; location?: { artifact: string; locator: string } | null; personal_data?: { handles?: boolean; categories?: string[]; operations?: string[] }; description?: string };
  result: string;
  verdicts: { asset: string; requirement: string; verdict: string; evidence: string; evidence_ja?: string; artifact?: string | null; line?: number | null }[];
  findings: string[];
};
type Detail = {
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
type PathNode = { id: string; kind: string; label: string; state: string; task: string | null; note: string | null; ts: string };
type PathEdge = { src: string; dst: string; rel: string };

import logo from "./logo.svg" with { type: "text" };
import { FONT, fold, layout, radius, shortLabel, type Graph as Onto, type Unit } from "./ontology";

// ---- i18n: English source strings, Japanese table; default from the browser.
const JA: Record<string, string> = {
  Skip: "閉じる",
  "uploaded files": "アップロードしたファイル",
  View: "表示",
  Download: "ダウンロード",
  File: "ファイル",
  "not written by this scan": "このスキャンでは作成されていません",
  "Audit report (PDF)": "監査報告書 (PDF)",
  "Writing…": "作成中…",
  Back: "戻る",
  Next: "次へ",
  Done: "完了",
  Tour: "ツアー",
  "← Back to site": "← サイトに戻る",
  "Read-only demo": "読み取り専用デモ",
"Activity": "アクティビティ",
"Actors & boundaries": "主体と信頼境界",
"Agent runs": "エージェント実行",
"Attempts": "試行",
"Avg latency": "平均時間",
"Cache": "キャッシュ",
"Cache read": "キャッシュ読込",
"Cancel": "中止",
"Command": "コマンド",
"Cost": "費用",
"Dashboard": "ダッシュボード",
"Evaluation": "評価",
"Every harness run: model, latency, tokens, cost, outcome.": "ハーネスの全実行: モデル、所要時間、トークン、費用、結果。",
"Expect": "期待",
"Failed evaluations": "Failed の評価",
"Files": "ファイル",
"Findings": "検出事項",
"Findings appear when the scan completes.": "検出事項はスキャン完了後に表示されます。",
"Folder": "フォルダ",
"Harness": "ハーネス",
"Harness runs": "ハーネス実行",
"Health": "状態",
"Id": "ID",
"In": "入力",
"Inputs": "入力",
"Latency": "所要時間",
"Lower priority runs first. A run that fails before its first tool call fails over to the next profile; auth or quota errors trip the profile for 1m → 5m → 30m.": "priority の小さい順に使います。最初のツール呼び出し前に失敗した実行は次の profile に切り替え、認証や上限の失敗はその profile を 1分 → 5分 → 30分 止めます。",
"Max concurrent": "最大同時実行",
"Model": "モデル",
"Name": "名前",
"New scan": "新しいスキャン",
"No agent sessions yet. In skill mode the calling agent's own transcript is not recorded here.": "エージェントのセッションはまだありません。skill モードでは呼び出し元エージェントの transcript はここに記録されません。",
"No harness found. Install Claude Code or Codex CLI.": "ハーネスが見つかりません。Claude Code か Codex CLI を入れてください。",
"No harness runs yet.": "ハーネスの実行はまだありません。",
"No runs yet.": "実行はまだありません。",
"No scans yet.": "スキャンはまだありません。",
"OK": "成功",
"Out": "出力",
"Outputs": "出力ファイル",
"Paths or repositories, one per line": "パスまたはリポジトリを 1 行に 1 つ",
"Phase": "フェーズ",
"Priority": "優先度",
"Profile": "Profile",
"Profiles": "Profile 一覧",
"Progress": "進捗",
"Properties": "性質",
"Records": "実行記録",
"unresolved": "未解消",
"resolved": "解消",
"target": "対象",
"Finding": "検出事項",
"Rule": "ルール",
"Level": "重大度",
"Last seen": "最終検出",
"History": "推移",
"Search finding, rule, requirement, file": "検出事項・ルール・要件・ファイルを検索",
"No findings match.": "条件に合う検出事項はありません。",
"No findings yet.": "検出事項はまだありません。",
"Every scan's findings, one entry per fingerprint. Unresolved means the latest scan of its target still reports it.": "すべてのスキャンの検出事項を指紋で 1 件にまとめます。未解消は、対象の最新のスキャンがまだ報告しているものです。",
"Each target's latest result per requirement, and its result in every scan.": "対象ごとの要件の最新の判定と、スキャンごとの推移です。",
"Sandbox": "サンドボックス",
"Network": "ネットワーク",
"Honeytoken": "ハニートークン",
"allow": "許可",
"deny": "拒否",
"Decision": "判定",
"Target": "対象",
"Sent": "送信",
"Received": "受信",
"No sandbox events yet.": "サンドボックスの記録はまだありません。",
"Every agent run executes inside sandbox-runtime. Each connection it opens and each file access the sandbox refuses is listed here as it happens, newest first; bytes are counted when a connection closes.": "エージェントの実行はすべて sandbox-runtime の中で動きます。開いた接続と、サンドボックスが拒否したファイル操作を新しい順に流します。バイト数は接続が閉じた時点で数えます。",
"A honeytoken row means an agent read a decoy secret planted outside its task. Its run was stopped at once and the task failed.": "ハニートークンの行は、エージェントがタスクの外に置いた偽の秘密を読んだことを表します。その実行はすぐに止め、タスクは失敗にしました。",
"Requirement": "要件",
"Requirements": "要件",
"Result": "結果",
"Runs": "実行数",
"Scan": "スキャン",
"Scans": "スキャン",
"Select an output.": "出力を選んでください。",
"Severity": "深刻度",
"Source": "出典",
"Spec-driven threat modeling on this machine": "この端末での仕様駆動の脅威モデリング",
"Start scan": "スキャン開始",
"State": "状態",
"States": "状態数",
"Status": "状態",
"TLC runs": "TLC の実行",
"Task": "タスク",
"Text": "内容",
"The specification appears after the model phase.": "仕様は model フェーズの後に表示されます。",
"The threat model appears after the model phase.": "脅威モデルは model フェーズの後に表示されます。",
"Threat": "脅威",
"Threats": "脅威",
"Time": "時間",
"Tokens (in / out)": "入力 / 出力トークン",
"Trust": "信頼",
"Updated": "更新",
"Usage by profile and model": "Profile とモデル別の使用量",
"When": "日時",
"Why": "理由",
"Anything that describes the system: controls, specs, design docs (md, docx, pptx, pdf), IaC, CI, API definitions, repositories. Runs on this machine with your local harness.": "システムを記述するものなら何でも: 統制、仕様、設計書、IaC、CI、API 定義、リポジトリ。この端末で手元のハーネスを使って実行します。",
"Failed": "不適合",
"Passed": "適合",
"Needs Review": "要確認",
"Not Run": "未実行",
"running": "実行中",
"waiting": "待機中",
"complete": "完了",
"failed": "失敗",
"stopped": "停止",
"canceled": "中止",
"open": "未着手",
"done": "完了",
"ok": "成功",
"failover": "切替",
"error": "エラー",
"warning": "警告",
"note": "注記",
"critical": "致命的",
"high": "高",
"medium": "中",
"low": "低",
pass: "合格",
"violation": "違反",
"overview": "概要",
"findings": "検出事項",
"sessions": "セッション",
"threats": "脅威",
"spec": "仕様",
"activity": "アクティビティ",
"path": "探索経路",
"broadcast": "ブロードキャスト",
"Exploration path": "探索経路",
"Message to continue this session": "このセッションへの追加の指示",
"Send": "送信",
"Broadcast": "ブロードキャスト",
"violations": "違反",
"runs": "回実行",
"Open session": "セッションを開く",
"interrupted": "中断",
"all": "すべて",
"run": "実行",
"phase": "段階",
"ingest": "取り込み",
"check": "検査",
"inventory": "棚卸し",
"verify": "決定的な検査",
"conformance": "適合性レビュー",
"translate": "翻訳",
"Active verification": "実物への検証 (active)",
"Off by default. Only the selected targets, only GET / HEAD / OPTIONS without credentials, rate-limited; probe-unauth also checks that protected endpoints refuse requests without credentials.": "既定は無効。選んだ対象にだけ、認証情報なしの GET / HEAD / OPTIONS をレート制限つきで送ります。probe-unauth は保護された入口が認証なしの要求を拒否するかも確かめます。",
"Select all": "すべて選択",
"No hosts or URLs among the inputs or the discovery groups.": "入力と探索のグループにホストや URL がありません。",
"Refresh from inputs": "入力から更新",
"read": "読み取り",
"probe-unauth": "未認証の拒否確認",
"host": "ホスト",
"component": "連結成分",
"tag": "タグ",
"domain": "ドメイン",
"datasource": "データソース",
"group": "グループ",
"role": "ロール",
"identity": "アイデンティティ",
"audit": "監査",
"Japanese": "日本語",
"status": "状態",
"Logs": "ログ",
"Searching…": "検索中…",
"source": "ソース",
"Total": "合計",
"Cache write": "キャッシュ書き込み",
"Tokens": "トークン",
"scan": "スキャン",
"Search scan, task, model, error": "スキャン・タスク・モデル・エラーで検索",
"All time": "全期間",
"Totals": "集計",
"Share": "割合",
"day": "日",
"profile": "プロファイル",
"showing": "表示",
"No runs match.": "条件に合う実行はありません。",
"No grouping": "グループなし",
"graph": "グラフ",
"Fold": "畳む",
"entities": "実体",
"Unfold": "開く",
"Nothing to scan in this selection.": "この範囲にスキャンできる入力はありません。",
"Scroll to zoom, drag to pan. Click a group to open it; pick a node or a tag to scan it.": "ホイールで拡大縮小、ドラッグで移動します。グループはクリックで開き、ノードやタグを選ぶとその範囲をスキャンできます。",
"Entities found by discovery and added by agents, with their relations. Same-as entities are one node; large groups are folded. Pick a node, a group or a tag to scan that range.": "探索で見つかった実体とエージェントが登録した実体、その関係です。同一の実体は 1 つのノードにまとめ、大きなグループは畳みます。ノード・グループ・タグを選ぶと、その範囲でスキャンを開始できます。",
"No entities yet. Run discovery, or add them with parsentry discover add.": "実体はまだありません。探索を実行するか、parsentry discover add で登録してください。",
"requirement": "要件",
"threat": "脅威",
"asset": "資産",
"rule": "ルール",
"file": "ファイル",
"level": "重大度",
"groups": "グループ",
"Not linked": "紐づけなし",
    "Data flow diagram": "データフロー図",
    "crosses a trust boundary": "信頼境界を越える",
    "Trust boundaries": "信頼境界",
    "untrusted": "非信頼",
    "partial": "一部信頼",
    "trusted": "信頼",
    "The model names no actors or assets.": "モデルに主体も資産もありません。",
    "This model has no data flows yet; a new scan's model includes them.": "このモデルにはまだデータフローがありません。新しいスキャンのモデルに含まれます。",
    "technique": "ATT&CK 手法",
    "techniques": "手法",
    "list": "一覧",
    "ATT&CK map": "ATT&CK マップ",
    "No technique": "手法なし",
    "Select a technique to list its findings.": "手法を選ぶとその検出事項を一覧します。",
    "No ATT&CK mapping yet: it is made when the scan reaches its report.": "ATT&CK の対応づけはまだありません。スキャンがレポートに達すると作られます。",
"Edit": "編集",
"map": "マップ",
"All": "すべて",
"agents": "エージェントの判断",
"task": "タスク",
"goal": "目標",
"intent": "意図",
"fact": "事実",
"hint": "ヒント",
"decision": "判断",
"question": "疑問",
"confirmed": "確認済み",
"dismissed": "棄却",
"model": "モデル",
"finding": "検出事項",
"outputs": "出力",
"draft": "下書き",
"started": "開始済み",
"Discovery": "自動探索",
"Candidates": "候補",
"Start": "開始",
"Dismiss": "却下",
"Score": "スコア",
"Signals": "手がかり",
"Run discovery": "探索を実行",
"Scopes": "スコープ",
"Scope": "スコープ",
"scope": "スコープ",
"Kind": "種類",
"Discovered": "探索",
"not yet": "未探索",
"keyword": "キーワード",
"local": "ローカル",
"github": "GitHub",
"network": "ネットワーク",
"Search": "検索",
"Found": "見つかったもの",
"not saved": "保存されません",
"Filter the candidates": "候補を絞り込む",
"Search candidates, Enter to dig: keyword, owner/repo, path…": "候補を検索、Enter で発掘: キーワード、owner/repo、パス…",
"Searching local clones and GitHub…": "手元のリポジトリと GitHub を検索中…",
"Nothing new found for this search.": "この検索で新しく見つかったものはありません。",
"Scopes are discovered passively; start a scan from the candidates.": "スコープを受動的に探索し、候補からスキャンを開始します。",
"No candidate matches.": "一致する候補はありません。",
"No candidates yet. Add scopes to scopes.yaml, or wait for the launchd job.": "候補はまだありません。scopes.yaml にスコープを追加するか、launchd の定期実行を待ってください。",
"No scopes. Add them to scopes.yaml.": "スコープがありません。scopes.yaml に追加してください。",
"Defaults in force; write them to edit:": "既定値を使用中。編集するには書き出してください:",
"Edit scopes.yaml to change what is discovered. New or changed scopes are discovered at once, every scope again every": "探索対象は scopes.yaml で変更します。追加・変更したスコープはすぐに、すべてのスコープは次の間隔で探索し直します:",
"Inputs, one per line: paths, owner/repo, url:<URL>. ⌘Enter starts the scan.": "入力を 1 行に 1 つ: パス、owner/repo、url:<URL>。⌘Enter でスキャン開始。",
"No candidates yet. Run discovery, or let the launchd job find them.": "候補はまだありません。探索を実行するか、launchd の定期実行を待ってください。",
"Scan candidates found from your local repositories and GitHub. Start the ones worth scanning.": "手元のリポジトリと GitHub から見つけたスキャン候補です。スキャンするものを開始してください。",
"Discovering…": "探索中…",
"Candidate": "候補",
"This is a read-only demo.": "読み取り専用のデモです。",
"This is a read-only demo of scans run on the bundled examples. Install parsentry to scan your own systems.": "同梱の例をスキャンした結果の読み取り専用デモです。自分のシステムをスキャンするには parsentry を導入してください。",
"Frameworks": "フレームワーク",
"assets": "資産",
"Assets": "資産",
"Personal data": "個人情報",
"Personal data only": "個人情報を扱う資産のみ",
"Kinds": "種類",
"Evidence": "根拠",
"Location": "場所",
"No requirement applies to this asset.": "この資産に適用される要件はありません。",
"No asset inventory. It is built when the inputs contain code, IaC or interface definitions.": "資産の一覧はありません。入力にコード・IaC・API 定義があるときに作られます。",
"complies": "適合",
"violates": "不適合",
"unknown": "不明",
"Not Applicable": "適用なし",
"service": "サービス",
"endpoint": "エンドポイント",
"table": "テーブル",
"queue": "キュー",
"bucket": "バケット",
"job": "ジョブ",
"function": "関数",
"frameworks": "フレームワーク",
"Criterion": "基準",
"addressed": "件に対応",
"Not Addressed": "未対応",
"No frameworks were given as inputs. Add framework:<id> to the inputs.": "入力にフレームワークがありません。framework:<id> を入力に加えてください。",
"Confirm": "確認済みにする",
"False positive": "誤検知",
"Clear": "取り消し",
"false positive": "誤検知",
"Note for future scans": "次回以降のスキャンへのメモ"
};
let lang: "en" | "ja" = (() => {
  const q = new URLSearchParams(location.search).get("lang");
  if (q === "en" || q === "ja") return q;
  try {
    const v = localStorage.getItem("parsentry-lang");
    if (v === "en" || v === "ja") return v;
  } catch {}
  return navigator.language.startsWith("ja") ? "ja" : "en";
})();
document.documentElement.lang = lang;
/** `t` under another name, for scopes where `t` is a task. */
const tx = (s: string): string => t(s);
function t(s: string): string {
  return lang === "ja" ? (JA[s] ?? s) : s;
}

const app = document.getElementById("app")!;
// Inline so the mark follows the theme through currentColor.
document.getElementById("logo")!.innerHTML = logo;
const crumbs = document.getElementById("crumbs")!;
let cleanup: (() => void) | null = null;

// ---- utilities --------------------------------------------------------------

// Read-only static demo (docs/demo): API responses are pre-rendered JSON files,
// routes live in the hash, and nothing can be written.
const STATIC = (window as unknown as { PARSENTRY_STATIC?: boolean }).PARSENTRY_STATIC === true;
function dataUrl(path: string): string {
  if (!STATIC) return path;
  const p = path.split("?")[0].replace(/^\/api\//, "");
  if (/^scans\/[^/]+\/files\//.test(p)) return `data/${p}`;
  return `data/${p}.json`;
}

async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
  if (STATIC && init.method && init.method !== "GET") throw new Error(t("This is a read-only demo."));
  const res = await fetch(dataUrl(path), { ...init, headers: { "x-parsentry": "1", ...((init.headers as Record<string, string>) ?? {}) } });
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(body.error ?? res.statusText);
  return body as T;
}

/** Write the audit report and hand it to the reader: the PDF, or the printable HTML. */
async function auditReport(id: string, btn: HTMLButtonElement) {
  const files = `/api/scans/${encodeURIComponent(id)}/files/`;
  if (STATIC) {
    window.open(dataUrl(`${files}audit-report.${lang}.pdf`), "_blank", "noopener");
    return;
  }
  const label = btn.textContent;
  btn.disabled = true;
  btn.textContent = t("Writing…");
  try {
    const r = await api<{ pdf?: string; html?: string }>(`/api/scans/${encodeURIComponent(id)}/audit?lang=${lang}`);
    const name = r.pdf ?? r.html!;
    const res = await fetch(files + name, { headers: { "x-parsentry": "1" } });
    const blob = new Blob([await res.arrayBuffer()], { type: r.pdf ? "application/pdf" : "text/html" });
    const url = URL.createObjectURL(blob);
    if (r.pdf) {
      const a = h("a", { href: url, download: `${id}-${name}` });
      document.body.append(a);
      a.click();
      a.remove();
    } else {
      window.open(url, "_blank"); // no PDF printer here: print the HTML from the browser
    }
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  } catch (x) {
    alert(String((x as Error).message ?? x));
  } finally {
    btn.disabled = false;
    btn.textContent = label;
  }
}

type Child = Node | string | number | null | undefined | false;
function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Record<string, string | boolean | ((e: Event) => void)> = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (typeof v === "function") el.addEventListener(k.replace(/^on/, ""), v);
    else if (typeof v === "boolean") (el as any)[k] = v;
    else el.setAttribute(k, v);
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(typeof c === "number" ? String(c) : c);
  return el;
}

const TONE: Record<string, string> = {
  Failed: "t-err", error: "t-err", failed: "t-err", critical: "t-err", high: "t-err", violation: "t-err",
  "Needs Review": "t-warn", warning: "t-warn", medium: "t-warn", waiting: "t-warn", failover: "t-warn", stopped: "t-warn", canceled: "t-muted",
  allow: "t-ok", deny: "t-err", honeytoken: "t-err",
  unresolved: "t-warn", resolved: "t-ok", Passed: "t-ok", complete: "t-ok", confirmed: "t-err", "false positive": "t-muted", draft: "t-info", started: "t-ok", dismissed: "t-muted", ok: "t-ok", done: "t-ok", pass: "t-ok",
  running: "t-info", "Not Addressed": "t-warn", violates: "t-err", complies: "t-ok", unknown: "t-warn", "Not Applicable": "t-muted", open: "t-muted", note: "t-info", low: "t-muted", "Not Run": "t-muted",
};
const badge = (s: string | null | undefined) => h("span", { class: `badge ${TONE[s ?? ""] ?? "t-muted"}` }, s ? t(s) : "—");
const fmt = (n: number | null | undefined) => (n === null || n === undefined ? "—" : n >= 1e6 ? `${(n / 1e6).toFixed(1)}M` : n >= 1e3 ? `${(n / 1e3).toFixed(1)}k` : String(n));
const usd = (n: number | null | undefined) => (n === null || n === undefined ? "—" : `$${n.toFixed(n < 1 ? 3 : 2)}`);
const ms = (n: number | null | undefined) => (n === null || n === undefined ? "—" : n < 1000 ? `${n}ms` : n < 60000 ? `${(n / 1000).toFixed(1)}s` : `${Math.floor(n / 60000)}m${Math.round((n % 60000) / 1000)}s`);
const ago = (iso: string) => {
  const s = (Date.now() - Date.parse(iso)) / 1000;
  return s < 60 ? `${Math.floor(s)}s ago` : s < 3600 ? `${Math.floor(s / 60)}m ago` : s < 86400 ? `${Math.floor(s / 3600)}h ago` : new Date(iso).toLocaleDateString();
};
/** The inputs in one short line: paths, uploads as a count, frameworks by id. */
const inputsLine = (inputs: string[]) => {
  const fw = inputs.filter((i) => i.startsWith("framework:")).map((i) => i.slice(10));
  const up = inputs.filter((i) => /\/parsentry\/uploads\//.test(i)).length;
  const rest = inputs.filter((i) => !i.startsWith("framework:") && !/\/parsentry\/uploads\//.test(i)).map((i) => i.replace(/^\/Users\/[^/]+/, "~"));
  return [...rest, up ? `${t("uploaded files")} (${up})` : "", fw.length ? fw.join(" · ") : ""].filter(Boolean).join("  ·  ");
};

/** A scan's name from its inputs: what is scanned, not the frameworks or upload folders. */
const short = (inputs: string[]) => {
  const what = inputs.filter((i) => !i.startsWith("framework:"));
  const named = what.filter((i) => !/\/parsentry\/uploads\//.test(i));
  const list = (named.length ? named : what).map((i) => i.split("/").filter(Boolean).slice(-2).join("/"));
  return [list[0] ?? inputs[0] ?? "", list.length > 1 ? `+${list.length - 1}` : ""].filter(Boolean).join(" ");
};
// Stable colour per agent/task identity.
const PALETTE = ["#d97706", "#2563eb", "#059669", "#7c3aed", "#db2777", "#0891b2", "#65a30d", "#dc2626"];
const chip = (name: string) => {
  let x = 0;
  for (const c of name) x = (x * 31 + c.charCodeAt(0)) >>> 0;
  return h("span", { class: "chip", style: `--cc:${name === "model" ? "#d97706" : PALETTE[x % PALETTE.length]}` }, name);
};
const table = (head: (string | [string, string])[], rows: Child[][]) =>
  h(
    "div",
    { class: "tbl-wrap" },
    h(
      "table",
      {},
      h("thead", {}, h("tr", {}, ...head.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))),
      h("tbody", {}, ...rows.map((r) => h("tr", {}, ...r.map((c) => (c instanceof HTMLTableCellElement ? c : h("td", {}, c)))))),
    ),
  );
const num = (c: Child) => h("td", { class: "num" }, c);
/** An explanation kept out of the layout: shown on hover or keyboard focus of the mark. */
const hint = (text: string) => {
  const pop = h("span", { class: "hint-pop", role: "tooltip" }, text);
  // Keep the explanation inside the window when the mark sits near its right edge.
  const fit = () => requestAnimationFrame(() => {
    pop.style.left = "0";
    const over = pop.getBoundingClientRect().right - (document.documentElement.clientWidth - 8);
    if (over > 0) pop.style.left = `${-over}px`;
  });
  return h("span", { class: "hint", tabindex: "0", "aria-label": text, onmouseenter: fit, onfocus: fit }, h("span", { class: "hint-i", "aria-hidden": "true" }, "?"), pop);
};

const card = (title: Child, body: Child, action?: Child) =>
  h("div", { class: "card" }, h("div", { class: "card-h" }, h("h3", {}, title), action ?? null), body);

// ---- editors ----------------------------------------------------------------

// Monaco (src/public/editor.ts) is a separate bundle the server builds from npm and
// serves under /monaco/; it loads on the first editor. Until then, and in the static
// demo, a field is a plain input or textarea with the same keys.
type EditorModule = typeof import("./editor");
type CompletionItem = import("./editor").Item;
let editorModule: Promise<EditorModule | null> | null = null;
function loadEditor(): Promise<EditorModule | null> {
  if (STATIC) return Promise.resolve(null);
  editorModule ??= (async () => {
    document.head.append(h("link", { rel: "stylesheet", href: "/monaco/editor.css" }));
    const url = "/monaco/editor.js";
    return (await import(url)) as EditorModule;
  })().catch((e) => {
    console.warn("editor unavailable; using plain fields", e);
    return null;
  });
  return editorModule;
}
let completions: { at: number; p: Promise<{ home: string; items: CompletionItem[] }> } | null = null;
const completionSource = () => {
  if (!completions || Date.now() - completions.at > 60_000) completions = { at: Date.now(), p: api("/api/complete") };
  return completions.p;
};
type Field = { el: HTMLElement; value(): string; setValue(v: string): void; focus(): void };
const liveFields = new Set<{ dispose(): void; el: HTMLElement }>();
/** A scan-inputs field: one input per line, ⌘/Ctrl+Enter submits. */
function field(o: { value?: string; placeholder?: string; onModEnter?: (v: string) => void; onChange?: (v: string) => void }): Field {
  const el = h("div", { class: "field" });
  const plain = h("textarea", { placeholder: o.placeholder ?? "", rows: "4" });
  plain.value = o.value ?? "";
  plain.addEventListener("keydown", (e) => {
    const k = e as KeyboardEvent;
    if (k.key !== "Enter" || k.isComposing) return;
    if (k.metaKey || k.ctrlKey) {
      e.preventDefault();
      o.onModEnter?.(plain.value);
    }
  });
  plain.addEventListener("input", () => o.onChange?.(plain.value));
  el.append(plain);
  let ed: import("./editor").Field | null = null;
  void loadEditor().then(async (m) => {
    // The field is placed in the page right after it is made; wait a frame for that.
    await new Promise((r) => requestAnimationFrame(r));
    if (!m || !el.isConnected) return;
    const focused = document.activeElement === plain;
    const host = h("div", { class: "monaco-host" });
    plain.replaceWith(host);
    ed = m.create(host, { ...o, value: plain.value, source: completionSource });
    liveFields.add({ dispose: () => ed?.dispose(), el });
    if (focused) ed.focus();
  });
  return {
    el,
    value: () => (ed ? ed.value() : plain.value),
    setValue: (v) => (ed ? ed.setValue(v) : (plain.value = v)),
    focus: () => (ed ? ed.focus() : plain.focus()),
  };
}
/** Free the editors of a page that is gone. */
function disposeFields() {
  for (const f of liveFields) {
    if (!f.el.isConnected) {
      f.dispose();
      liveFields.delete(f);
    }
  }
}

// ---- shell ------------------------------------------------------------------

const ICONS: Record<string, string> = {
  dashboard: '<svg viewBox="0 0 24 24"><rect x="3" y="3" width="7" height="9" rx="1"/><rect x="14" y="3" width="7" height="5" rx="1"/><rect x="14" y="12" width="7" height="9" rx="1"/><rect x="3" y="16" width="7" height="5" rx="1"/></svg>',
  findings: '<svg viewBox="0 0 24 24"><path d="M12 3 3 20h18z"/><path d="M12 10v4M12 17v.5"/></svg>',
  records: '<svg viewBox="0 0 24 24"><path d="M4 6h16M4 12h16M4 18h10"/></svg>',
  discovery: '<svg viewBox="0 0 24 24"><circle cx="11" cy="11" r="7"/><path d="m20 20-4-4"/></svg>',
  harness: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M9 9h6v6H9z"/></svg>',
  sandbox: '<svg viewBox="0 0 24 24"><path d="M12 3 4 6v6c0 4.5 3.4 8.3 8 9 4.6-.7 8-4.5 8-9V6z"/></svg>',
};
function nav(active: string) {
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
  lang = lang === "ja" ? "en" : "ja";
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

const currentPath = () => (STATIC ? location.hash.slice(1).split("?")[0] || "/" : location.pathname);
const currentQuery = () => new URLSearchParams(STATIC ? location.hash.split("?")[1] ?? "" : location.search);
function navigate(path: string) {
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

function route() {
  cleanup?.();
  cleanup = null;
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

const fail = (x: unknown) => app.replaceChildren(h("p", { class: "err-msg" }, String((x as Error).message ?? x)));

// ---- dashboard --------------------------------------------------------------

/** Bars over time, ledger-style: one bar per bucket, stacked by series; hover shows each part. */
function barChart(title: string, series: { name: string; cls: string }[], buckets: { at: number; v: number[] }[], width: number, fmtV: (n: number) => string, label: (at: number) => string): Node {
  const tot = (b: { v: number[] }) => b.v.reduce((a, x) => a + x, 0);
  const max = Math.max(1, ...buckets.map(tot));
  const H = 120;
  const bw = width / buckets.length;
  const el = (tag: string, attrs: Record<string, string | number>, text?: string) => {
    const n = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
    if (text) n.textContent = text;
    return n;
  };
  const svg = el("svg", { viewBox: `0 0 ${width} ${H + 18}`, class: "bars", role: "img", "aria-label": title });
  buckets.forEach((b, i) => {
    const g = el("g", {});
    let y = H;
    b.v.forEach((v, j) => {
      if (!v) return;
      const hgt = Math.max(1, (v / max) * H);
      y -= hgt;
      g.append(el("rect", { x: i * bw + bw * 0.15, y, width: Math.max(1, bw * 0.7), height: hgt, class: series[j].cls }));
    });
    g.append(el("title", {}, [label(b.at), ...series.map((s2, j) => `${s2.name} ${fmtV(b.v[j])}`)].join("\n")));
    svg.append(g);
  });
  svg.append(el("line", { x1: 0, x2: width, y1: H + 0.5, y2: H + 0.5, class: "axis" }));
  for (const i of [0, Math.floor(buckets.length / 2), buckets.length - 1]) svg.append(el("text", { x: i * bw + bw / 2, y: H + 14, "text-anchor": i === 0 ? "start" : i === buckets.length - 1 ? "end" : "middle" }, label(buckets[i].at)));
  const total = buckets.reduce((a, b) => a + tot(b), 0);
  return h(
    "figure",
    { class: "chart" },
    h("figcaption", {}, h("span", {}, title, ...(series.length > 1 ? series.map((s2) => h("span", { class: `key ${s2.cls}` }, s2.name)) : [])), h("b", {}, fmtV(total))),
    svg,
  );
}

let chartRange: "24h" | "7d" | "30d" = "24h";
/** Token and cost use per hour (24h) or per day (7d, 30d), from the harness runs. */
function usageCharts(runs: Run[], net: { ts: string; up: number; down: number }[]): Node {
  const wrap = h("div", { class: "charts" });
  const draw = () => {
    const hour = 36e5;
    const step = chartRange === "24h" ? hour : 24 * hour;
    const n = chartRange === "24h" ? 24 : chartRange === "7d" ? 7 : 30;
    const end = Math.floor(Date.now() / step) * step;
    const at = Array.from({ length: n }, (_, i) => end - (n - 1 - i) * step);
    const netBucket = () => {
      const out = at.map((a) => ({ at: a, v: [0, 0] }));
      for (const r of net) {
        const i = Math.floor((Math.floor(Date.parse(r.ts) / step) * step - at[0]) / step);
        if (i >= 0 && i < n) (out[i].v[0] += r.up), (out[i].v[1] += r.down);
      }
      return out;
    };
    const bucket = (vs: ((r: Run) => number)[]) => {
      const out = at.map((a) => ({ at: a, v: vs.map(() => 0) }));
      for (const r of runs) {
        const i = Math.floor((Math.floor(Date.parse(r.started) / step) * step - at[0]) / step);
        if (i >= 0 && i < n) vs.forEach((v, j) => (out[i].v[j] += v(r)));
      }
      return out;
    };
    const lab = (a: number) => {
      const d = new Date(a);
      return chartRange === "24h" ? `${String(d.getHours()).padStart(2, "0")}:00` : `${d.getMonth() + 1}/${d.getDate()}`;
    };
    const range = h("div", { class: "seg" }, ...(["24h", "7d", "30d"] as const).map((r) => h("button", { class: r === chartRange ? "on" : "", onclick: () => ((chartRange = r), draw()) }, r)));
    wrap.replaceChildren(
      h("div", { class: "charts-bar" }, range),
      h(
        "div",
        { class: "charts-row" },
        barChart(
          t("Tokens"),
          [
            { name: t("In"), cls: "s1" },
            { name: t("Out"), cls: "s2" },
            { name: t("Cache read"), cls: "s3" },
            { name: t("Cache write"), cls: "s4" },
          ],
          bucket([(r) => r.input_tokens, (r) => r.output_tokens, (r) => r.cache_read, (r) => r.cache_write]),
          960,
          fmt,
          lab,
        ),
        barChart(t("Cost"), [{ name: t("Cost"), cls: "s1" }], bucket([(r) => r.cost_usd ?? 0]), 480, usd, lab),
        barChart(t("Network"), [{ name: t("Sent"), cls: "s1" }, { name: t("Received"), cls: "s2" }], netBucket(), 480, (n) => bytes(n) || "0 B", lab),
      ),
    );
  };
  draw();
  return wrap;
}

async function dashboard() {
  crumbs.replaceChildren(h("b", {}, t("Dashboard")));
  const [scans, sum, sc] = await Promise.all([
    api<Scan[]>("/api/scans"),
    api<{ scans: any; runs: any }>("/api/summary"),
    api<Scopes>("/api/scopes").catch(() => ({ scopes: [] }) as Scopes),
  ]).catch((x) => (fail(x), [null, null, null] as const));
  if (!scans || !sum || !sc) return;
  const kpi = (l: string, v: Child) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v" }, v));
  const [runs, net] = await Promise.all([
    api<Run[]>("/api/runs").catch(() => [] as Run[]),
    STATIC ? Promise.resolve([]) : api<{ ts: string; up: number; down: number }[]>("/api/bandwidth").catch(() => []),
  ]);
  app.replaceChildren(
    h("h1", {}, t("Dashboard")),
    usageCharts(runs, net),
    h(
      "div",
      { class: "kpis" },
      kpi(t("Scans"), fmt(sum.scans?.n ?? 0)),
      kpi(t("Failed evaluations"), fmt(sum.scans?.failed ?? 0)),
      kpi(t("Findings"), fmt(sum.scans?.findings ?? 0)),
      kpi(t("Harness runs"), fmt(sum.runs?.n ?? 0)),
      kpi(t("Tokens (in / out)"), `${fmt(sum.runs?.input_tokens ?? 0)} / ${fmt(sum.runs?.output_tokens ?? 0)}`),
      kpi(t("Cost"), usd(sum.runs?.cost_usd ?? 0)),
    ),
    h(
      "div",
      { class: "grid cols-main" },
      card(
        t("Scans"),
        scans.length
          ? table(
              [t("Inputs"), t("Status"), t("Phase"), t("Evaluation"), [t("Findings"), "num"], t("Updated")],
              scans.map((s) => [
                h("a", { href: `/scans/${encodeURIComponent(s.id)}` }, short(s.inputs)),
                badge(s.status),
                s.phase ?? "—",
                s.result ? badge(s.result) : "—",
                num(s.findings === null ? "—" : `${s.findings}${s.errors ? ` (${s.errors} err)` : ""}`),
                h("span", { class: "sub" }, ago(s.updated)),
              ]),
            )
          : h("div", { class: "empty" }, t("No scans yet.")),
        h("a", { href: "/records", class: "sub" }, `${t("Records")} →`),
      ),
      STATIC ? card(t("Scopes"), h("div", { class: "card-b sub" }, t("This is a read-only demo of scans run on the bundled examples. Install parsentry to scan your own systems."))) : scopesCard(sc, true),
    ),
  );
  const timer = setInterval(async () => {
    if (scans.some((s) => s.status === "running")) route();
  }, 3000);
  cleanup = () => clearInterval(timer);
}

// ---- scan detail ------------------------------------------------------------

async function scanPage(id: string) {
  // Deep links: /scans/<id>?tab=assets
  let tab = currentQuery().get("tab") ?? "overview";
  let session: string | null = null;
  let assetMode: "table" | "map" = "table";
  let d: Detail;
  const activity: Activity[] = [];
  const seen = new Set<number>();
  try {
    d = await api<Detail>(`/api/scans/${encodeURIComponent(id)}`);
  } catch (x) {
    return fail(x);
  }
  crumbs.replaceChildren(h("a", { href: "/" }, t("Dashboard")), " / ", h("b", {}, d.model?.system ?? short(d.scan.inputs)));
  const head = h("div");
  const body = h("div");
  app.replaceChildren(head, body);

  const render = () => {
    const s = d.scan;
    const live = s.status === "running";
    const cost = d.runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0);
    const tokens = d.runs.reduce((a, r) => a + r.input_tokens + r.output_tokens, 0);
    head.replaceChildren(
      h(
        "div",
        { style: "display:flex;justify-content:space-between;gap:12px;align-items:flex-start;flex-wrap:wrap" },
        h("div", {}, h("h1", {}, d.model?.system ?? short(s.inputs)), h("div", { class: "sub mono", title: s.inputs.join("\n") }, inputsLine(s.inputs))),
        h(
          "div",
          { class: "head-actions" },
          h("a", { class: "btn outline sm", href: `/records?scan=${encodeURIComponent(id)}` }, t("Records")),
          s.status === "complete" &&
            h("button", { class: "btn sm", onclick: (e: Event) => auditReport(id, e.currentTarget as HTMLButtonElement) }, t("Audit report (PDF)")),
          live &&
            h("button", { class: "btn outline sm", onclick: async () => {
              await api(`/api/scans/${encodeURIComponent(id)}/cancel`, { method: "POST" }).catch(() => {});
              await refresh();
            } }, t("Cancel")),
        ),
      ),
      h(
        "div",
        { class: "kpis" },
        ...([
          [t("Status"), badge(s.status)],
          [t("Phase"), s.phase ?? "—"],
          [t("Evaluation"), s.result ? badge(s.result) : "—"],
          [t("Requirements"), fmt(d.evaluation?.length ?? null)],
          [t("Findings"), fmt(d.findings?.length ?? null)],
          [t("Agent runs"), `${d.runs.length} · ${fmt(tokens)} tok · ${usd(cost)}`],
        ] as [string, Child][]).map(([l, v]) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v", style: "font-size:15px" }, v))),
      ),
      s.message ? h("p", { class: "err-msg" }, s.message) : "",
    );
    const counts: Record<string, number | undefined> = {
      findings: d.findings?.length,
      sessions: d.tasks.length || undefined,
      threats: d.model?.threats?.length,
      assets: d.assets?.length,
    };
    const tabs = ["overview", "assets", "frameworks", "findings", "sessions", "threats", "spec", "outputs"];
    body.replaceChildren(
      h(
        "div",
        { class: "tabs" },
        ...tabs.map((x) =>
          h("button", { class: x === tab ? "on" : "", onclick: () => ((tab = x), render()) }, t(x), counts[x] ? h("span", { class: "count" }, counts[x]) : null),
        ),
      ),
      view(),
    );
  };

  const view = (): Node => {
    switch (tab) {
      case "overview":
        return overview(d);
      case "findings":
        return findingsView(d, id, refresh);
      case "frameworks":
        return frameworksView(d);
      case "assets":
      case "path": {
        // Assets as a table, or as the map the scan explored (the exploration path).
        if (tab === "path") (tab = "assets"), (assetMode = "map");
        const seg = h("div", { class: "seg", style: "margin-bottom:12px" }, ...(["table", "map"] as const).map((m) => h("button", { class: m === assetMode ? "on" : "", onclick: () => ((assetMode = m), render()) }, t(m))));
        return h("div", {}, seg, assetMode === "map" ? pathView() : assetsView(d));
      }
      case "sessions":
        return sessionsView();
      case "threats":
        return threatsView(d);
      case "spec":
        return specView(d, id);
      case "activity":
      case "broadcast":
        tab = "sessions";
        return sessionsView();
      case "outputs":
        return outputsView(id);
    }
    return h("div");
  };

  const openSession = (task: string) => {
    tab = "sessions";
    session = task;
    render();
  };
  const runState = (r: Run) => (r.status === "running" && d.scan.status !== "running" ? "interrupted" : r.status);

  /** Exploration path: one lane per phase; tasks hang from their phase, and the nodes agents add
   * (`parsentry path add`) grow to the right of the task that found them. */
  const pathView = (): Node => {
    const nodes = d.path?.nodes ?? [];
    if (!nodes.some((n) => n.kind !== "phase" && n.kind !== "task")) {
      return nodes.length || d.assets?.length ? graphView() : stagesView();
    }
    return graphView();
  };
  const graphView = (): Node => {
    // Dismissed leads are not shown: the map is what the scan stands on.
    const nodes = (d.path?.nodes ?? []).filter((n) => n.state !== "dismissed");
    // Assets: the rows of the asset table, one group per service (kind when none). Each group hangs
    // from the inventory that found it and links to the task that evaluated it (assets-<service>).
    const inv = nodes.find((n) => n.kind === "task" && n.label === "inventory") ?? nodes.find((n) => n.id === "phase:inventory");
    const rank = ["Failed", "Needs Review", "Not Run", "Passed"];
    const groups = new Map<string, AssetResult[]>();
    for (const a of (d.assets ?? []).filter((a) => !assetsPdOnly || a.asset.personal_data?.handles)) {
      const g = a.asset.service || t(a.asset.kind);
      groups.set(g, [...(groups.get(g) ?? []), a]);
    }
    const assetEdges: PathEdge[] = [];
    for (const [g, rows] of groups) {
      const id = `assets:${g}`;
      const kinds = [...new Set(rows.map((r) => t(r.asset.kind)))];
      const worst = rows.map((r) => r.result).sort((x, y) => (rank.indexOf(x) + 99) % 99 - ((rank.indexOf(y) + 99) % 99))[0] ?? "";
      nodes.push({ id, kind: "asset", label: `${g} (${rows.length})`, state: worst, task: null, note: [kinds.join(", "), ...rows.slice(0, 20).map((r) => r.asset.name), rows.length > 20 ? "…" : ""].filter(Boolean).join("\n"), ts: "" });
      if (inv) assetEdges.push({ src: inv.id, dst: id, rel: "found" });
      // Its review tasks: assets-<service>, or assets-<service>-NN when batched.
      const svc = rows[0].asset.service;
      for (const n of nodes) if (svc && n.kind === "task" && (n.label === `assets-${svc}` || new RegExp(`^assets-${svc.replace(/[^\w-]/g, "_")}-\\d+$`).test(n.label))) assetEdges.push({ src: id, dst: n.id, rel: "evaluated" });
    }
    const byId = new Map(nodes.map((n) => [n.id, n]));
    const edges = [...(d.path?.edges ?? []), ...assetEdges].filter((e) => byId.has(e.src) && byId.has(e.dst));
    const parent = new Map<string, string>();
    for (const e of edges) if (e.rel !== "next" && !parent.has(e.dst)) parent.set(e.dst, e.src);
    const place = new Map<string, { lane: string; depth: number }>();
    const locate = (id: string, seen = new Set<string>()): { lane: string; depth: number } => {
      const hit = place.get(id);
      if (hit) return hit;
      const n = byId.get(id)!;
      const p = parent.get(id);
      let at = { lane: id, depth: 0 };
      if (n.kind !== "phase" && p && !seen.has(p)) {
        seen.add(id);
        const up = locate(p, seen);
        at = { lane: up.lane, depth: up.depth + 1 };
      }
      place.set(id, at);
      return at;
    };
    nodes.forEach((n) => locate(n.id));
    const lanes = [...new Set(nodes.map((n) => place.get(n.id)!.lane))];
    const runsOf = (task: string) => d.runs.filter((r) => r.task === task);
    const nodeCard = (n: PathNode) => {
      const runs = n.kind === "task" ? runsOf(n.label) : n.kind === "phase" ? d.runs.filter((r) => r.phase === n.label) : [];
      const last = runs.at(-1);
      const live = d.scan.status === "running" && (n.kind === "task" ? last && runState(last) === "running" : n.id === `phase:${d.scan.phase}`);
      const meta =
        n.kind === "task" || n.kind === "phase"
          ? runs.length
            ? `${runs.length} ${t("runs")} · ${ms(runs.reduce((a, r) => a + (r.latency_ms ?? 0), 0))} · ${usd(runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0))}`
            : ""
          : n.kind === "asset"
            ? t(n.state)
            : n.state !== "open"
              ? t(n.state)
            : "";
      const el = h(
        n.kind === "task" || n.kind === "asset" ? "button" : "div",
        {
          class: `pnode k-${n.kind} st-${n.state}${live ? " live" : ""}`,
          "data-id": n.id,
          title: [n.label, n.note].filter(Boolean).join("\n"),
          ...(n.kind === "task" ? { onclick: () => openSession(n.label) } : n.kind === "asset" ? { onclick: () => ((assetMode = "table"), render()) } : {}),
        },
        h("span", { class: "pk" }, t(n.kind)),
        h("span", { class: "pl" }, n.kind === "phase" || (n.kind === "task" && n.label === "audit") ? t(n.label) : n.label),
        meta ? h("span", { class: "sub" }, meta) : "",
        n.task && n.kind !== "task" ? h("span", { class: "sub mono" }, n.task) : "",
      );
      return el;
    };
    const wrap = h("div", { class: "pgraph" });
    for (const lane of lanes) {
      const members = nodes.filter((n) => place.get(n.id)!.lane === lane);
      const depth = Math.max(...members.map((n) => place.get(n.id)!.depth));
      const cols = Array.from({ length: depth + 1 }, (_, i) => h("div", { class: "pcol" }, ...members.filter((n) => place.get(n.id)!.depth === i).map(nodeCard)));
      wrap.append(h("div", { class: "plane" }, ...cols));
    }
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("class", "pedges");
    wrap.prepend(svg);
    const draw = () => {
      if (!wrap.isConnected) return;
      const box = wrap.getBoundingClientRect();
      svg.setAttribute("width", String(wrap.scrollWidth));
      svg.setAttribute("height", String(wrap.scrollHeight));
      svg.replaceChildren();
      const at = (id: string) => wrap.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.getBoundingClientRect();
      for (const e of edges) {
        const a = at(e.src);
        const b = at(e.dst);
        if (!a || !b) continue;
        const down = e.rel === "next";
        const x1 = (down ? a.left + 24 : a.right) - box.left + wrap.scrollLeft;
        const y1 = (down ? a.bottom : a.top + a.height / 2) - box.top;
        const x2 = (down ? b.left + 24 : b.left) - box.left + wrap.scrollLeft;
        const y2 = (down ? b.top : b.top + b.height / 2) - box.top;
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        const c = down ? `M${x1},${y1} C${x1},${(y1 + y2) / 2} ${x2},${(y1 + y2) / 2} ${x2},${y2}` : `M${x1},${y1} C${x1 + 24},${y1} ${x2 - 24},${y2} ${x2},${y2}`;
        path.setAttribute("d", c);
        path.setAttribute("class", `r-${e.rel}`);
        svg.append(path);
      }
    };
    requestAnimationFrame(draw);
    new ResizeObserver(() => requestAnimationFrame(draw)).observe(wrap);
    const legend = h("div", { class: "plegend" }, ...["phase", "task", "asset", "goal", "intent", "fact", "finding", "hint"].map((k) => h("span", { class: `k-${k}` }, h("i"), t(k))));
    return card(t("Exploration path"), h("div", { class: "card-b" }, legend, wrap));
  };

  /** The stages the scan walked, in order, with what each produced (scans recorded before the path graph). */
  const stagesView = (): Node => {
    const live = d.scan.status === "running";
    const runs = [...d.runs].sort((a, b) => a.started.localeCompare(b.started));
    const checks = activity.filter((a) => a.kind === "check");
    const violations = checks.filter((a) => /violation/.test(a.summary)).length;
    const tlc = checks.filter((a) => /running/.test(a.summary)).length;
    type Stage = { key: string; runs: Run[]; at: string; out: Child[] };
    const stages: Stage[] = [];
    for (const r of runs) {
      let st = stages.find((x) => x.key === r.phase);
      if (!st) stages.push((st = { key: r.phase, runs: [], at: r.started, out: [] }));
      st.runs.push(r);
    }
    if (tlc) {
      const at = checks[0].ts;
      const i = stages.findIndex((x) => x.at > at);
      stages.splice(i < 0 ? stages.length : i, 0, { key: "check", runs: [], at, out: [] });
    }
    const counts: Record<string, Child[]> = {
      inventory: [`${fmt(d.assets?.length ?? null)} ${t("assets")}`],
      model: [`${fmt(d.model?.threats?.length ?? null)} ${t("threats")}`, `${fmt(d.model?.requirements?.length ?? null)} ${t("Requirements")}`],
      check: [`${tlc} TLC`, `${violations} ${t("violations")}`],
      conformance: [`${fmt(d.findings?.length ?? null)} ${t("findings")}`],
      translate: [t("Japanese")],
    };
    if (!stages.length) return h("div", { class: "card empty" }, t("No agent sessions yet. In skill mode the calling agent's own transcript is not recorded here."));
    const node = (st: Stage, i: number) => {
      const states = st.runs.map(runState);
      const running = live && i === stages.length - 1;
      const failed = states.some((x) => x === "failed" || x === "error");
      const dur = st.runs.reduce((a, r) => a + (r.latency_ms ?? 0), 0);
      const cost = st.runs.reduce((a, r) => a + (r.cost_usd ?? 0), 0);
      const tasks = [...new Set(st.runs.map((r) => r.task))];
      return h(
        "div",
        { class: `stage${running ? " live" : ""}${failed ? " bad" : ""}` },
        h("div", { class: "stage-h" }, h("span", { class: "stage-n" }, i + 1), h("b", {}, t(st.key)), h("span", { class: "sub mono" }, st.at.slice(11, 19))),
        h("div", { class: "stage-out" }, ...(counts[st.key] ?? []).map((c) => h("span", {}, c))),
        st.runs.length ? h("div", { class: "sub" }, `${st.runs.length} ${t("runs")} · ${ms(dur)} · ${usd(cost)}`) : "",
        tasks.length > 1 || (tasks.length === 1 && tasks[0] !== st.key)
          ? h(
              "div",
              { class: "stage-tasks" },
              ...tasks.map((x) => {
                const last = st.runs.filter((r) => r.task === x).at(-1)!;
                return h("button", { class: `task-chip s-${runState(last)}`, title: `${x} · ${t(runState(last))}`, onclick: () => openSession(x) }, x);
              }),
            )
          : st.runs.length
            ? h("button", { class: "btn outline sm", onclick: () => openSession(tasks[0]) }, t("Open session"))
            : "",
      );
    };
    return card(t("Exploration path"), h("div", { class: "card-b path" }, ...stages.map((st, i) => h("div", { class: "path-step" }, i ? h("span", { class: "path-arrow", "aria-hidden": "true" }, "→") : "", node(st, i)))));
  };

  /** Transcript per task: tool_use paired with its tool_result. */
  const sessionsView = (): Node => {
    const tasks = d.tasks.length ? d.tasks : [...new Set(activity.filter((a) => a.task).map((a) => a.task!))].map((t) => ({ id: t, phase: "", state: "", profile: null, attempts: 0 }));
    // Newest first: by the last run (or activity) of each task.
    const lastAt = (id: string) => d.runs.filter((r) => r.task === id).reduce((m, r) => (r.started > m ? r.started : m), activity.filter((a) => a.task === id).at(-1)?.ts ?? "");
    tasks.sort((a, b) => lastAt(b.id).localeCompare(lastAt(a.id)));
    if (!tasks.length) return h("div", { class: "card empty" }, t("No agent sessions yet. In skill mode the calling agent's own transcript is not recorded here."));
    // "All" gathers what agents reported with `parsentry broadcast`, across every task.
    const reports = activity.filter((a) => a.kind === "broadcast").sort((x, y) => x.seq - y.seq);
    session ??= "*";
    const list = h(
      "div",
      { class: "session-list" },
      h(
        "button",
        { class: session === "*" ? "on" : "", onclick: () => ((session = "*"), render()) },
        h("span", {}, h("b", {}, t("All"))),
        reports.length ? h("span", { class: "sub" }, `${reports.length}`) : null,
      ),
      ...tasks.map((t) => {
        const runs = d.runs.filter((r) => r.task === t.id);
        return h(
          "button",
          { class: t.id === session ? "on" : "", onclick: () => ((session = t.id), render()) },
          h("span", {}, chip(t.id === "audit" ? tx("audit") : t.id), " ", h("span", { class: "sub" }, tx(t.phase))),
          h("span", {}, t.state ? badge(t.state) : null, runs.length ? h("span", { class: "sub" }, ` ${runs.length}×`) : null),
        );
      }),
    );
    if (session === "*") {
      const tr = h(
        "div",
        { class: "transcript" },
        ...(reports.length
          ? reports.map((a) =>
              h(
                "div",
                { class: "step" },
                h("span", { class: "ts" }, a.ts.slice(11, 19)),
                h("div", { class: "report" }, a.task ? h("button", { class: "task-chip", onclick: () => ((session = a.task!), render()) }, a.task) : "", a.tool ? h("span", { class: `bc-chip s-${a.tool}` }, t(a.tool)) : "", md(a.summary, "md tight")),
              ),
            )
          : [h("div", { class: "empty" }, "—")]),
        d.scan.status === "running" ? h("div", { class: "live" }, h("i"), h("i"), h("i"), " streaming") : null,
      );
      requestAnimationFrame(() => (tr.scrollTop = tr.scrollHeight));
      return h("div", { class: "card sessions" }, list, tr);
    }
    const steps = activity.filter((a) => a.task === session && a.kind !== "path");
    const results = new Map(steps.filter((a) => a.kind === "tool_result" && a.tool_use_id).map((a) => [a.tool_use_id!, a]));
    const runs = d.runs.filter((r) => r.task === session);
    const tr = h(
      "div",
      { class: "transcript" },
      runs.length
        ? h(
            "div",
            { class: "meta", style: "padding:8px 0" },
            ...runs.map((r) => h("div", {}, `run #${r.id} · `, chip(r.profile), ` ${r.model ?? ""} · `, badge(r.status), ` · ${ms(r.latency_ms)} · ${fmt(r.input_tokens)} in / ${fmt(r.output_tokens)} out · ${usd(r.cost_usd)}`, r.error ? h("div", { class: "err-msg" }, r.error) : null)),
          )
        : null,
      ...steps
        .filter((a) => !(a.kind === "tool_result" && a.tool_use_id && steps.some((u) => u.kind === "tool_use" && u.tool_use_id === a.tool_use_id)))
        .map((a) => h("div", { class: "step" }, h("span", { class: "ts" }, a.ts.slice(11, 19)), block(a, results.get(a.tool_use_id ?? "")))),
      d.scan.status === "running" && d.tasks.find((t) => t.id === session)?.state === "running" ? h("div", { class: "live" }, h("i"), h("i"), h("i"), " streaming") : null,
    );
    requestAnimationFrame(() => (tr.scrollTop = tr.scrollHeight));
    // Input below the transcript when the session can be continued: a finished Claude session.
    const canReply = d.scan.status !== "running" && runs.some((r) => r.session && /claude/i.test(`${r.model ?? ""} ${r.profile}`));
    if (!canReply) return h("div", { class: "card sessions" }, list, tr);
    const box = h("textarea", { rows: "3", placeholder: t("Message to continue this session"), class: "reply-in" }) as HTMLTextAreaElement;
    const send = h("button", { class: "btn sm" }, t("Send")) as HTMLButtonElement;
    send.onclick = async () => {
      const message = box.value.trim();
      if (!message) return;
      send.disabled = true;
      try {
        await api(`/api/scans/${encodeURIComponent(id)}/sessions/${encodeURIComponent(session!)}/reply`, { method: "POST", headers: { "content-type": "application/json", "x-parsentry": "1" }, body: JSON.stringify({ message }) });
        box.value = "";
        setTimeout(refresh, 1500);
      } catch (e) {
        alert(String((e as Error).message ?? e));
      } finally {
        send.disabled = false;
      }
    };
    return h("div", { class: "card sessions" }, list, h("div", { class: "session-main" }, tr, h("div", { class: "reply" }, box, send)));
  };

  const refresh = async () => {
    try {
      d = await api<Detail>(`/api/scans/${encodeURIComponent(id)}`);
      render();
    } catch {}
  };
  render();

  // Live: SSE replay + tail; reconnects resume from the last seq.
  // ?still renders the current state once (screenshots, printing).
  if (STATIC || currentQuery().has("still")) {
    const r = await fetch(dataUrl(`/api/scans/${encodeURIComponent(id)}/activity`));
    if (r.ok) for (const a of (await r.json()) as Activity[]) if (!seen.has(a.seq)) (seen.add(a.seq), activity.push(a));
    render();
    return;
  }
  const es = new EventSource(`/api/scans/${encodeURIComponent(id)}/stream`);
  let pending: ReturnType<typeof setTimeout> | null = null;
  es.addEventListener("activity", (e) => {
    const a = JSON.parse((e as MessageEvent).data) as Activity;
    if (seen.has(a.seq)) return;
    seen.add(a.seq);
    activity.push(a);
    if (!pending) {
      pending = setTimeout(async () => {
        pending = null;
        if (activity.some((x) => ["phase", "check", "complete", "failover", "path"].includes(x.kind))) await refresh();
        else render();
      }, 300);
    }
  });
  cleanup = () => es.close();
}

function block(a: Activity, result?: Activity): Node {
  switch (a.kind) {
    case "tool_use": {
      const det = h("details", { class: "tool" }, h("summary", {}, h("b", {}, a.tool ?? "tool"), h("span", { class: "mono sub" }, a.summary.replace(a.tool ?? "", "").trim()), result ? badge(result.is_error ? "error" : "ok") : h("span", { class: "sub" }, "…")));
      det.addEventListener("toggle", async () => {
        if (!det.open || det.querySelector("pre")) return;
        const [u, r] = await Promise.all([api<any>(`/api/activity/${a.seq}`), result ? api<any>(`/api/activity/${result.seq}`) : null]);
        det.append(h("pre", {}, pretty(u.detail)), r ? h("pre", {}, r.detail ?? r.summary) : "");
      }, { once: false });
      return det;
    }
    case "broadcast":
      return h("div", { class: "report" }, a.tool ? h("span", { class: `bc-chip s-${a.tool}` }, t(a.tool)) : "", md(a.summary, "md tight"));
    case "thinking":
      return lazyText(a, "thinking");
    case "text":
      return lazyText(a, "textblock");
    case "result":
      return h("div", { class: `result ${a.is_error ? "err" : ""}` }, md(a.summary, "md tight"));
    case "tool_result":
      return h("div", { class: a.is_error ? "err-msg" : "sub" }, a.summary);
    case "guard":
      return guardLine(a.summary);
    default:
      return h("div", { class: "sub mono" }, a.summary);
  }
}
function lazyText(a: Activity, cls: string) {
  const el = h("div", { class: cls }, md(a.summary, "md tight"));
  if (a.summary.length >= 190 || a.summary.endsWith("…")) {
    const more = h("button", { class: "btn outline sm", style: "margin-top:4px", onclick: async () => {
      const full = await api<any>(`/api/activity/${a.seq}`);
      el.replaceChildren(md(full.detail ?? a.summary, "md tight"));
    } }, "more");
    return h("div", {}, el, more);
  }
  return el;
}
const pretty = (s: string | null) => {
  try {
    return JSON.stringify(JSON.parse(s ?? ""), null, 2);
  } catch {
    return s ?? "";
  }
};

/** Minimal Markdown for agent-written text: headings, bullets, numbered lists, fences, paragraphs,
 * **bold**, *italic*, `code`. Builds DOM text nodes only, so agent output never becomes HTML. */
function md(src: string, cls = "md"): HTMLElement {
  const inline = (line: string): Node[] =>
    line
      .split(/(\*\*[^*]+\*\*|`[^`]+`|(?<![\w*])\*[^*\s][^*]*\*(?![\w*]))/)
      .filter(Boolean)
      .map((p) =>
        p.length > 4 && p.startsWith("**") && p.endsWith("**")
          ? h("b", {}, p.slice(2, -2))
          : p.length > 2 && p.startsWith("`") && p.endsWith("`")
            ? h("code", {}, p.slice(1, -1))
            : p.length > 2 && p.startsWith("*") && p.endsWith("*")
              ? h("i", {}, p.slice(1, -1))
              : document.createTextNode(p),
      );
  const out = h("div", { class: cls });
  let list: HTMLElement | null = null;
  let fence: string[] | null = null;
  for (const raw of src.split("\n")) {
    const line = raw.trimEnd();
    if (/^\s*```/.test(line)) {
      if (fence) out.append(h("pre", {}, fence.join("\n"))), (fence = null);
      else (fence = []), (list = null);
      continue;
    }
    if (fence) {
      fence.push(raw);
      continue;
    }
    const b = /^\s*(?:[-*]|(\d+)\.) (.*)$/.exec(line);
    if (b) {
      const tag = b[1] ? "ol" : "ul";
      if (!list || list.tagName.toLowerCase() !== tag) out.append((list = h(tag)));
      list.append(h("li", {}, ...inline(b[2])));
      continue;
    }
    list = null;
    const hd = /^(#{1,4}) (.*)$/.exec(line);
    if (hd) out.append(h(hd[1].length === 1 ? "h2" : "h3", {}, ...inline(hd[2])));
    else if (line.trim()) out.append(h("p", {}, ...inline(line)));
  }
  if (fence) out.append(h("pre", {}, fence.join("\n")));
  return out;
}

function overview(d: Detail): Node {
  if (!d.evaluation) {
    return card(t("Progress"), table([t("Task"), t("Phase"), t("State"), t("Profile"), [t("Attempts"), "num"]], d.tasks.map((t) => [chip(t.id), t.phase, badge(t.state), t.profile ?? "—", num(t.attempts)])));
  }
  const by = (r: string) => d.evaluation!.filter((e) => e.result === r).length;
  const total = d.evaluation.length || 1;
  const seg = (r: string, color: string) => h("span", { style: `width:${(by(r) / total) * 100}%;background:${color}` });
  return h(
    "div",
    { class: "grid" },
    card(
      t("Requirements"),
      h(
        "div",
        {},
        h("div", { class: "card-b" }, h("div", { class: "bar" }, seg("Failed", "var(--destructive)"), seg("Needs Review", "var(--warning)"), seg("Not Run", "var(--muted-foreground)"), seg("Passed", "var(--success)")), h("div", { class: "meta", style: "margin-top:6px" }, `${by("Passed")} passed · ${by("Failed")} failed · ${by("Needs Review")} need review · ${by("Not Run")} not run`)),
        table([t("Requirement"), t("Result"), t("Why")], d.evaluation.map((r) => [h("div", {}, h("b", { class: "mono" }, r.requirement), h("div", {}, (lang === "ja" && r.text_ja) || r.text)), badge(r.result), h("span", { class: "sub" }, (lang === "ja" && r.reasons_ja?.length ? r.reasons_ja : r.reasons).join("; "))])),
      ),
    ),
  );
}

let assetsPdOnly = false;
function assetsView(d: Detail): Node {
  const all = d.assets ?? [];
  if (!all.length) return h("div", { class: "card empty" }, t("No asset inventory. It is built when the inputs contain code, IaC or interface definitions."));
  const wrap = h("div", { class: "grid" });
  const draw = () => {
    const rows = all.filter((a) => !assetsPdOnly || a.asset.personal_data?.handles);
    const kinds = [...new Set(all.map((a) => a.asset.kind))];
    const pd = all.filter((a) => a.asset.personal_data?.handles);
    const toggle = h("label", { style: "display:flex;gap:6px;align-items:center;margin:0;font-weight:400" }, h("input", { type: "checkbox", checked: assetsPdOnly, onchange: (e: Event) => ((assetsPdOnly = (e.target as HTMLInputElement).checked), draw()) }), t("Personal data only"));
    wrap.replaceChildren(
      h(
        "div",
        { class: "kpis" },
        ...([
          [t("Assets"), String(all.length)],
          [t("Personal data"), `${pd.length}`],
          [t("Failed"), String(all.filter((a) => a.result === "Failed").length)],
          [t("Kinds"), kinds.join(", ")],
        ] as [string, string][]).map(([l, v]) => h("div", { class: "card kpi" }, h("div", { class: "l" }, l), h("div", { class: "v", style: "font-size:15px" }, v))),
      ),
      card(
        t("Assets"),
        h(
          "div",
          {},
          ...rows.map((a) =>
            h(
              "details",
              { class: "finding", style: "display:block" },
              h(
                "summary",
                { style: "display:flex;gap:10px;align-items:center;flex-wrap:wrap;margin:0;color:var(--foreground)" },
                badge(a.result),
                h("span", { class: "badge plain" }, t(a.asset.kind)),
                h("b", { class: "mono" }, a.asset.name),
                a.asset.personal_data?.handles ? h("span", { class: "badge t-warn" }, `${t("Personal data")}: ${(a.asset.personal_data.categories ?? []).join(", ")}`) : null,
                a.asset.service ? h("span", { class: "sub" }, a.asset.service) : null,
                a.asset.location ? h("span", { class: "sub mono" }, `${a.asset.location.artifact} ${a.asset.location.locator}`) : null,
              ),
              a.verdicts.length
                ? table(
                    [t("Requirement"), t("Result"), t("Evidence"), t("Location")],
                    a.verdicts.map((v) => [h("b", { class: "mono" }, v.requirement), badge(v.verdict), (lang === "ja" && v.evidence_ja) || v.evidence, v.artifact ? h("code", {}, `${v.artifact}${v.line ? `:${v.line}` : ""}`) : "—"]),
                  )
                : h("p", { class: "sub" }, t("No requirement applies to this asset.")),
            ),
          ),
        ),
        toggle,
      ),
    );
  };
  draw();
  return wrap;
}

function frameworksView(d: Detail): Node {
  const fr = d.frameworks ?? [];
  if (!fr.length) return h("div", { class: "card empty" }, t("No frameworks were given as inputs. Add framework:<id> to the inputs."));
  const by = new Map<string, typeof fr>();
  for (const r of fr) by.set(r.framework, [...(by.get(r.framework) ?? []), r]);
  return h(
    "div",
    { class: "grid" },
    ...[...by].map(([f, rs]) => {
      const addressed = rs.filter((r) => r.result !== "Not Addressed").length;
      return card(
        h("span", {}, f, h("span", { class: "sub" }, `  ${addressed}/${rs.length} ${t("addressed")}`)),
        table(
          [t("Criterion"), t("Result"), t("Requirements")],
          rs.map((r) => [h("div", {}, h("b", { class: "mono" }, r.criterion), " ", h("span", {}, r.title)), badge(r.result), h("span", { class: "mono sub" }, r.requirements.join(", ") || "—")]),
        ),
      );
    }),
  );
}

let findingsGroup: "none" | "requirement" | "threat" | "asset" | "technique" | "rule" | "file" | "level" = "requirement";
let findingsMode: "list" | "map" = "list";
let crossMode: "list" | "map" = "list";
let findingsTechnique: string | null = null;

function findingsView(d: Detail, id: string, refresh: () => Promise<void>): Node {
  const verdict = new Map((d.feedback ?? []).map((f) => [f.finding, f]));
  // Triage teaches later scans: confirmed and false-positive verdicts become lessons in their prompts.
  const triage = (f: Finding) => {
    const v = verdict.get(f.id);
    const send = async (value: string) => {
      const note = value === "false_positive" ? (noteInput.value || "") : noteInput.value;
      await api(`/api/scans/${encodeURIComponent(id)}/feedback`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ finding: f.id, rule: f.rule, title: f.title, verdict: value, note }),
      }).catch(() => {});
      setTimeout(refresh, 1500);
    };
    const noteInput = h("input", { type: "text", placeholder: t("Note for future scans"), value: v?.note ?? "", style: "max-width:320px;height:26px" });
    return h(
      "div",
      { style: "display:flex;gap:6px;align-items:center;margin-top:10px;flex-wrap:wrap" },
      v ? badge(v.verdict === "confirmed" ? "confirmed" : "false positive") : null,
      h("button", { class: "btn outline sm", onclick: () => send("confirmed") }, t("Confirm")),
      h("button", { class: "btn outline sm", onclick: () => send("false_positive") }, t("False positive")),
      v ? h("button", { class: "btn outline sm", onclick: () => send("clear") }, t("Clear")) : null,
      noteInput,
    );
  };
  if (!d.findings) return h("div", { class: "card empty" }, t("Findings appear when the scan completes."));
  const order: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const fs = [...d.findings].sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3));
  const item = (f: Finding) =>
    h(
      "div",
      { class: "finding" },
      h("h4", {}, badge(f.level), (lang === "ja" && f.ja?.title) || f.title),
      h(
        "div",
        { class: "meta" },
        h("code", {}, f.rule),
        f.requirements.length ? ` · ${f.requirements.join(", ")}` : "",
        f.threats.length ? ` · ${f.threats.join(", ")}` : "",
        f.spec ? ` · ${f.spec.config}` : "",
        f.location ? h("span", {}, " · ", h("code", {}, `${f.location.artifact}${f.location.line ? `:${f.location.line}` : ""}`)) : "",
        f.cwe.length ? ` · ${f.cwe.join(", ")}` : "",
        f.attack?.length ? ` · ${f.attack.map((x) => x.id).join(", ")}` : "",
      ),
      h("div", { class: "msg" }, md((lang === "ja" && f.ja?.message) || f.message, "md tight")),
      f.trace.length ? traceView(f.trace) : null,
      STATIC ? null : triage(f),
    );

  // Grouping: a finding can belong to several requirements, threats or assets, so it appears in
  // each of its groups; the header says how many findings the group holds, by level.
  const threatTitle = new Map<string, string>((d.model?.threats ?? []).map((x: any) => [x.id, (lang === "ja" && x.ja?.title) || x.title]));
  const reqText = new Map<string, string>((d.evaluation ?? []).map((r) => [r.requirement, (lang === "ja" && r.text_ja) || r.text]));
  const reqResult = new Map<string, string>((d.evaluation ?? []).map((r) => [r.requirement, r.result]));
  const assetsOf = new Map<string, string[]>();
  for (const a of d.assets ?? []) for (const fid of a.findings ?? []) assetsOf.set(fid, [...(assetsOf.get(fid) ?? []), a.asset.name]);
  const keys = (f: Finding): string[] => {
    switch (findingsGroup) {
      case "requirement":
        return f.requirements;
      case "threat":
        return f.threats;
      case "asset":
        return assetsOf.get(f.id) ?? [];
      case "technique":
        return [...new Set((f.attack ?? []).map((x) => `${x.id} ${x.name}`))];
      case "rule":
        return [f.rule];
      case "file":
        return f.location ? [f.location.artifact] : [];
      case "level":
        return [f.level];
    }
    return [];
  };
  const label = (k: string): Child => {
    if (findingsGroup === "requirement") return h("span", {}, h("b", { class: "mono" }, k), " ", reqText.get(k) ?? "", " ", reqResult.has(k) ? badge(reqResult.get(k)) : "");
    if (findingsGroup === "threat") return h("span", {}, h("b", { class: "mono" }, k), " ", threatTitle.get(k) ?? "");
    if (findingsGroup === "rule" || findingsGroup === "file") return h("code", {}, k);
    if (findingsGroup === "level") return badge(k);
    return h("b", {}, k);
  };
  const levels = (xs: Finding[]) => {
    const n = (l: string) => xs.filter((f) => f.level === l).length;
    return h("span", { class: "glevels" }, ...(["error", "warning", "note"] as const).filter((l) => n(l)).map((l) => h("span", { class: `badge ${TONE[l] ?? "t-muted"}` }, `${t(l)} ${n(l)}`)));
  };
  const seg = h(
    "div",
    { class: "seg" },
    ...(["none", "requirement", "threat", "asset", "technique", "rule", "file", "level"] as const).map((g) =>
      h("button", { class: g === findingsGroup ? "on" : "", onclick: () => ((findingsGroup = g), rerender()) }, t(g === "none" ? "No grouping" : g)),
    ),
  );
  const body = h("div", { class: "card-b" });
  const rerender = () => {
    seg.querySelectorAll("button").forEach((b, i) => b.classList.toggle("on", ["none", "requirement", "threat", "asset", "technique", "rule", "file", "level"][i] === findingsGroup));
    if (findingsGroup === "none") return body.replaceChildren(...fs.map(item));
    const groups = new Map<string, Finding[]>();
    const none: Finding[] = [];
    for (const f of fs) {
      const ks = keys(f);
      if (!ks.length) none.push(f);
      for (const k of ks) groups.set(k, [...(groups.get(k) ?? []), f]);
    }
    const sev = (xs: Finding[]) => xs.filter((f) => f.level === "error").length * 1e6 + xs.filter((f) => f.level === "warning").length * 1e3 + xs.length;
    const sorted = [...groups.entries()].sort((a, b) => (findingsGroup === "level" ? (order[a[0]] ?? 3) - (order[b[0]] ?? 3) : sev(b[1]) - sev(a[1]) || a[0].localeCompare(b[0])));
    if (none.length) sorted.push([t("Not linked"), none]);
    body.replaceChildren(
      h("div", { class: "sub", style: "padding-bottom:8px" }, `${sorted.length} ${t("groups")}`),
      ...sorted.map(([k, xs]) => {
        const det = h("details", { class: "fgroup" }, h("summary", {}, h("span", { class: "gl" }, label(k)), h("span", { class: "gc" }, levels(xs), h("b", {}, xs.length))));
        // Render a group's findings only when it is opened: large scans have hundreds.
        det.addEventListener("toggle", () => {
          if (det.open && det.childElementCount === 1) det.append(...xs.map(item));
        });
        return det;
      }),
    );
  };
  rerender();
  const mode = h(
    "div",
    { class: "seg", style: "margin-bottom:12px" },
    ...(["list", "map"] as const).map((m) => h("button", { class: m === findingsMode ? "on" : "", onclick: () => ((findingsMode = m), refreshView()) }, t(m === "list" ? "list" : "ATT&CK map"))),
  );
  const holder = h("div", {});
  const refreshView = () => {
    mode.querySelectorAll("button").forEach((b, i) => b.classList.toggle("on", ["list", "map"][i] === findingsMode));
    holder.replaceChildren(findingsMode === "map" ? attackMap(fs, item) : card(`${fs.length} ${t("findings")}`, body, seg));
  };
  refreshView();
  return h("div", {}, mode, holder);
}

/** Findings on the MITRE ATT&CK matrix: tactics as columns, each technique a cell with its findings' count and worst level. */
function attackMap(fs: Finding[], item: (f: Finding) => Node): Node {
  const rank: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const cells = new Map<string, { t: Technique; fs: Finding[] }>();
  for (const f of fs)
    for (const x of f.attack ?? []) {
      const k = `${x.tactic}|${x.id}`;
      const c = cells.get(k) ?? { t: x, fs: [] };
      c.fs.push(f);
      cells.set(k, c);
    }
  const unmapped = fs.filter((f) => !f.attack?.length);
  const list = h("div", { class: "card-b" });
  const show = (title: string, xs: Finding[]) => list.replaceChildren(h("div", { class: "sub", style: "padding-bottom:8px" }, `${title} · ${xs.length} ${t("findings")}`), ...xs.map(item));
  const worst = (xs: Finding[]) => xs.reduce((w, f) => ((rank[f.level] ?? 3) < (rank[w] ?? 3) ? f.level : w), "note");
  const cols = TACTICS.map(([slug, id, name]) => {
    const cs = [...cells.values()].filter((c) => c.t.tactic === slug).sort((a, b) => (rank[worst(a.fs)] ?? 3) - (rank[worst(b.fs)] ?? 3) || b.fs.length - a.fs.length);
    return h(
      "div",
      { class: `atk-col${cs.length ? "" : " empty"}` },
      h("div", { class: "atk-head", title: `${id} ${name}` }, lang === "ja" ? TACTIC_JA[slug] : name, h("span", { class: "sub" }, ` ${cs.length}`)),
      ...cs.map((c) =>
        h(
          "button",
          {
            class: `atk-cell lv-${worst(c.fs)}${findingsTechnique === `${slug}|${c.t.id}` ? " on" : ""}`,
            title: `${c.t.id} ${c.t.name}`,
            onclick: (e: Event) => {
              findingsTechnique = `${slug}|${c.t.id}`;
              (e.currentTarget as HTMLElement).parentElement?.parentElement?.querySelectorAll(".atk-cell.on").forEach((n) => n.classList.remove("on"));
              (e.currentTarget as HTMLElement).classList.add("on");
              show(`${c.t.id} ${c.t.name}`, c.fs);
            },
          },
          h("span", { class: "mono" }, c.t.id),
          h("span", { class: "atk-name" }, c.t.name),
          h("b", {}, String(c.fs.length)),
        ),
      ),
    );
  });
  const sel = findingsTechnique && cells.get(findingsTechnique);
  if (sel) show(`${sel.t.id} ${sel.t.name}`, sel.fs);
  else list.replaceChildren(h("div", { class: "sub" }, cells.size ? t("Select a technique to list its findings.") : t("No ATT&CK mapping yet: it is made when the scan reaches its report.")));
  return h(
    "div",
    {},
    card(
      `MITRE ATT&CK · ${cells.size} ${t("techniques")}`,
      h("div", { class: "card-b" }, h("div", { class: "atk" }, ...cols), unmapped.length ? h("button", { class: "btn outline sm", style: "margin-top:10px", onclick: () => show(t("No technique"), unmapped) }, `${t("No technique")} · ${unmapped.length}`) : null),
    ),
    card(t("findings"), list),
  );
}

/** Counterexample: one column per state, changed values highlighted. */
function traceView(trace: State[]): Node {
  const names = [...new Set(trace.flatMap((s) => s.vars.map(([k]) => k)))];
  const val = (s: State, k: string) => s.vars.find(([n]) => n === k)?.[1] ?? "";
  return h(
    "details",
    { open: true },
    h("summary", {}, `Counterexample · ${trace.length} states`),
    h(
      "div",
      { class: "tbl-wrap trace" },
      h(
        "table",
        {},
        h("thead", {}, h("tr", {}, h("th", {}, ""), ...trace.map((s) => h("th", { title: s.action }, `${s.index}. ${s.action.split(" line ")[0]}`)))),
        h("tbody", {}, ...names.map((k) => h("tr", {}, h("th", {}, k), ...trace.map((s, i) => h("td", { class: i > 0 && val(trace[i - 1], k) !== val(s, k) ? "changed" : "" }, val(s, k)))))),
      ),
    ),
  );
}

function threatsView(d: Detail): Node {
  if (!d.model) return h("div", { class: "card empty" }, t("The threat model appears after the model phase."));
  const m = d.model;
  return h(
    "div",
    { class: "grid" },
    m.summary ? h("p", { style: "margin:0" }, (lang === "ja" && m.ja?.summary) || m.summary) : null,
    card(t("Data flow diagram"), h("div", { class: "card-b" }, dfdView(m))),
    card(t("Threats"), table([t("Threat"), t("Severity"), "STRIDE", t("Requirements"), t("Properties")], (m.threats ?? []).map((t: any) => [h("div", {}, h("b", { class: "mono" }, t.id), " ", (lang === "ja" && t.ja?.title) || t.title, h("div", { class: "sub" }, (lang === "ja" && t.ja?.description) || t.description)), badge(t.severity), (t.stride ?? []).join(", "), h("span", { class: "mono" }, (t.requirements ?? []).join(", ")), h("code", {}, (t.properties ?? []).join(", "))]))),
    h(
      "div",
      { class: "grid cols-2" },
      card(t("Requirements"), table([t("Id"), t("Text"), t("Source")], (m.requirements ?? []).map((r: any) => [h("b", { class: "mono" }, r.id), (lang === "ja" && d.evaluation?.find((e: ReqResult) => e.requirement === r.id)?.text_ja) || r.text, h("span", { class: "sub mono wrap-any" }, r.source ? `${r.source.artifact} ${r.source.locator ?? ""}` : "")]))),
      card(t("Actors & boundaries"), table([t("Id"), t("Name"), t("Trust")], [...(m.actors ?? []).map((a: any) => [h("b", { class: "mono" }, a.id), a.name, badge(a.trust === "untrusted" ? "high" : a.trust === "partial" ? "medium" : "low")]), ...(m.boundaries ?? []).map((b: any) => [h("b", { class: "mono" }, b.id), b.name, h("span", { class: "sub" }, "boundary")])])),
    ),
  );
}

/** DFD: actors (external entities, colored by trust) and assets as nodes in layers from the untrusted side,
 *  flows as edges; an edge crossing a trust boundary is dashed and labelled with it. Assets carry their threats. */
function dfdView(m: any): Node {
  const NS = "http://www.w3.org/2000/svg";
  const el = (tag: string, a: Record<string, string | number>, text?: string) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(a)) n.setAttribute(k, String(v));
    if (text !== undefined) n.textContent = text;
    return n;
  };
  const actors: any[] = m.actors ?? [];
  const assets: any[] = m.assets ?? [];
  const flows: any[] = (m.flows ?? []).filter((f: any) => f.from && f.to);
  const boundaries = new Map<string, any>((m.boundaries ?? []).map((b: any) => [b.id, b]));
  if (!actors.length && !assets.length) return h("div", { class: "sub" }, t("The model names no actors or assets."));
  const sevRank: Record<string, number> = { critical: 4, high: 3, medium: 2, low: 1 };
  const threatsOf = new Map<string, any[]>();
  for (const th of m.threats ?? []) for (const a of th.assets ?? []) threatsOf.set(a, [...(threatsOf.get(a) ?? []), th]);
  const trustRank: Record<string, number> = { untrusted: 0, partial: 1, trusted: 2 };
  // Layers: actors first (untrusted on top), then each asset one past its deepest source.
  const rank = new Map<string, number>(actors.map((a) => [a.id, 0]));
  for (const a of assets) rank.set(a.id, 1);
  for (let i = 0; i < assets.length + 1; i++)
    for (const f of flows) if (rank.has(f.from) && rank.has(f.to) && !actors.some((a) => a.id === f.to)) rank.set(f.to, Math.max(rank.get(f.to)!, Math.min(rank.get(f.from)! + 1, assets.length)));
  const cols = new Map<number, any[]>();
  for (const n of [...actors.map((a) => ({ ...a, kind: "actor" })), ...assets.map((a) => ({ ...a, kind: "asset" }))]) {
    const r = rank.get(n.id) ?? 1;
    cols.set(r, [...(cols.get(r) ?? []), n]);
  }
  const ranks = [...cols.keys()].sort((a, b) => a - b);
  for (const r of ranks) cols.get(r)!.sort((a, b) => (trustRank[a.trust] ?? 3) - (trustRank[b.trust] ?? 3) || a.id.localeCompare(b.id));
  const W = 190, Hn = 46, GX = 110, GY = 26, PAD = 20;
  const pos = new Map<string, { x: number; y: number }>();
  ranks.forEach((r, ci) => cols.get(r)!.forEach((n, ri) => pos.set(n.id, { x: PAD + ci * (W + GX), y: PAD + ri * (Hn + GY) })));
  const width = PAD * 2 + ranks.length * W + (ranks.length - 1) * GX;
  const height = PAD * 2 + Math.max(...ranks.map((r) => cols.get(r)!.length)) * (Hn + GY);
  const svg = el("svg", { viewBox: `0 0 ${width} ${height}`, class: "dfd", width, role: "img", "aria-label": t("Data flow diagram") });
  const defs = el("defs", {});
  const mk = el("marker", { id: "dfd-arrow", viewBox: "0 0 10 10", refX: 9, refY: 5, markerWidth: 7, markerHeight: 7, orient: "auto-start-reverse" });
  mk.append(el("path", { d: "M0 0L10 5L0 10z", class: "dfd-arrowhead" }));
  defs.append(mk);
  svg.append(defs);
  for (const f of flows) {
    const a = pos.get(f.from), b = pos.get(f.to);
    if (!a || !b) continue;
    const x1 = a.x + W, y1 = a.y + Hn / 2;
    const back = b.x <= a.x;
    const x2 = back ? b.x + W : b.x, y2 = b.y + Hn / 2;
    const cx = back ? Math.max(x1, x2) + 60 : (x1 + x2) / 2;
    const crosses: string[] = f.crosses ?? [];
    const g = el("g", { class: `dfd-flow${crosses.length ? " cross" : ""}` });
    const title = el("title", {}, `${f.id}: ${f.from} → ${f.to}${f.data ? ` — ${f.data}` : ""}${crosses.length ? `\n${crosses.map((c) => `${c} ${boundaries.get(c)?.name ?? ""}`).join("\n")}` : ""}`);
    g.append(title, el("path", { d: `M${x1} ${y1} C${cx} ${y1} ${cx} ${y2} ${x2} ${y2}`, "marker-end": "url(#dfd-arrow)" }));
    const mx = (x1 + x2) / 2 + (back ? 30 : 0), my = (y1 + y2) / 2;
    if (f.data) g.append(el("text", { x: mx, y: my - 6, class: "dfd-label", "text-anchor": "middle" }, f.data.length > 28 ? f.data.slice(0, 27) + "…" : f.data));
    if (crosses.length) g.append(el("text", { x: mx, y: my + 12, class: "dfd-bound", "text-anchor": "middle" }, crosses.join(" ")));
    svg.append(g);
  }
  for (const [id, p] of pos) {
    const n = [...cols.values()].flat().find((x) => x.id === id);
    const ths = threatsOf.get(id) ?? [];
    const worst = ths.reduce((w, x) => Math.max(w, sevRank[x.severity] ?? 0), 0);
    const cls = n.kind === "actor" ? `dfd-actor tr-${n.trust}` : `dfd-asset${worst >= 3 ? " sev-hi" : worst ? " sev-lo" : ""}`;
    const g = el("g", { class: cls });
    g.append(el("title", {}, `${id} ${n.name}${n.kind === "actor" ? ` (${n.trust})` : ""}${n.description ? `\n${n.description}` : ""}${ths.length ? `\n${ths.map((x) => `${x.id} [${x.severity}] ${(lang === "ja" && x.ja?.title) || x.title}`).join("\n")}` : ""}`));
    g.append(el("rect", { x: p.x, y: p.y, width: W, height: Hn, rx: n.kind === "actor" ? 2 : 12 }));
    g.append(el("text", { x: p.x + 10, y: p.y + 18, class: "dfd-id" }, id));
    g.append(el("text", { x: p.x + 10, y: p.y + 35, class: "dfd-name" }, n.name.length > 26 ? n.name.slice(0, 25) + "…" : n.name));
    if (ths.length) g.append(el("text", { x: p.x + W - 10, y: p.y + 18, class: "dfd-th", "text-anchor": "end" }, `${ths.length} ${t("threats")}`));
    svg.append(g);
  }
  const legend = h(
    "div",
    { class: "dfd-legend sub" },
    h("span", {}, h("i", { class: "sw tr-untrusted" }), t("untrusted")),
    h("span", {}, h("i", { class: "sw tr-partial" }), t("partial")),
    h("span", {}, h("i", { class: "sw tr-trusted" }), t("trusted")),
    h("span", {}, h("i", { class: "sw asset" }), t("asset")),
    h("span", {}, h("i", { class: "sw cross" }), t("crosses a trust boundary")),
  );
  const bl = [...boundaries.values()].map((b) => h("div", {}, h("b", { class: "mono" }, b.id), " ", b.name, b.description ? h("span", { class: "sub" }, ` — ${b.description}`) : ""));
  return h(
    "div",
    {},
    h("div", { class: "dfd-wrap" }, svg),
    legend,
    flows.length ? null : h("div", { class: "sub", style: "margin-top:6px" }, t("This model has no data flows yet; a new scan's model includes them.")),
    bl.length ? h("div", { class: "dfd-bounds" }, h("div", { class: "sub" }, t("Trust boundaries")), ...bl) : null,
  );
}

function specView(d: Detail, id: string): Node {
  if (!d.model) return h("div", { class: "card empty" }, t("The specification appears after the model phase."));
  const wrap = h("div", { class: "grid" });
  wrap.append(card(t("TLC runs"), table([t("Model"), t("Expect"), t("Result"), [t("States"), "num"], [t("Time"), "num"]], (d.check?.runs ?? []).map((r) => [h("code", {}, r.config), `${r.expect}${r.property ? ` ${r.property}` : ""}`, h("span", {}, badge(tlcBadge(r.expect, r.result.outcome)), r.result.violated ? h("span", { class: "mono sub" }, ` ${r.result.violated}`) : ""), num(fmt(r.result.distinct_states)), num(ms(Math.round((r.result.seconds ?? 0) * 1000)))]))));
  const files = new Set<string>();
  for (const s of d.model.specs ?? []) {
    files.add(s.module);
    for (const m of s.models ?? []) files.add(m.config);
  }
  for (const f of files) {
    const pre = h("pre", {}, "…");
    wrap.append(card(h("span", { class: "mono" }, f), h("div", { class: "card-b" }, pre)));
    fetch(dataUrl(`/api/scans/${encodeURIComponent(id)}/files/model/${f}`))
      .then((r) => (r.ok ? r.text() : `(${r.status})`))
      .then((t) => (pre.textContent = t));
  }
  return wrap;
}

/** A sanity model that is refuted as expected is a pass, not a risk. */
function tlcBadge(expect: string, outcome: string): string {
  if (outcome !== "violation") return outcome;
  return expect === "violation" ? "pass" : outcome;
}

function outputsView(id: string): Node {
  const files = ["report.md", "report.en.md", "report.ja.md", "findings.sarif.json", "evaluation-log.yaml", "findings.json", "evaluation.json", "corpus.json"];
  const base = `/api/scans/${encodeURIComponent(id)}/files/`;
  // The API needs the x-parsentry header, so files are fetched, not linked.
  const get = (f: string) => fetch(dataUrl(base + f), { headers: { "x-parsentry": "1" } });
  const save = async (f: string) => {
    const r = await get(f);
    if (!r.ok) return void (pre.textContent = `${f}: ${r.status === 404 ? t("not written by this scan") : r.status}`);
    const url = URL.createObjectURL(await r.blob());
    const a = h("a", { href: url, download: `${id}-${f}` });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60_000);
  };
  const pre = h("pre", {}, t("Select an output."));
  const auditBtn = h("button", { class: "btn sm", onclick: () => auditReport(id, auditBtn) }, t("Audit report (PDF)"));
  return card(
    t("Outputs"),
    h(
      "div",
      { class: "card-b" },
      h("div", { style: "margin-bottom:10px" }, auditBtn),
      table(
        [t("File"), ""],
        files.map((f) => [
          h("code", {}, f),
          h(
            "span",
            { style: "display:flex;gap:6px;justify-content:flex-end" },
            h("button", { class: "btn outline sm", onclick: async () => {
              const r = await get(f);
              pre.textContent = r.ok ? await r.text() : `${f}: ${r.status === 404 ? t("not written by this scan") : r.status}`;
            } }, t("View")),
            h("button", { class: "btn outline sm", onclick: () => save(f) }, t("Download")),
          ),
        ]),
      ),
      pre,
    ),
  );
}

// ---- discovery ----------------------------------------------------------------

type Draft = { id: string; title: string; inputs: string[]; source: string; score: number; signals: Record<string, string[]>; reason: string; status: string; scan: string | null; updated: string; scope?: string | null };

type ScopeRow = { id: string; kind: string; value: string; last_discovered: string | null; candidates: number };
type Scopes = { config?: string; configured?: boolean; interval?: number; text?: string; scopes: ScopeRow[]; error?: string };
type Hit = { title: string; inputs: string[]; source: string; score: number; signals: Record<string, string[]>; reason: string };

/** A scope as written in scopes.yaml. */
const scopeText = (s: { kind: string; value: string }) => `${s.kind}: ${s.value}`;
const every = (sec?: number) => (!sec ? "6h" : sec % 86400 === 0 ? `${sec / 86400}d` : sec % 3600 === 0 ? `${sec / 3600}h` : `${Math.round(sec / 60)}m`);
let discoveryQuery = "";

/** Scopes, read-only: they are edited in scopes.yaml, like harness.yaml. */
function scopesCard(sc: Scopes, compact = false) {
  const rows = sc.scopes.map((s) => [
    h("span", { class: "badge plain" }, s.kind),
    h("span", { class: "mono" }, s.value),
    ...(compact ? [] : [num(s.candidates || "—"), h("span", { class: "sub" }, s.last_discovered ? ago(s.last_discovered) : t("not yet"))]),
  ]);
  const file = h("details", { class: "yaml" }, h("summary", { class: "sub" }, sc.configured ? sc.config ?? "scopes.yaml" : `${t("Defaults in force; write them to edit:")} parsentry scope init`), h("pre", {}, sc.text ?? ""));
  return card(
    h("span", {}, `${sc.scopes.length} ${t("Scopes")} `, hint(`${t("Edit scopes.yaml to change what is discovered. New or changed scopes are discovered at once, every scope again every")} ${every(sc.interval)}.`)),
    h(
      "div",
      {},
      sc.error ? h("p", { class: "err-msg card-b", style: "margin:0" }, sc.error) : "",
      rows.length
        ? table(compact ? [t("Kind"), t("Scope")] : [t("Kind"), t("Scope"), [t("Candidates"), "num"], t("Discovered")], rows)
        : h("div", { class: "empty" }, t("No scopes. Add them to scopes.yaml.")),
      h(
        "div",
        { class: "card-b", style: "border-top:1px solid var(--border);display:grid;gap:6px" },
        file,
      ),
    ),
    compact ? h("a", { href: "/discovery", class: "sub" }, `${t("Discovery")} →`) : undefined,
  );
}

async function discoveryPage() {
  crumbs.replaceChildren(h("b", {}, t("Discovery")));
  const [drafts, sc] = await Promise.all([api<Draft[]>("/api/drafts"), api<Scopes>("/api/scopes").catch((x) => ({ scopes: [], error: String((x as Error).message) }) as Scopes)]).catch(
    (x) => (fail(x), [null, null] as const),
  );
  if (!drafts || !sc) return;
  const last = await api<DiscoverReport | null>("/api/discover/last").catch(() => null);
  const scopeById = new Map(sc.scopes.map((s) => [s.id, s]));
  const err = h("p", { class: "err-msg" });
  const alertErr = (x: unknown) => (err.textContent = String((x as Error).message ?? x));

  // Discovery runs in the background; re-render when it has written its report.
  const run = h("button", { class: "btn outline sm", onclick: async () => {
    err.textContent = "";
    run.disabled = true;
    run.textContent = t("Discovering…");
    await api("/api/discover", { method: "POST" }).catch(alertErr);
    const before = last?.at;
    const timer = setInterval(async () => {
      const r = await api<DiscoverReport | null>("/api/discover/last").catch(() => null);
      if (r && r.at !== before) {
        clearInterval(timer);
        if (currentPath() === "/discovery") route();
      }
    }, 2000);
    cleanup = () => clearInterval(timer);
  } }, t("Run discovery"));

  const startWith = async (inputs: string[], btn: HTMLButtonElement, draft?: string, active: ActiveTarget[] = []) => {
    btn.disabled = true;
    err.textContent = "";
    const r = await api<{ id: string }>(draft ? `/api/drafts/${draft}/start` : "/api/scans", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ inputs, active }) }).catch((x) => (alertErr(x), null));
    btn.disabled = false;
    if (r) setTimeout(() => navigate(`/scans/${encodeURIComponent(r.id)}`), 600);
  };

  let frameworks: { id: string; title: string }[] | null = null;
  /** Edit a candidate's inputs (one per line, with completion; frameworks as chips) and start the scan. */
  const editor = (title: string, inputs: string[], row: HTMLElement, draft?: string) => {
    const chosen = new Set(inputs.filter((i) => i.startsWith("framework:")).map((i) => i.slice(10)));
    const chips = h("div", { style: "display:flex;gap:4px;flex-wrap:wrap" });
    const drawChips = () =>
      chips.replaceChildren(
        ...(frameworks ?? []).map((f) =>
          h("button", { class: `btn sm ${chosen.has(f.id) ? "" : "outline"}`, title: f.title, onclick: () => (chosen.has(f.id) ? chosen.delete(f.id) : chosen.add(f.id), drawChips()) }, f.id),
        ),
      );
    if (frameworks) drawChips();
    else api<{ id: string; title: string }[]>("/api/frameworks").then((fs) => ((frameworks = fs), drawChips())).catch(() => {});
    const lines = () => paths.value().split("\n").map((x) => x.trim()).filter(Boolean);
    const act = activeSection(() => lines());
    const start = () => startWith([...lines(), ...[...chosen].map((f) => `framework:${f}`)], go, draft, act.selected());
    const paths = field({ value: inputs.filter((i) => !i.startsWith("framework:")).join("\n"), onModEnter: start });
    const go = h("button", { class: "btn sm", onclick: start }, t("Start scan"));
    row.replaceChildren(
      h(
        "td",
        { colspan: "7" },
        h(
          "div",
          { style: "display:grid;gap:8px" },
          h("b", {}, title, " ", hint(t("Inputs, one per line: paths, owner/repo, url:<URL>. ⌘Enter starts the scan."))),
          paths.el,
          chips,
          act.el,
          h("div", { style: "display:flex;gap:6px" }, go, h("button", { class: "btn outline sm", onclick: () => route() }, t("Cancel"))),
        ),
      ),
    );
    setTimeout(() => paths.focus(), 50);
  };
  const actions = (title: string, inputs: string[], draft?: string) => {
    const startBtn: HTMLButtonElement = h("button", { class: "btn sm", onclick: () => startWith(inputs, startBtn, draft) }, t("Start"));
    return h(
      "span",
      { style: "display:flex;gap:6px" },
      startBtn,
      h("button", { class: "btn outline sm", onclick: (e: Event) => editor(title, inputs, (e.currentTarget as HTMLElement).closest("tr")!, draft) }, t("Edit")),
      draft
        ? h("button", { class: "btn outline sm", onclick: async () => {
            await api(`/api/drafts/${draft}/dismiss`, { method: "POST" }).catch(() => {});
            route();
          } }, t("Dismiss"))
        : "",
    );
  };

  const signals = (s: Record<string, string[]>) => h("div", { style: "display:flex;gap:4px;flex-wrap:wrap" }, ...Object.entries(s).map(([k, v]) => h("span", { class: "badge plain", title: v.join("\n") }, `${k} ${v.length}`)));

  // One table like the records page: filters on top, group rows carrying their totals.
  const q0 = currentQuery();
  const f = { source: q0.get("source") ?? "", status: q0.get("status") ?? "draft", signal: q0.get("signal") ?? "", by: q0.get("by") ?? "scope", view: q0.get("view") ?? "table" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "scope") && !(k === "status" && v === "draft") && !(k === "view" && v === "table")));
    if (discoveryQuery) u.set("q", discoveryQuery);
    history.replaceState(null, "", `/discovery${u.size ? `?${u}` : ""}`);
  };
  if (q0.get("q")) discoveryQuery = q0.get("q")!;
  const matches = (d: { title: string; source: string; reason: string; inputs: string[]; signals: Record<string, string[]>; scope?: string | null }, q: string) => {
    const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
    const scope = d.scope ? scopeById.get(d.scope) : undefined;
    const hay = [d.title, d.source, d.reason, ...d.inputs, ...d.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")), ...Object.keys(d.signals), ...Object.values(d.signals).flat(), scope ? scopeText(scope) : ""].join(" ").toLowerCase();
    return terms.every((x) => hay.includes(x));
  };
  const select = (key: "source" | "status" | "signal", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  // Signals as one quiet line; each name shows its evidence on hover.
  const sigText = (sg: Record<string, string[]>) =>
    h("span", {}, ...Object.entries(sg).flatMap(([k, v], i) => [i ? " · " : "", h("span", { title: v.join("\n") }, `${k} ${v.length}`)]));
  const uniq = (xs: string[]) => [...new Set(xs.filter(Boolean))].sort();
  const cols = [t("Candidate"), t("Source"), t("Signals"), [t("Score"), "num"], t("Status"), t("Updated"), ""] as (string | [string, string])[];
  const candRow = (d: Draft) => {
    const scope = d.scope ? scopeById.get(d.scope) : undefined;
    return h(
      "tr",
      {},
      h("td", {}, h("b", {}, d.title), h("div", { class: "mono", style: "font-size:12px" }, d.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" ")), scope && f.by !== "scope" ? h("div", { style: "font-size:12px" }, scopeText(scope)) : ""),
      h("td", {}, h("span", { class: "badge plain" }, t(d.source))),
      h("td", { class: "signals" }, sigText(d.signals)),
      num(h("b", {}, d.score)),
      h("td", {}, d.status === "started" && d.scan ? h("a", { href: `/scans/${encodeURIComponent(d.scan)}` }, badge("started")) : badge(d.status)),
      h("td", { class: "nowrap", title: d.updated }, ago(d.updated)),
      h("td", { class: "nowrap" }, d.status === "draft" && !STATIC ? actions(d.title, d.inputs, d.id) : ""),
    );
  };
  const hitRow = (c: Hit) =>
    h(
      "tr",
      {},
      h("td", {}, h("b", {}, c.title), h("div", { class: "mono", style: "font-size:12px" }, c.inputs.join(" "))),
      h("td", {}, h("span", { class: "badge plain" }, t(c.source))),
      h("td", { class: "signals" }, sigText(c.signals)),
      num(h("b", {}, c.score)),
      h("td", {}, badge("not saved")),
      h("td", {}, ""),
      h("td", { class: "nowrap" }, actions(c.title, c.inputs)),
    );
  let hits: Hit[] | null = null;
  let hitsFor = "";
  let searching = false;
  const open = new Set<string>();
  const wrap = h("div");
  const viewSeg = () => h("div", { class: "seg" }, ...["table", "graph"].map((k) => h("button", { class: k === f.view ? "on" : "", onclick: () => ((f.view = k), draw()) }, t(k))));

  // The graph: the ontology folded into units; a node, a folded group or a tag is a scan range.
  let onto: Onto | null = null;
  const toggled = new Set<string>();
  let picked: { kind: "unit" | "tag"; id: string } | null = null;
  let view: { k: number; x: number; y: number } | null = null;
  let graphH = 0;
  const drawGraph = async () => {
    if (!onto) onto = await api<Onto>("/api/graph").catch(() => ({ nodes: [], edges: [], groups: [] }));
    const g = onto;
    const q = discoveryQuery.toLowerCase();
    const { units, links } = fold(g, toggled);
    const { width, height } = layout(units, links, Math.max(0.8, (wrap.clientWidth || innerWidth - 300) / (graphH || Math.max(320, innerHeight - 420))));
    const NS = "http://www.w3.org/2000/svg";
    const el = (tag: string, attrs: Record<string, string | number>, ...kids: (Node | string)[]) => {
      const n = document.createElementNS(NS, tag);
      for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, String(v));
      n.append(...kids);
      return n;
    };
    const tagGroup = picked?.kind === "tag" ? g.groups.find((x) => x.id === picked!.id) : undefined;
    const inTag = (u: Unit) => !!tagGroup && u.entities.some((e) => tagGroup.members.includes(e.id));
    const isPicked = (u: Unit) => (picked?.kind === "unit" && picked.id === u.id) || inTag(u);
    const hit = (u: Unit) => !q || [u.label, ...u.entities.flatMap((e) => [e.name, e.type, e.source, ...e.tags])].join(" ").toLowerCase().includes(q);
    const pos = new Map(units.map((u) => [u.id, u]));
    // The type is the mark's shape: org a square, repository a circle, domain a diamond, others a triangle.
    const mark = (u: Unit, r: number) =>
      u.folded || u.type === "repository"
        ? el("circle", { r })
        : u.type === "org"
          ? el("rect", { x: -r, y: -r, width: 2 * r, height: 2 * r, rx: 1.5 })
          : u.type === "domain"
            ? el("path", { d: `M0 ${-r * 1.3}L${r * 1.3} 0L0 ${r * 1.3}L${-r * 1.3} 0Z` })
            : el("path", { d: `M0 ${-r * 1.2}L${r * 1.1} ${r * 0.8}L${-r * 1.1} ${r * 0.8}Z` });
    const world = el(
      "g",
      {},
      ...links.map((l) =>
        el("line", { x1: pos.get(l.a)!.x, y1: pos.get(l.a)!.y, x2: pos.get(l.b)!.x, y2: pos.get(l.b)!.y, class: l.rels.every((r) => r.rel === "same-as") ? "same" : "" }, el("title", {}, l.rels.map((r) => `${r.rel} · ${r.source}: ${r.evidence}`).join("\n"))),
      ),
      ...units.map((u) => {
        const on = isPicked(u);
        const r = radius(u) + (on && !u.folded ? 2 : 0);
        const node = el(
          "g",
          { class: `onode t-${u.type}${u.folded ? " folded" : ""}${hit(u) ? "" : " faint"}${on ? " picked" : ""}`, transform: `translate(${u.x},${u.y})`, tabindex: 0 },
          el("title", {}, u.folded ? `${u.label}\n${u.entities.length} ${t("entities")}` : u.entities.map((e) => `${e.type} · ${e.source} · ${e.name}${e.tags.length ? ` · ${e.tags.join(", ")}` : ""}`).join("\n")),
          mark(u, r),
          ...(u.folded ? [el("text", { class: "count", y: 4, "text-anchor": "middle" }, String(new Set(u.entities.map((e) => e.id)).size))] : []),
          el("text", { x: radius(u) + 6, y: 4 }, shortLabel(u)),
        );
        // A folded group opens on click; any other unit becomes the selection.
        const act = () => {
          if (u.folded) (toggled.has(u.id) ? toggled.delete(u.id) : toggled.add(u.id)), (picked = null), (view = null);
          else picked = on && picked?.kind === "unit" ? null : { kind: "unit", id: u.id };
          draw();
        };
        node.addEventListener("click", () => !dragged && act());
        node.addEventListener("keydown", (e) => (e as KeyboardEvent).key === "Enter" && act());
        return node;
      }),
    );
    const svg = el("svg", { class: "ograph", role: "img", "aria-label": t("graph") }, world) as SVGSVGElement;
    // Fit to the viewport; the wheel zooms around the pointer and a drag pans.
    const apply = () => {
      world.setAttribute("transform", `translate(${view!.x},${view!.y}) scale(${view!.k})`);
    };
    const fit = () => {
      const w = svg.clientWidth || 800;
      const hh = svg.clientHeight || 600;
      // Never so small that labels drop under 11px; what does not fit is a drag away.
      const k = Math.max(11 / FONT, Math.min(1, (w - 32) / Math.max(1, width), (hh - 32) / Math.max(1, height)));
      view = { k, x: Math.max(16, (w - width * k) / 2), y: Math.max(16, (hh - height * k) / 2) };
      apply();
    };
    svg.addEventListener("wheel", (e) => {
      e.preventDefault();
      const rect = svg.getBoundingClientRect();
      const [px, py] = [e.clientX - rect.left, e.clientY - rect.top];
      const k = Math.max(0.2, Math.min(4, view!.k * Math.exp(-e.deltaY * 0.0015)));
      view = { k, x: px - ((px - view!.x) * k) / view!.k, y: py - ((py - view!.y) * k) / view!.k };
      apply();
    }, { passive: false });
    let drag: { x: number; y: number } | null = null;
    let dragged = false;
    svg.addEventListener("pointerdown", (e) => ((drag = { x: e.clientX, y: e.clientY }), (dragged = false)));
    svg.addEventListener("pointermove", (e) => {
      if (!drag || !view) return;
      const [mx, my] = [e.clientX - drag.x, e.clientY - drag.y];
      if (!dragged && Math.hypot(mx, my) < 4) return;
      if (!dragged) svg.setPointerCapture(e.pointerId);
      dragged = true;
      view = { ...view, x: view.x + mx, y: view.y + my };
      drag = { x: e.clientX, y: e.clientY };
      apply();
    });
    const end = () => (drag = null);
    svg.addEventListener("pointerup", end);
    svg.addEventListener("pointercancel", end);
    // The range the selection names, and what starting it would scan.
    let range: { label: string; inputs: string[]; component?: string; folded?: boolean } | null = null;
    if (tagGroup) range = { label: `#${tagGroup.label}`, inputs: tagGroup.inputs };
    else if (picked?.kind === "unit") {
      const u = units.find((x) => x.id === picked!.id);
      if (u) range = { label: u.label, inputs: u.inputs, component: u.component, folded: u.folded };
    }
    const component = range?.component ? g.groups.find((x) => x.id === range!.component) : undefined;
    const rangeRows = range
      ? [
          h(
            "tr",
            {},
            h("td", {}, h("b", {}, range.label), h("div", { class: "mono ograph-inputs", title: range.inputs.join("\n") }, range.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" "))),
            h("td", { class: "nowrap" }, range.inputs.length && !STATIC ? actions(range.label, range.inputs) : range.inputs.length ? "" : h("span", {}, t("Nothing to scan in this selection."))),
          ),
          ...(component && !range.folded
            ? [
                h(
                  "tr",
                  {},
                  h("td", {}, h("b", {}, component.label), h("div", { class: "mono ograph-inputs", title: component.inputs.join("\n") }, component.inputs.map((i) => i.replace(/^\/(Users|home)\/[^/]+/, "~")).join(" "))),
                  h("td", { class: "nowrap" }, component.inputs.length && !STATIC ? actions(component.label, component.inputs) : ""),
                ),
              ]
            : []),
        ]
      : [];
    const foldBtn = range?.component
      ? h("button", { class: "btn outline sm", onclick: () => (toggled.has(range!.component!) ? toggled.delete(range!.component!) : toggled.add(range!.component!), (picked = null), (view = null), draw()) }, range.folded ? t("Unfold") : t("Fold"))
      : "";
    const tags = g.groups.filter((x) => x.kind === "tag");
    const gwrap = h("div", { class: "ograph-wrap" }, svg);
    wrap.replaceChildren(
      h("div", { class: "records-bar", style: "justify-content:space-between;align-items:center" }, hint(t("Scroll to zoom, drag to pan. Click a group to open it; pick a node or a tag to scan it.")), viewSeg()),
      g.nodes.length
        ? h(
            "div",
            {},
            tags.length ? h("div", { class: "seg", style: "margin-bottom:8px" }, ...tags.map((x) => h("button", { class: picked?.id === x.id ? "on" : "", onclick: () => ((picked = picked?.id === x.id ? null : { kind: "tag", id: x.id }), draw()) }, `#${x.label}`))) : "",
            rangeRows.length ? h("div", { class: "tbl-wrap" }, h("table", { class: "records discovery" }, h("tbody", {}, ...rangeRows))) : "",
            foldBtn ? h("div", { style: "margin:8px 0" }, foldBtn) : "",
            gwrap,
          )
        : h("div", { class: "empty" }, t("No entities yet. Run discovery, or add them with parsentry discover add.")),
    );
    // The graph takes the rest of the window, so neither it nor the page scrolls.
    const size = () => {
      if (!gwrap.isConnected) return removeEventListener("resize", size);
      gwrap.style.height = `${Math.max(200, innerHeight - gwrap.getBoundingClientRect().top - window.scrollY - 24)}px`;
      // Whatever the page puts below the graph (its padding) is taken off too.
      const over = document.documentElement.scrollHeight - innerHeight;
      if (over > 0) gwrap.style.height = `${Math.max(200, gwrap.clientHeight - over)}px`;
      graphH = gwrap.clientHeight;
      if (!view) fit();
      else apply();
    };
    requestAnimationFrame(size);
    addEventListener("resize", size);
  };

  const draw = () => {
    sync();
    if (f.view === "graph") return void drawGraph();
    const list = drafts.filter(
      (d) => (!f.source || d.source === f.source) && (!f.status || d.status === f.status) && (!f.signal || f.signal in d.signals) && (!discoveryQuery || matches(d, discoveryQuery)),
    );
    const body = h("tbody");
    const groupRow = (k: string, label: Child, xs: { score: number; status?: string }[], extra?: Child) => {
      const isOpen = !open.has(k);
      const started = xs.filter((x) => x.status === "started").length;
      body.append(
        h(
          "tr",
          { class: "grow", onclick: () => (open.has(k) ? open.delete(k) : open.add(k), draw()) },
          h("td", { colspan: "3" }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, label), extra ? h("span", {}, " ", extra) : ""),
          num(xs.length ? Math.max(...xs.map((x) => x.score)) : "—"),
          h("td", {}, h("span", { class: "badge t-muted" }, started ? `${started}/${xs.length}` : `${xs.length}`)),
          h("td", {}, ""),
          h("td", {}, ""),
        ),
      );
      return isOpen;
    };
    // Search hits first: found now, kept nowhere.
    if (searching || hits) {
      const shown = (hits ?? []).filter((c) => !c.inputs.every((i) => drafts.some((d) => d.inputs.includes(i))));
      if (groupRow("__search", `${t("Search")} “${hitsFor}”`, shown, searching ? t("Searching…") : undefined)) body.append(...shown.map(hitRow));
    }
    const key = (d: Draft) => (f.by === "scope" ? (d.scope ?? "") : f.by === "source" ? d.source : f.by === "status" ? d.status : "");
    const label = (k: string): Child => (f.by === "scope" ? (scopeById.get(k) ? scopeText(scopeById.get(k)!) : t("Not linked")) : t(k));
    if (f.by === "none") body.append(...list.map(candRow));
    else {
      const groups = new Map<string, Draft[]>();
      for (const d of list) groups.set(key(d), [...(groups.get(key(d)) ?? []), d]);
      for (const [k, xs] of [...groups.entries()].sort((a, b) => Math.max(...b[1].map((x) => x.score)) - Math.max(...a[1].map((x) => x.score))))
        if (groupRow(k, label(k), xs)) body.append(...xs.map(candRow));
    }
    const grouping = h("div", { class: "seg" }, ...["scope", "source", "status", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    wrap.replaceChildren(
      h("div", { class: "records-bar", style: "justify-content:space-between" }, viewSeg(), grouping),
      body.childElementCount
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records discovery" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, h("tfoot", {}, h("tr", {}, h("td", { colspan: "3" }, h("b", {}, t("Total"))), num(""), h("td", {}, h("b", {}, `${list.length}`)), h("td", {}, ""), h("td", {}, "")))))
        : h("div", { class: "empty" }, discoveryQuery ? t("No candidate matches.") : t("No candidates yet. Add scopes to scopes.yaml, or wait for the launchd job.")),
    );
  };

  let searchSeq = 0;
  const dig = async (q: string) => {
    const mine = ++searchSeq;
    searching = true;
    hitsFor = q;
    hits = [];
    draw();
    const r = await api<{ candidates: Hit[]; skipped: unknown[] }>("/api/search", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ q }) }).catch((x) => (alertErr(x), null));
    if (mine !== searchSeq) return;
    searching = false;
    hits = r ? r.candidates : null;
    draw();
  };

  // Search only: typing filters the candidates; Enter also digs for the words.
  const search = h("input", { type: "search", placeholder: t("Search candidates, Enter to dig: keyword, owner/repo, path…"), value: discoveryQuery, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => {
    discoveryQuery = search.value.trim();
    if (!discoveryQuery) (hits = null), (searching = false);
    draw();
  });
  search.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || e.isComposing) return;
    e.preventDefault();
    discoveryQuery = search.value.trim();
    draw();
    // A path or URL is only filtered; words are dug for.
    if (discoveryQuery && !STATIC && !/^(\/|~|\.\/|https?:)/.test(discoveryQuery)) void dig(discoveryQuery);
  });
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("source", t("Source"), uniq(drafts.map((d) => d.source)).map((v) => [v, t(v)])),
    select("status", t("Status"), uniq(drafts.map((d) => d.status)).map((v) => [v, t(v)])),
    select("signal", t("Signals"), uniq(drafts.flatMap((d) => Object.keys(d.signals))).map((v) => [v, v])),
  );

  app.replaceChildren(
    h("div", { class: "page-head" }, h("h1", {}, t("Discovery"), " ", hint(t(f.view === "graph" ? "Entities found by discovery and added by agents, with their relations. Same-as entities are one node; large groups are folded. Pick a node, a group or a tag to scan that range." : "Scopes are discovered passively; start a scan from the candidates."))), STATIC ? "" : run),
    controls,
    err,
    wrap,
    h("div", { style: "height:24px" }),
    scopesCard(sc),
  );
  draw();
  if (discoveryQuery) search.focus();
}

type DiscoverReport = { at: string };

// ---- sandbox -----------------------------------------------------------------

/** A sandbox guard row from /api/sandbox. Bytes are null when they were not measured. */
type Guard = { seq: number; scan: string; task: string | null; run: number | null; ts: string; guard: "net" | "fs" | "honeytoken"; decision: "allow" | "deny"; op: string | null; target: string; via: string | null; reason: string | null; bytes_up: number | null; bytes_down: number | null };
const bytes = (n: number | null) => (n === null ? "" : n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`);
/** One guard row in a session transcript: `allow api.anthropic.com:443`, `deny write /etc/x`. */
function guardLine(summary: string): Node {
  const [decision, ...rest] = summary.split(" ");
  return h("div", { class: "guard-line mono" }, badge(decision === "allow" ? "allow" : "deny"), h("span", {}, rest.join(" ")));
}
const MAX_GUARD_ROWS = 5000;

/** The sandbox log: every connection an agent opens and every access the sandbox refuses, live. */
async function guardLog(): Promise<{ el: Node; stop: () => void }> {
  const rows = (await api<Guard[]>(`/api/sandbox?limit=${MAX_GUARD_ROWS}`).catch(() => null)) ?? [];
  const row = (g: Guard) =>
    h(
      "tr",
      {},
      h("td", { class: "mono nowrap", title: g.ts }, g.ts.slice(5, 19).replace("T", " ")),
      h("td", {}, h("a", { href: `/scans/${encodeURIComponent(g.scan)}?tab=sessions` }, g.scan)),
      h("td", {}, g.task ? chip(g.task) : ""),
      h("td", {}, t(g.guard === "fs" ? "File" : g.guard === "honeytoken" ? "Honeytoken" : "Network")),
      h("td", {}, badge(g.decision)),
      h("td", { class: "mono" }, g.op ? `${g.op} ${g.target}` : g.target),
      num(bytes(g.bytes_up)),
      num(bytes(g.bytes_down)),
    );
  const body = h("tbody", {}, ...rows.map(row));
  const empty = h("div", { class: "empty" }, t("No sandbox events yet."));
  empty.hidden = rows.length > 0;
  const el = h(
    "section",
    { id: "logs" },
    h("h2", { class: "section-h" }, t("Logs"), " ", hint(`${t("Every agent run executes inside sandbox-runtime. Each connection it opens and each file access the sandbox refuses is listed here as it happens, newest first; bytes are counted when a connection closes.")} ${t("A honeytoken row means an agent read a decoy secret planted outside its task. Its run was stopped at once and the task failed.")}`)),
    h(
      "div",
      { class: "tbl-wrap" },
      h(
        "table",
        { class: "sandbox-log" },
        h("thead", {}, h("tr", {}, ...[t("Time"), t("Scan"), t("Task"), t("Kind"), t("Decision"), t("Target")].map((c) => h("th", {}, c)), h("th", { class: "num" }, t("Sent")), h("th", { class: "num" }, t("Received")))),
        body,
      ),
    ),
    empty,
  );
  if (STATIC) return { el, stop: () => {} };
  // Live: tail every scan's guard rows; newest on top, the DOM capped.
  const seen = new Set(rows.map((r) => r.seq));
  const es = new EventSource(`/api/sandbox/stream?since=${rows[0]?.seq ?? 0}`);
  es.addEventListener("activity", (e) => {
    const g = JSON.parse((e as MessageEvent).data) as Guard;
    if (seen.has(g.seq)) return;
    seen.add(g.seq);
    body.prepend(row(g));
    empty.hidden = true;
    while (body.childElementCount > MAX_GUARD_ROWS) body.lastElementChild?.remove();
  });
  return { el, stop: () => es.close() };
}

// ---- records ------------------------------------------------------------------

async function recordsPage() {
  crumbs.replaceChildren(h("b", {}, t("Records")));
  const runs = await api<Run[]>("/api/runs").catch((x) => (fail(x), null));
  if (!runs) return;
  const name = (r: Run) => (r.inputs ? short(JSON.parse(r.inputs)) : (r.scan ?? ""));
  // Filters live in the URL so a filtered view can be linked and survives reloads.
  const q = currentQuery();
  const f = { q: q.get("q") ?? "", scan: q.get("scan") ?? "", phase: q.get("phase") ?? "", profile: q.get("profile") ?? "", model: q.get("model") ?? "", status: q.get("status") ?? "", since: q.get("since") ?? "", by: q.get("by") ?? "scan" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "scan")));
    history.replaceState(null, "", `/records${u.size ? `?${u}` : ""}`);
  };
  const SINCE: Record<string, number> = { "24h": 864e5, "7d": 7 * 864e5, "30d": 30 * 864e5 };
  const opts = (k: keyof Run | "name") => [...new Set(runs.map((r) => (k === "name" ? name(r) : String(r[k] ?? ""))).filter(Boolean))].sort();
  const select = (key: "scan" | "phase" | "profile" | "model" | "status", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  const search = h("input", { type: "search", placeholder: t("Search scan, task, model, error"), value: f.q, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => ((f.q = search.value), draw()));
  const since = h("select", { onchange: () => ((f.since = since.value), draw()) }, ...[["", t("All time")], ["24h", "24h"], ["7d", "7d"], ["30d", "30d"]].map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
  since.value = f.since;
  const scans = [...new Map(runs.filter((r) => r.scan).map((r) => [r.scan!, name(r)])).entries()].sort((a, b) => a[1].localeCompare(b[1]));
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("scan", t("Scan"), scans),
    select("phase", t("Phase"), opts("phase").map((v) => [v, t(v)])),
    select("profile", t("Profile"), opts("profile").map((v) => [v, v])),
    select("model", t("Model"), opts("model").map((v) => [v, v])),
    select("status", t("Status"), opts("status").map((v) => [v, t(v)])),
    since,
  );
  const wrap = h("div");
  const open = new Set<string>();
  const draw = () => {
    sync();
    const now = Date.now();
    const needle = f.q.trim().toLowerCase();
    const rows = runs.filter(
      (r) =>
        (!f.scan || r.scan === f.scan) &&
        (!f.phase || r.phase === f.phase) &&
        (!f.profile || r.profile === f.profile) &&
        (!f.model || r.model === f.model) &&
        (!f.status || r.status === f.status) &&
        (!f.since || now - Date.parse(r.started) <= SINCE[f.since]) &&
        (!needle || [name(r), r.scan, r.task, r.phase, r.profile, r.model, r.error].some((x) => x?.toLowerCase().includes(needle))),
    );
    const sum = (xs: Run[], k: (r: Run) => number) => xs.reduce((a, r) => a + k(r), 0);
    // One table: group rows carry the group's totals in the same columns as the runs under them,
    // and the footer carries the totals of everything the filters let through.
    const totals = (xs: Run[]) => {
      const failed = xs.filter((r) => r.status !== "ok").length;
      const lat = xs.filter((r) => r.latency_ms);
      return [
        // Succeeded out of all, green when every run succeeded; otherwise the failures out of all, red.
        failed ? h("span", { class: "badge t-err" }, `${failed}/${xs.length}`) : h("span", { class: "badge t-ok" }, `${xs.length}/${xs.length}`),
        num(lat.length ? ms(Math.round(sum(lat, (r) => r.latency_ms ?? 0) / lat.length)) : "—"),
        num(fmt(sum(xs, (r) => r.input_tokens))),
        num(fmt(sum(xs, (r) => r.output_tokens))),
        num(fmt(sum(xs, (r) => r.cache_read + r.cache_write))),
        num(usd(sum(xs, (r) => r.cost_usd ?? 0))),
      ];
    };
    const cols = [t("When"), t("Scan"), t("Task"), t("Profile"), t("Model"), t("Status"), [t("Latency"), "num"], [t("In"), "num"], [t("Out"), "num"], [t("Cache"), "num"], [t("Cost"), "num"]] as (string | [string, string])[];
    const runRow = (r: Run) =>
      h(
        "tr",
        {},
        h("td", { class: "nowrap", title: r.started }, ago(r.started)),
        h("td", {}, r.scan ? h("a", { href: `/scans/${encodeURIComponent(r.scan)}` }, name(r)) : "—"),
        h("td", {}, chip(r.task)),
        h("td", {}, chip(r.profile)),
        h("td", { class: "mono nowrap" }, r.model ?? "—"),
        h("td", { title: r.error ?? "" }, badge(r.status)),
        num(ms(r.latency_ms)),
        num(fmt(r.input_tokens)),
        num(fmt(r.output_tokens)),
        num(fmt(r.cache_read + r.cache_write)),
        num(usd(r.cost_usd)),
      );
    const key = (r: Run) => (f.by === "scan" ? (r.scan ?? "") : f.by === "day" ? r.started.slice(0, 10) : f.by === "phase" ? r.phase : f.by === "profile" ? r.profile : (r.model ?? "—"));
    const label = (k: string, xs: Run[]) => (f.by === "scan" ? (k ? h("a", { href: `/scans/${encodeURIComponent(k)}`, onclick: (e: Event) => e.stopPropagation() }, name(xs[0])) : "—") : f.by === "phase" ? t(k) : k);
    const body = h("tbody");
    if (f.by === "none") body.append(...rows.slice(0, 500).map(runRow));
    else {
      const groups = new Map<string, Run[]>();
      for (const r of rows) groups.set(key(r), [...(groups.get(key(r)) ?? []), r]);
      const ordered = [...groups.entries()].sort((a, b) => (f.by === "day" || f.by === "scan" ? b[1][0].started.localeCompare(a[1][0].started) : sum(b[1], (r) => r.cost_usd ?? 0) - sum(a[1], (r) => r.cost_usd ?? 0)));
      for (const [k, xs] of ordered) {
        const isOpen = open.has(k);
        const tr = h(
          "tr",
          { class: "grow", onclick: () => (isOpen ? open.delete(k) : open.add(k), draw()) },
          h("td", { colspan: "5" }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, label(k, xs))),
          h("td", {}, totals(xs)[0]),
          ...totals(xs).slice(1),
        );
        body.append(tr, ...(isOpen ? xs.map(runRow) : []));
      }
    }
    const foot = h("tfoot", {}, h("tr", {}, h("td", { colspan: "5" }, h("b", {}, t("Total"))), h("td", {}, totals(rows)[0]), ...totals(rows).slice(1)));
    const grouping = h("div", { class: "seg" }, ...["scan", "model", "phase", "profile", "day", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    wrap.replaceChildren(
      h("div", { class: "records-bar" }, grouping),
      rows.length
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, foot))
        : h("div", { class: "empty" }, runs.length ? t("No runs match.") : t("No harness runs yet.")),
    );
  };
  app.replaceChildren(h("h1", {}, t("Records")), controls, wrap);
  draw();
}

// ---- findings across scans ------------------------------------------------------

type CrossFinding = Finding & { scans: string[]; targets: string[]; assets?: string[]; first_seen: string; last_seen: string; status: string; verdict: string | null };
type CrossReq = { target: string; requirement: string; text: string; text_ja?: string; result: string; scan: string; history: { scan: string; at: string; result: string }[] };
type Cross = { scans: { id: string; target: string; at: string }[]; findings: CrossFinding[]; requirements: CrossReq[] };

async function crossFindingsPage() {
  crumbs.replaceChildren(h("b", {}, t("Findings")));
  const d = await api<Cross>("/api/findings").catch((x) => (fail(x), null));
  if (!d) return;
  const tname = (target: string) => {
    try {
      return short(JSON.parse(target));
    } catch {
      return target;
    }
  };
  const scanAt = new Map(d.scans.map((s) => [s.id, s]));
  const q = currentQuery();
  const f = { q: q.get("q") ?? "", scan: q.get("scan") ?? "", target: q.get("target") ?? "", rule: q.get("rule") ?? "", level: q.get("level") ?? "", status: q.get("status") ?? "", by: q.get("by") ?? "requirement" };
  const sync = () => {
    const u = new URLSearchParams(Object.entries(f).filter(([k, v]) => v && !(k === "by" && v === "requirement")));
    history.replaceState(null, "", `/findings${u.size ? `?${u}` : ""}`);
  };
  const select = (key: "scan" | "target" | "rule" | "level" | "status", label: string, values: [string, string][]) => {
    const el = h("select", { onchange: () => ((f[key] = (el as HTMLSelectElement).value), draw()) }, h("option", { value: "" }, `${label}: ${t("all")}`), ...values.map(([v, l]) => h("option", { value: v }, l))) as HTMLSelectElement;
    el.value = f[key];
    return el;
  };
  const uniq = (xs: string[]) => [...new Set(xs.filter(Boolean))].sort();
  const search = h("input", { type: "search", placeholder: t("Search finding, rule, requirement, file"), value: f.q, style: "min-width:240px;flex:1" }) as HTMLInputElement;
  search.addEventListener("input", () => ((f.q = search.value), draw()));
  const controls = h(
    "div",
    { class: "filters" },
    search,
    select("scan", t("Scan"), [...d.scans].reverse().map((s) => [s.id, `${tname(s.target)} · ${ago(s.at)}`])),
    select("target", t("Target"), uniq(d.scans.map((s) => s.target)).map((v) => [v, tname(v)])),
    select("rule", t("Rule"), uniq(d.findings.map((x) => x.rule)).map((v) => [v, v])),
    select("level", t("Level"), ["error", "warning", "note"].map((v) => [v, t(v)])),
    select("status", t("Status"), [["open", t("unresolved")], ["resolved", t("resolved")], ["confirmed", t("confirmed")], ["false_positive", t("false positive")]]),
  );
  const reqText = new Map(d.requirements.map((r) => [r.requirement, (lang === "ja" && r.text_ja) || r.text]));
  const wrap = h("div");
  const open = new Set<string>();
  const order: Record<string, number> = { error: 0, warning: 1, note: 2 };
  const draw = () => {
    sync();
    const needle = f.q.trim().toLowerCase();
    const rows = d.findings
      .filter(
        (x) =>
          (!f.scan || x.scans.includes(f.scan)) &&
          (!f.target || x.targets.includes(f.target)) &&
          (!f.rule || x.rule === f.rule) &&
          (!f.level || x.level === f.level) &&
          (!f.status || x.status === f.status || x.verdict === f.status) &&
          (!needle ||
            [x.id, x.rule, x.title, x.ja?.title, x.message, x.location?.artifact, ...x.requirements, ...x.threats, ...x.targets.map(tname)].some((s) => s?.toLowerCase().includes(needle))),
      )
      .sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3) || b.last_seen.localeCompare(a.last_seen));
    const cols = [t("Last seen"), t("Finding"), t("Rule"), t("Target"), t("Level"), t("Status"), [t("Scans"), "num"]] as (string | [string, string])[];
    const findingRow = (x: CrossFinding) => {
      const k = `f:${x.id}`;
      const isOpen = open.has(k);
      const tr = h(
        "tr",
        { style: "cursor:pointer", onclick: () => (isOpen ? open.delete(k) : open.add(k), draw()) },
        h("td", { class: "nowrap", title: x.last_seen }, ago(x.last_seen)),
        h("td", {}, (lang === "ja" && x.ja?.title) || x.title),
        h("td", {}, h("code", {}, x.rule)),
        h("td", {}, x.targets.map(tname).join(", ")),
        h("td", {}, badge(x.level)),
        h("td", {}, badge(x.status === "open" ? "unresolved" : "resolved"), x.verdict ? badge(x.verdict === "confirmed" ? "confirmed" : "false positive") : ""),
        num(String(x.scans.length)),
      );
      if (!isOpen) return [tr];
      const detail = h(
        "tr",
        {},
        h(
          "td",
          { colspan: String(cols.length) },
          h("div", { class: "meta" }, h("code", {}, x.id), x.requirements.length ? ` · ${x.requirements.join(", ")}` : "", x.location ? h("span", {}, " · ", h("code", {}, `${x.location.artifact}${x.location.line ? `:${x.location.line}` : ""}`)) : ""),
          h("div", { class: "msg" }, md((lang === "ja" && x.ja?.message) || x.message, "md tight")),
          h(
            "div",
            {},
            ...x.scans.map((id) => {
              const s = scanAt.get(id);
              return h("a", { href: `/scans/${encodeURIComponent(id)}?tab=findings`, title: s?.at ?? "", style: "margin-right:12px" }, `${s ? tname(s.target) : id} · ${s ? ago(s.at) : ""}`);
            }),
          ),
        ),
      );
      return [tr, detail];
    };
    const keys = (x: CrossFinding): string[] =>
      f.by === "requirement" ? x.requirements : f.by === "threat" ? x.threats : f.by === "asset" ? (x.assets ?? []) : f.by === "rule" ? [x.rule] : f.by === "technique" ? [...new Set((x.attack ?? []).map((a) => `${a.id} ${a.name}`))] : f.by === "target" ? x.targets : f.by === "scan" ? x.scans : f.by === "level" ? [x.level] : [];
    const label = (k: string): Child =>
      f.by === "requirement" ? h("span", {}, h("span", { class: "mono" }, k), " ", reqText.get(k) ?? "") : f.by === "target" ? tname(k) : f.by === "scan" ? `${tname(scanAt.get(k)?.target ?? k)} · ${scanAt.get(k) ? ago(scanAt.get(k)!.at) : ""}` : f.by === "level" ? t(k) : k;
    const body = h("tbody");
    if (f.by === "none") body.append(...rows.slice(0, 500).flatMap(findingRow));
    else {
      const groups = new Map<string, CrossFinding[]>();
      const none: CrossFinding[] = [];
      for (const x of rows) {
        const ks = keys(x);
        if (!ks.length) none.push(x);
        for (const k of ks) groups.set(k, [...(groups.get(k) ?? []), x]);
      }
      const sev = (xs: CrossFinding[]) => xs.filter((x) => x.level === "error").length * 1e6 + xs.filter((x) => x.level === "warning").length * 1e3 + xs.length;
      const sorted = [...groups.entries()].sort((a, b) => (f.by === "level" ? (order[a[0]] ?? 3) - (order[b[0]] ?? 3) : f.by === "scan" ? (scanAt.get(b[0])?.at ?? "").localeCompare(scanAt.get(a[0])?.at ?? "") : sev(b[1]) - sev(a[1]) || a[0].localeCompare(b[0])));
      if (none.length) sorted.push(["", none]);
      for (const [k, xs] of sorted) {
        const gk = `g:${k}`;
        const isOpen = open.has(gk);
        body.append(
          h(
            "tr",
            { class: "grow", onclick: () => (isOpen ? open.delete(gk) : open.add(gk), draw()) },
            h("td", { colspan: String(cols.length - 1) }, h("span", { class: "caret" }, isOpen ? "▾" : "▸"), " ", h("b", {}, k ? label(k) : t("Not linked"))),
            num(String(xs.length)),
          ),
          ...(isOpen ? xs.flatMap(findingRow) : []),
        );
      }
    }
    const foot = h("tfoot", {}, h("tr", {}, h("td", { colspan: String(cols.length - 1) }, h("b", {}, t("Total"))), num(String(rows.length))));
    const grouping = h("div", { class: "seg" }, ...["requirement", "threat", "asset", "technique", "rule", "target", "scan", "level", "none"].map((k) => h("button", { class: k === f.by ? "on" : "", onclick: () => ((f.by = k), open.clear(), draw()) }, t(k === "none" ? "No grouping" : k))));
    const reqs = d.requirements.filter(
      (r) =>
        (!f.target || r.target === f.target) &&
        (!f.scan || r.history.some((x) => x.scan === f.scan)) &&
        (!needle || [r.requirement, r.text, r.text_ja, tname(r.target)].some((s) => s?.toLowerCase().includes(needle))),
    );
    const reqCols = [t("Target"), t("Requirement"), t("Result"), t("History")];
    const reqTable = h(
      "div",
      { class: "tbl-wrap" },
      h(
        "table",
        { class: "records" },
        h("thead", {}, h("tr", {}, ...reqCols.map((c) => h("th", {}, c)))),
        h(
          "tbody",
          {},
          ...reqs.map((r) =>
            h(
              "tr",
              {},
              h("td", {}, tname(r.target)),
              h("td", {}, h("span", { class: "mono" }, r.requirement), " ", (lang === "ja" && r.text_ja) || r.text),
              h("td", {}, h("a", { href: `/scans/${encodeURIComponent(r.scan)}` }, badge(r.result))),
              h("td", {}, ...r.history.map((x) => h("a", { href: `/scans/${encodeURIComponent(x.scan)}`, title: `${x.at} · ${t(x.result)}`, style: "margin-right:4px" }, badge(x.result)))),
            ),
          ),
        ),
      ),
    );
    const modeSeg = h("div", { class: "seg" }, ...(["list", "map"] as const).map((m) => h("button", { class: m === crossMode ? "on" : "", onclick: () => ((crossMode = m), draw()) }, t(m === "list" ? "list" : "ATT&CK map"))));
    // The map: every finding under its scans' targets on the ATT&CK matrix; a cell lists them with links to their scans.
    const mapItem = (x: Finding) => {
      const c = x as CrossFinding;
      return h(
        "div",
        { class: "finding" },
        h("h4", {}, badge(c.level), (lang === "ja" && c.ja?.title) || c.title),
        h("div", { class: "meta" }, h("code", {}, c.rule), ` · ${c.targets.map(tname).join(", ")} · `, badge(c.status === "open" ? "unresolved" : "resolved")),
        h("div", {}, ...c.scans.slice(-3).map((id) => h("a", { href: `/scans/${encodeURIComponent(id)}?tab=findings`, style: "margin-right:12px" }, `${tname(scanAt.get(id)?.target ?? id)} · ${scanAt.get(id) ? ago(scanAt.get(id)!.at) : ""}`))),
      );
    };
    if (crossMode === "map")
      return wrap.replaceChildren(h("div", { class: "records-bar" }, modeSeg), rows.length ? attackMap(rows, mapItem) : h("div", { class: "empty" }, d.findings.length ? t("No findings match.") : t("No findings yet.")));
    wrap.replaceChildren(
      h("div", { class: "records-bar", style: "gap:10px" }, modeSeg, grouping),
      rows.length
        ? h("div", { class: "tbl-wrap" }, h("table", { class: "records cross" }, h("thead", {}, h("tr", {}, ...cols.map((c) => (Array.isArray(c) ? h("th", { class: c[1] }, c[0]) : h("th", {}, c))))), body, foot))
        : h("div", { class: "empty" }, d.findings.length ? t("No findings match.") : t("No findings yet.")),
      h("h2", {}, t("Requirements"), " ", hint(t("Each target's latest result per requirement, and its result in every scan."))),
      reqTable,
    );
  };
  app.replaceChildren(h("h1", {}, t("Findings"), " ", hint(t("Every scan's findings, one entry per fingerprint. Unresolved means the latest scan of its target still reports it."))), controls, wrap);
  draw();
}

// ---- harness ------------------------------------------------------------------

async function harnessPage() {
  crumbs.replaceChildren(h("b", {}, t("Harness")));
  const hs = await api<any>("/api/harness").catch((x) => (fail(x), null));
  if (!hs) return;
  const health = new Map<string, any>((hs.health ?? []).map((x: any) => [x.profile, x]));
  const log = await guardLog();
  cleanup = log.stop;
  app.replaceChildren(
    h("h1", {}, t("Harness"), " ", hint(`${hs.configured ? `Profiles from ${hs.config}` : `Detected on PATH. Override with ${hs.config}`} · language: ${hs.language ?? "en"}`)),
    h(
      "div",
      { class: "grid" },
      card(
        t("Profiles"),
        (hs.profiles ?? []).length
          ? table(
              [t("Profile"), [t("Priority"), "num"], [t("Max concurrent"), "num"], t("Health"), t("Command")],
              hs.profiles.map((p: any) => {
                const x = health.get(p.name);
                const tripped = x && x.open_until > hs.now;
                return [
                  chip(p.name),
                  num(p.priority),
                  num(p.max_concurrent),
                  h("span", { title: x?.last_error ?? "" }, badge(tripped ? "failover" : "ok"), tripped ? h("span", { class: "sub" }, ` until ${new Date(x.open_until * 1000).toLocaleTimeString()}`) : x?.fails ? h("span", { class: "sub" }, ` ${x.fails} recent failures`) : ""),
                  h("div", {}, h("code", {}, p.command), hs.warnings?.[p.name] ? h("div", { class: "sub" }, hs.warnings[p.name]) : ""),
                ];
              }),
            )
          : h("div", { class: "empty" }, t("No harness found. Install Claude Code or Codex CLI.")),
      ),
      card(
        t("Usage by profile and model"),
        (hs.usage ?? []).length
          ? table(
              [t("Profile"), t("Model"), [t("Runs"), "num"], [t("OK"), "num"], ["Failed", "num"], [t("Avg latency"), "num"], [t("In"), "num"], [t("Out"), "num"], [t("Cache read"), "num"], [t("Cost"), "num"]],
              hs.usage.map((u: any) => [chip(u.profile), h("span", { class: "mono" }, u.model ?? "—"), num(u.runs), num(u.ok), num(u.failed), num(ms(Math.round(u.avg_latency_ms ?? 0))), num(fmt(u.input_tokens)), num(fmt(u.output_tokens)), num(fmt(u.cache_read)), num(usd(u.cost_usd))]),
            )
          : h("div", { class: "empty" }, t("No runs yet.")),
      ),
      card(
        "harness.yaml",
        h("div", { class: "card-b" }, h("pre", {}, `language: ja        # en | ja: agent-written text and reports\nprofiles:\n  - name: claude\n    agent: claude\n    priority: 0\n    max_concurrent: 4\n  - name: codex\n    agent: codex\n    priority: 1\n    max_concurrent: 2\negress:             # hosts agents may reach besides their model API\n  - status.example.com:443`)),
        hint(t("Lower priority runs first. A run that fails before its first tool call fails over to the next profile; auth or quota errors trip the profile for 1m → 5m → 30m.")),
      ),
    ),
    log.el,
  );
  if (location.hash === "#logs") document.getElementById("logs")?.scrollIntoView();
}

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


// ---- Active verification: opt-in targets for one scan ----------------------------------
type ActiveTarget = { target: string; level: "read" | "probe-unauth" };
type ActiveGroup = { id: string; label: string; kind: string; targets: string[] };

/** The host of a URL or `url:` input, or a bare host. */
function hostOf(s: string): string | null {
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
function activeSection(inputs: () => string[]): { el: HTMLElement; selected: () => ActiveTarget[] } {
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
