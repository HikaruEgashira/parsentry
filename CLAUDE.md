## Project Overview

Parsentry v4 は仕様駆動の脅威モデリングスキャナ。任意の入力 (統制・仕様書・IaC・CI・API 定義・コード) から、
エージェントが脅威モデルを TLA+ で書き、TLC が要件ごとの性質を全状態で検査し、反例を finding にする。

手元で動き、手元のハーネス (Claude Code / Codex CLI) を使う (ledger と同じ local-first)。

- `worker/` — Rust の CLI 兼ワーカー (`parsentry`)。状態機械・TLC 実行・評価・出力・ハーネス pool
- `web/` — Bun の手元の画面 (loopback 専用)。worker の SQLite を読み、スキャンは worker を detached で起動する
- `SKILL.md` — エージェントの操作手順 (skill モードではエージェント自身がハーネス)
- `examples/release-pipeline` — 動作確認用の入力。hotfix 経路が検査を飛ばす設計上のリスクを持つ
- `tests/fixtures` — e2e 用のエージェント代役と、その例に対する脅威モデル

### Architecture

`parsentry scan <inputs…>` が唯一の入口。`worker/src/scan.rs` の `Scan::step` が作業ディレクトリの状態から、
決定的なフェーズ (ingest / check / report) を進め、エージェントが必要なフェーズで止まってプロンプトを返す。

```
ingest      : 入力を分類し corpus.json。key = artifact の id と sha256
model       : model.key ≠ corpus key、または threat-model.json が不正 → model プロンプト (検証エラーを添付)
              入力が変わったら旧 model と findings を previous/ に退避し、それを起点に更新させる
              --model <dir> のときは手書きのモデルを固定の入力にする (key = dir 内の全ファイルのハッシュ)。
              validate だけ行い、inventory / model / fix / translate を飛ばす
verify      : traceability の checks (script / tftest / run / external / snapshot) を LLM なしで実行し verify.json。
              手書きのモデル (--model) からだけ受ける。Failed は impl/check-failed (error)。external と証拠不足の snapshot は Needs Review、トークン不足でスキップした run は Not Run。起動ごとに 1 回
check       : spec key (spec ファイルと specs 定義のハッシュ) が check.json と違えば TLC を全モデルで実行
fix         : TLC が Error のモデルがあれば修正プロンプト。最大 3 回 (check.json の fix_attempts)
conformance : locations を持つ脅威ごとに prompt.md / result.json。key = 脅威定義 + 対象 artifact の sha256
--no-agent  : エージェントのフェーズ (inventory / model / fix / conformance / translate) を飛ばし、TLC と
              決定的な検査だけで判定する (CI)。モデルが無ければ exit 2。LLM の結果はキャッシュも使わない
report      : findings.json / findings.sarif.json / evaluation.json / evaluation-log.yaml / report.md
```

状態: `$PARSENTRY_HOME/parsentry.db` (`worker/src/store.rs`) が唯一の正本。web はここを読むだけで、
イベントは `events::Events::emit` の 1 箇所から activity に書く。
SSE は activity を seq で tail し、`id:` と Last-Event-ID で再開する。

ハーネス (`worker/src/harness.rs`):
- profile は `harness.yaml` か PATH の claude / codex。優先度順、profile ごとの同時実行数
- failover は最初のツール呼び出しより前の失敗だけ (以後はファイルを書いた可能性があるため報告)
- circuit breaker: 3 回連続失敗か認証・上限の失敗で 1m → 5m → 30m (profile_health)
- run ごとに model / tokens / cost / latency / status を runs に、stream (Claude stream-json, Codex
  exec --json) を text / thinking / tool_use / tool_result / result の activity に、生の stream を
  `<workdir>/runs/*.jsonl` に残す

自動探索 (`worker/src/discover.rs`, `scope.rs`, `net.rs`): スコープは `$PARSENTRY_HOME/scopes.yaml` が正本
(web は表示のみ)。探索は passive (手元の fs、gh 経由のメタデータ、URL ごとに条件付き GET 1 回) で候補を drafts に、
スキャンは人が候補から開始する (active)。scope の id は定義のハッシュなので、変更は「未探索」になり `discover --due`
が拾う。探索結果はオントロジー (`worker/src/ontology.rs`: entities / relations。same-as・連結成分・タグのグループは読むたびに導出) としても持ち、drafts を写し、エージェントは `parsentry discover add | link | tag` で足す。候補ごとの指紋 (HEAD+index / pushed_at・ETag / ETag・Last-Modified) を discover-cache.json に持ち、変化分だけ再採点する。

