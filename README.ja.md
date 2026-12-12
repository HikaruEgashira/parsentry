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

## 運用証跡の収集

[独立したコレクター](collector/README.md) は、Bearer 認証した観測データを非公開の R2 または S3 に保存します。収集時には合否を判定しません。別の読み取り権限で取得した `payload` をモデルの `facts.json` に保存し、`snapshot` の `pointer` に `/facts/gate_before_action` などを指定します。観測時刻 `observed_at` を更新せずに `parsentry scan --model controls --no-agent` で再評価します。

## 考え方

- 約束を性質にする
- コードも仕様にする
- 資産ごとに答えを出す
- どんな入力も、どんな基準も
- 自ら改善する
- 規模を、手元で

### プライバシーポリシーに照らした資産

![資産](docs/images/scan-assets.png)

### 破れた要件と反例

![反例](docs/images/scan-findings.png)

### 自動探索

![自動探索](docs/images/discovery.png)

### エージェントのセッション

![セッション](docs/images/scan-sessions.png)

![Parsentry social preview](docs/images/social-preview.png)
