<div align="center">

  <img width="250" src="./logo.png" alt="Parsentry Logo">

**仕様駆動の脅威モデリングスキャナ**

</div>

[English](README.md)

統制、仕様書、設計書、IaC、CI、API 定義、ソースコードなど、システムを記述するものを何でも渡すと、AI エージェントが脅威モデルを **TLA+ の仕様** として書き、TLC が **すべての要件を全状態でモデル検査** する。設計が満たせない要件は **反例** 付きの finding になる。

## 目的

コードスキャナは作られたものの欠陥を、統制文書は成り立つべき条件を扱う。その間にある設計に、最も高くつくリスクがある。検査を飛ばす hotfix の経路、証跡を残さずドリフトを上書きする是正、守りが 1 つ欠けると資格情報が漏れる信頼ポリシー。Parsentry は設計を実行可能にし、これらをレビューの指摘ではなく再現できる反例として示す。

```
入力 ──▶ ingest ──▶ model ─────────▶ check ──────────▶ conformance ────▶ report
(任意)   分類       要件・脅威・      TLC が全状態を     実装が仕様の前提   SARIF · Gemara
                    TLA+・対応付け    探索し違反を       とする守りを       EvaluationLog ·
                    をエージェント    設計リスクとする   備えるか確認       Markdown
                    が記述
```

## 流れ

1. **ingest**: 入力を分類し、内容ハッシュ付きの corpus にする。docx / pptx / xlsx は本文を抽出し、PDF は `pdftotext` があれば抽出する。
2. **model**: エージェントが要件、資産、主体、信頼境界、脅威 (STRIDE)、TLA+ モジュール、TLC 設定、要件から性質への対応付けを書く。構造の誤りはエラー一覧を添えて差し戻す。
3. **check**: 合格を期待するモデル (実装の値) と、違反を期待する健全性モデル (守りを外したもの、到達可能性) を TLC で検査する。構文などの誤りはエージェントに最大 3 回修正させる。
4. **conformance**: 実装の場所が分かる脅威ごとに、仕様が前提とする守りを実装が備えるかをエージェントが並列に確認する。
5. **report**: 要件ごとに Passed / Failed / Needs Review / Not Run を判定し、SARIF、Gemara 形式の EvaluationLog、Markdown を出力する。入力が変わると前回の finding と比べて新規・解消を示す。

## 使い方

```bash
parsentry setup    # 固定版の tla2tools.jar を取得し SHA-256 を検証する (Java 11 以降)
parsentry scan --harness plan/controls.md ./landing-zone
```

手元で動き、手元のハーネス (Claude Code / Codex CLI) を使う。API キーは持たない。

- `--harness` を付けると、ハーネスの profile (PATH 上の claude / codex、または `$PARSENTRY_HOME/harness.yaml`) を優先度順に使い、最後まで進める。最初のツール呼び出しより前に失敗した実行だけを次の profile に回し、認証や上限の失敗はその profile を 1 分 → 5 分 → 30 分止める。実行ごとにモデル、トークン、費用、所要時間、transcript を記録する。
- 付けないと、次のフェーズのプロンプトを出力して終了する。エージェントが [SKILL.md](SKILL.md) の手順で操作し、`PARSENTRY_SCAN_COMPLETE` まで `parsentry scan` を再実行する。

状態は `$PARSENTRY_HOME` の SQLite 1 つ (scans / tasks / runs / activity / profile health) と、スキャンごとの作業ディレクトリに置く。

Web UI (`web/`, Bun) はこの状態を表示する手元の画面で、loopback だけで開く。ダッシュボード、スキャン (要件・finding・反例・エージェントのセッション・脅威モデル・仕様)、実行記録、ハーネスの健全性と使用量を見られる。