システムモデルと意図 (`worker/src/system.rs`): 要求工学 (Zave–Jackson: W ∧ S ⊢ R) と Leveson の intent specification
に基づく。要件は `intent` (origin = documented | framework | inferred, rationale, refines)、implementation の spec は
`system` (machine / environment の action、controls、assumptions) を持つ。check で TLC が通った expect pass の config に対し、
追跡済みの性質を 1 つずつ単独の config で、変異なし (baseline) と control・assumption を 1 つずつ TRUE に置き換えた変異で TLC にかける (check.json の mutations。TLC は最初の違反で止まるため性質ごとに分ける)。どの変異でも破れない
追跡済み性質 = intent/property-independent-of-controls、外しても宣言した要件の性質が破れない統制 = intent/control-not-needed。

finding の規則と要件評価は `worker/src/findings.rs`。期待 pass のモデルの違反 = 設計リスク、
期待 violation の健全性モデルが合格 = 性質が空虚、対応付けの欠落 = 証拠不足。

### Security invariants

- TLC jar は固定版 (`tlc::TLA2TOOLS_SHA256`) を検証してから使う
- エージェントの実行は必ず sandbox-runtime (`srt`) の中 (`worker/src/sandbox.rs`)。無効化オプションは作らない。srt が無い・動かないならエージェントを起動する前に失敗する。
  ネットワークは run ごとのログ付きプロキシ (許可リスト = モデル API + `url:` 入力 + harness.yaml の `egress:`) だけ、判定と拒否は `guard` activity に残す
- ハニートークン (`worker/src/honeytoken.rs`) はスキャン実行ごとに作り直し、値は store の `honeytokens` だけに置く
  (API・プロンプト・レポート・activity に出さない)。読まれたら run の process group を即 kill し、再試行しない
- 脅威モデル内のパスは `model::safe_rel` で作業ディレクトリ外を拒否する
- Web: loopback 以外での listen を拒否、Host を loopback に限定 (DNS rebinding)、状態を変える要求は
  `x-parsentry: 1` ヘッダ必須 (CSRF)、`-` で始まる入力を拒否、ハーネスのコマンドは要求から受け取らない、
  配信するファイルは許可リスト
- `url:` 入力と url/host スコープは指定 URL への GET 1 回だけ (`net::fetch`、http(s) のみ、リダイレクト 3 回・5MB・20s)
- SARIF の CWE は常に配列 (エージェントではなくワーカーが SARIF を組み立てる)
- 入力の ControlCatalog と出力の EvaluationLog は同梱の Gemara v1.6.0 CUE (`worker/schemas`) で `cue vet` する。
  --no-agent では cue が無ければ失敗にする

## After Code Changes

```bash
cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
cd web && bun run test    # target/debug/parsentry を使う (timeout 60s。素の bun test は 5s で切れる)
```

e2e は Java と tla2tools.jar (`parsentry setup`) が要る。CI では欠けていれば失敗する。

## Demo

`docs/demo` は同梱の例を実際にスキャンした結果の読み取り専用スナップショット (Pages の /demo)。
`PARSENTRY_HOME=<demo home> bun web/scripts/build-demo.ts docs/demo` で作り直す (端末の home パスは `~` に置換)。
画面は `web/scripts/build.ts` の事前ビルド (`web/dist`) を手元のサーバーと demo で共有する。画面を変えたら
`cd web && bun scripts/build-demo.ts --screen-only ../docs/demo` で demo の画面だけ差し替える (scan 不要。web のテストがずれを落とす)。

手元の常駐: launchd がポートを持ち、接続時に `parsentry web-gate` (`worker/src/gate.rs`) が画面を
`$PARSENTRY_HOME/web.sock` で起動して中継し、2 分無通信で両方終了する (アイドル時はプロセス 0)。

## Quality gate (Treewitness)

検査は手元で行う。PR ごとに、commit 後に `scripts/quality.sh` を実行し、更新された `.github/local-runs/quality` を
同じ PR に commit する（記録の無い commit が main に入ると Treewitness が落ちる）。GitHub API は最小に使う (polling しない、自動探索は `--max-api-calls` とキャッシュで抑える)。
