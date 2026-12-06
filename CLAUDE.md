## Project Overview

Parsentry v4 は仕様駆動の脅威モデリングスキャナ。任意の入力 (統制・仕様書・IaC・CI・API 定義・コード) から、
エージェントが脅威モデルを TLA+ で書き、TLC が要件ごとの性質を全状態で検査し、反例を finding にする。

- `worker/` — Rust の CLI 兼ワーカー (`parsentry`)。状態機械・TLC 実行・評価・出力
- `web/` — Bun の Web UI と API。ワーカーをスキャンごとの子プロセスとして起動し NDJSON を SSE に流す
- `examples/release-pipeline` — 動作確認用の入力。hotfix 経路が検査を飛ばす設計上のリスクを持つ
- `tests/fixtures` — e2e 用のエージェント代役と、その例に対する脅威モデル

### Architecture

`parsentry scan <inputs…>` が唯一の入口。`worker/src/scan.rs` の `Scan::step` が作業ディレクトリの状態から、
決定的なフェーズ (ingest / check / report) を進め、エージェントが必要なフェーズで止まってプロンプトを返す。

```
ingest      : 入力を分類し corpus.json。key = artifact の id と sha256
model       : model.key ≠ corpus key、または threat-model.json が不正 → model プロンプト (検証エラーを添付)
              入力が変わったら旧 model と findings を previous/ に退避し、それを起点に更新させる
check       : spec key (spec ファイルと specs 定義のハッシュ) が check.json と違えば TLC を全モデルで実行
fix         : TLC が Error のモデルがあれば修正プロンプト。最大 3 回 (check.json の fix_attempts)
conformance : locations を持つ脅威ごとに prompt.md / result.json。key = 脅威定義 + 対象 artifact の sha256
report      : findings.json / findings.sarif.json / evaluation.json / evaluation-log.yaml / report.md
```

finding の規則と要件評価は `worker/src/findings.rs`。期待 pass のモデルの違反 = 設計リスク、
期待 violation の健全性モデルが合格 = 性質が空虚、対応付けの欠落 = 証拠不足。

### Security invariants

- TLC jar は固定版 (`tlc::TLA2TOOLS_SHA256`) を検証してから使う
- 脅威モデル内のパスは `model::safe_rel` で作業ディレクトリ外を拒否する
- Web API: 非 loopback では token 必須、token なしでは Host を loopback に限定 (DNS rebinding)、
  状態を変える要求は `x-parsentry: 1` ヘッダ必須 (CSRF)、ローカルパスは `PARSENTRY_INPUT_ROOTS` 配下のみ、
  エージェントのコマンドはサーバ設定のみ (要求からは受け取らない)、配信するファイルは許可リスト
- SARIF の CWE は常に配列 (エージェントではなくワーカーが SARIF を組み立てる)

## After Code Changes

```bash
cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
cd web && bun test        # target/debug/parsentry を使う
```

e2e は Java と tla2tools.jar (`parsentry setup`) が要る。CI では欠けていれば失敗する。
