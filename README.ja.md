<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./logo-dark.svg">
  <img width="200" src="./logo.svg" alt="Parsentry">
</picture>

# Parsentry

**Recursively Self-improving Security for "Governance at Scale"**

[English](README.md) · [サイト](https://hikaruegashira.github.io/parsentry/) · [デモ](https://hikaruegashira.github.io/parsentry/demo/)

</div>

![Parsentry](docs/images/scan-overview.png)

## はじめる

コーディングエージェントを開き、次の一行を貼り付けます。

```text
https://github.com/HikaruEgashira/parsentry/blob/main/skills/setup-parsentry/SKILL.md を読み、parsentry をこの端末に導入して常時起動し、自動探索で見つかったスキャン候補を報告してください。
```

[導入手順](skills/setup-parsentry/SKILL.md) · [ガイド](docs/guide.md) · [スキャンの手順](SKILL.md) · [リリース](https://github.com/HikaruEgashira/parsentry/releases) · AGPL-3.0

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/concept-dark.svg">
  <img src="docs/images/concept.svg" alt="How parsentry relates promises, the system and its findings">
</picture>

セキュリティの評価が問うのは、形を変えた同じ問いです。システムは約束どおりに動いているか。約束は統制、プライバシーポリシー、設計書に書かれ、システムはコード、インフラ、パイプラインに書かれています。Parsentry はこの二つの距離を埋めます。

## 考え方

- **約束を性質にする。** SOC 2 の基準、プライバシーポリシーの一文、設計上の不変条件。どの要件も、システムの形式モデル上の性質になります。モデル検査器は、到達しうるすべての状態でそれが成り立つことを示すか、破れる手順をそのまま返します。リスクは意見ではなく、再現できる手順になります。
- **コードも仕様にする。** 文書が述べる動作ではなく、コードが実際に行う動作をモデル化します。両者の食い違いがそのまま指摘になります。
- **資産ごとに答えを出す。** サービス、エンドポイント、データベースのテーブルを列挙し、個人情報を扱うものは、適用される規則ごとに、根拠の行とともに適合・不適合を判定します。
- **どんな入力も、どんな基準も。** リポジトリ、Office 文書、PDF、IaC、API 定義、カタログを一緒に渡せます。評価の基準も入力です。SOC 2、ISO/IEC 42001、FedRAMP、SLSA、NIST SP 800-207 などに加え、独自の基準も使えます。
- **自ら改善する。** 人が指摘を確認または却下すると、その判断が以後のスキャンに反映されます。前回のモデルが次のモデルの起点になり、性質が空虚に成り立っていないことも自ら確かめます。
- **規模を、手元で。** 自動探索が手元のリポジトリと所属する組織からスキャン候補を下書きします。スキャンは普段使っているエージェントのハーネスで並列に動き、ツール呼び出し、トークン、費用まで記録されます。ハーネスが送る以上のものは端末の外に出ません。

| プライバシーポリシーに照らした資産 | 破れた要件と反例 |
|---|---|
| ![資産](docs/images/scan-assets.png) | ![反例](docs/images/scan-findings.png) |

| 自動探索 | エージェントのセッション |
|---|---|
| ![自動探索](docs/images/discovery.png) | ![セッション](docs/images/scan-sessions.png) |

![Parsentry social preview](docs/images/social-preview.png)
