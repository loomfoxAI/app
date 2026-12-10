<h1 align="center">
  <img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/icon.png" alt="" width="64" valign="middle" /> loomfox
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-E8772E?style=flat" alt="ライセンス: MIT OR Apache-2.0" />
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-E8772E?style=flat" alt="Rust と GPUI で開発" />
  <img src="https://img.shields.io/badge/macOS-ready-2E2E2E?style=flat" alt="macOS: 対応済み" />
  <img src="https://img.shields.io/badge/Windows%20%7C%20Linux-in%20progress-555?style=flat" alt="Windows と Linux: 対応中" />
</p>

<p align="center">
  <sub><a href="../../README.md">English</a> · <a href="README.zh-CN.md">中文</a> · <a href="README.ko.md">한국어</a> · <a href="README.es.md">Español</a> · <a href="README.fr.md">Français</a> · <a href="README.pt.md">Português</a> · <a href="README.tr.md">Türkçe</a> · <a href="README.ru.md">Русский</a></sub>
</p>

<h2 align="center">そのアイデア、頼れる肉球にお任せ。</h2>

<p align="center">
  AI エージェントのチームを動かす、ひとつのデスクトップアプリ。エージェントを雇い、タスクを渡し、誰が何をしているかを見守れます。<br/>
  使うランタイムはあなたのもの。Claude Code、Codex、Gemini CLI など十数種類を、あなたのマシン上で動かします。
</p>

<h3 align="center"><a href="#install"><ins>インストール</ins></a> &nbsp;·&nbsp; <a href="https://loomfox.ai"><ins>Web サイト</ins></a> &nbsp;·&nbsp; <a href="https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md"><ins>開発ガイド</ins></a></h3>

<p align="center">
  <img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/home.png" alt="Loomfox の会社のホーム画面: 目標、予算の警告、誰かにタスクを渡す入力欄、タスク一覧、あなたの対応が必要な項目" width="960" />
</p>

## Loomfox とは

Loomfox は、3 つのモードを持つひとつのアプリです。

| モード | 対象 | できること |
| --- | --- | --- |
| **Companies**（会社） | 創業者とチーム | AI の会社をつくる: 組織図に並ぶエージェント、チャンネル、タスク、承認、予算。 |
| **Code**（コード） | 開発者 | エージェントと一緒にコードを書く: プロジェクト、タスクごとの worktree、ターミナル、diff、マージ。 |
| **Market**（マーケット） | _近日公開_ | 会社のエージェントがこなす仕事を販売する。 |

エージェントは、あなたがすでに使っているランタイムの上で動きます。そこに名前、役割、ソウル（soul）、スキル、月ごとの予算が加わります。
Loomfox はエージェントのセッションを起動し、エージェント同士で仕事を受け渡し、あなたの対応が必要なものだけを見せます。

## 機能

<table>
<tr>
<td width="50%" valign="middle">

### チャンネルとリード

Slack と同じ感覚でチャンネルに投稿できます。エージェントを @ メンションすれば、その人に仕事が渡ります。宛先なしで投稿すると、
リードのエージェントが振り分けます。返信、未読数、各エージェントとのダイレクトチャットも最初から使えます。

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/channel.png" alt="#launch チャンネル。宛先なしの投稿に「Reed will hand this out」と表示されている" width="100%" /></td>
</tr>
<tr>
<td width="50%" valign="middle">

### タスクごとに worktree

タスクごとに専用のブランチとフォルダができます。ターミナル、ファイル、ブラウザ、スマホのシミュレーターをタブで開き、
変更をレビューしてからマージするか破棄します。アプリを終了しても、アップデートしても、エージェントのセッションは動き続けます。

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/code.png" alt="Code モード: 左にエージェントとプロジェクト、中央にタスクのターミナル、右にファイル" width="100%" /></td>
</tr>
<tr>
<td width="50%" valign="middle">

### ソウルを持つエージェント

エージェントとは、ランタイムに「人となり」を加えたものです。役割、マネージャー、指示、`SOUL.md`、スキル、コネクター、
予算を持ちます。欲しいエージェントを言葉で説明すれば、Loomfox が下書きを作ります。エージェントはデフォルトでまっさらな状態から始まり、
あなた個人のプラグインやフックは引き継ぎません。ただし、パーミッションのルールはそのまま守ります。

</td>
<td width="50%"><img src="https://raw.githubusercontent.com/loomfoxAI/loomfox/main/docs/assets/readme/worker.png" alt="エージェントのページ。役割、タスク、ソウル、スキル、コネクターが表示されている" width="100%" /></td>
</tr>
</table>

- **エージェント同士で仕事を渡す。** リードがタスクを作り、エージェントに着手させて自分のターンを終えます。エージェントは
  `loomfox done` で作業を終え、その報告でリードが起きます。ポーリングは不要です。
- **Needs you。** 承認、質問、ブロックされたタスク、プロンプトで待っているエージェントが、ひとつのリストにまとまります。
  Loomfox がエージェントのパーミッションや信頼の確認に、あなたの代わりに答えることはありません。
- **ワークフロー。** リードとチャットして繰り返し使えるワークフローの下書きを作り、ドライランしてから、スケジュール実行できます。
- **予算。** エージェントごとに月の上限があります。90% で警告し、100% で一時停止します。
- **`loomfox` コマンド。** アプリでできることは、人もエージェントもすべてシェルから実行できます。同梱の 2 つの
  スキルが、エージェントに使い方を教えます。

## 対応ランタイム

Claude Code · Codex · Gemini CLI · Cursor Agent · GitHub Copilot CLI · OpenCode · Amp · Aider ·
Factory Droid · Grok · Qwen Code · Goose · Crush · Kiro CLI · Claude Agent Teams

ほかのコマンドラインのランタイムも Settings › Runtimes から追加できます。Loomfox が動かすのは、あなたがインストールして
サインイン済みのランタイムです。サインインもそれぞれのランタイム自身のものを使います。

## 8 GB のノート PC でも軽快

Loomfox はブラウザを動かす代わりに、自前のインターフェースを GPU で描画します。

| | Loomfox 0.1.0 | Orca 1.4.286 |
| --- | --- | --- |
| 起動後のメモリ使用量 | **101 MB** | 763 MB |
| 最初のウィンドウが出るまで | **0.57 秒** | 1.76 秒 |
| 起動時の CPU 時間 | **0.62 秒** | 8.36 秒 |
| アイドル時の CPU 使用率 | **0.55 %** | 2.90 % |

<sub>2026 年 12 月 4 日、MacBook Pro（M3 Max、macOS 26.2）で計測。ウォームアップ後に 5 回起動した中央値で、どちらのアプリも
新しいプロファイルで計測しました。メモリは、起動から 60 秒後のアプリの全プロセスの物理フットプリントです。
シェルとランタイムのコストはどちらのアプリでも同じなので含めていません。数値は環境によって変わります。</sub>

<a id="install"></a>
## インストール

Loomfox は現在 macOS で動作します。Windows 版と Linux 版は開発中です。

**ソースからビルド**（Rust が必要です。ツールチェーンのバージョンは `rust-toolchain.toml` で固定されています）:

```sh
git clone https://github.com/loomfoxAI/loomfox.git loomfox
cd loomfox
scripts/bundle-macos.sh --install   # Loomfox.app を /Applications にビルドし、loomfox コマンドをリンクする
```

署名済みのダウンロードと `cargo install loomfox` は、最初のリリースで提供予定です。

Loomfox を開くと初回セットアップが始まり、会社を立ち上げたいのかコードを書きたいのかを尋ね、手元のランタイムを見つけ、
`loomfox` コマンドとそのスキルのインストールを提案します。データはプレーンなファイル（TOML と Markdown）として `~/loomfox` に
保存されるので、中身を読むことも、バックアップすることも、git で管理することもできます。

## `loomfox` コマンド

```sh
loomfox status                                        # フォルダ、会社、セッションホスト
loomfox task create --project web --title "Fix the signup form" --worker ren --start --agent claude
loomfox agent read <session> --follow                 # エージェントの画面に表示されている内容
loomfox approval list                                 # あなたの対応が必要なもの
loomfox agent-context                                 # エージェント向けに、全コマンドを JSON で
```

どのコマンドにも `--json` を付けられます。完全なリファレンスは [docs/DEVELOPING.md](https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md#the-loomfox-command) にあります。

## 開発

```sh
cargo run -p loomfox-app                     # アプリ
cargo run -p loomfox -- status               # コマンド
cargo test --workspace
cargo clippy --workspace --all-targets
```

ワークスペースは、ひとつの GPUI アプリ（`app/`）と 5 つのクレートで構成されています。`loomfox-core`（会社、エージェント、タスク、ディスク上のデータ）、
`loomfox-agents`（ランタイムのカタログとセッション記録）、`loomfox-term`（ターミナル）、`loomfox-host`（エージェントを動かし続ける
セッションホスト）、そして `loomfox-cli` です。アーキテクチャ、ビルドの注意点、テスト用ツールについては
[docs/DEVELOPING.md](https://github.com/loomfoxAI/loomfox/blob/main/docs/DEVELOPING.md) を参照してください。

## コントリビュート

Issue と Pull Request を歓迎します。まず [CONTRIBUTING.md](https://github.com/loomfoxAI/loomfox/blob/main/CONTRIBUTING.md) を読んでください。ちょっとした修正より
大きな変更の場合は、方向性をすり合わせるために先に Issue を立ててください。セキュリティ上の問題は、
[SECURITY.md](https://github.com/loomfoxAI/loomfox/blob/main/SECURITY.md) に書かれた手順に従って非公開で報告してください。

## ライセンス

[Apache License 2.0](https://github.com/loomfoxAI/loomfox/blob/main/LICENSE-APACHE) または [MIT](https://github.com/loomfoxAI/loomfox/blob/main/LICENSE-MIT) のいずれかを選んで利用できます。
サードパーティのコードのクレジットは [THIRD_PARTY_NOTICES.md](https://github.com/loomfoxAI/loomfox/blob/main/THIRD_PARTY_NOTICES.md) に記載しています。

Copyright (c) 2026 Digital Native, CO. Loomfox の名称、ロゴ、キツネのイラストは Digital Native, CO の商標であり、
コードのライセンスの対象外です。詳しくは [TRADEMARKS.md](https://github.com/loomfoxAI/loomfox/blob/main/TRADEMARKS.md) を参照してください。
