# artifact-cli

[English](README.md) | 日本語

[![CI](https://github.com/taiga-tech/artifact-cli/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/taiga-tech/artifact-cli/actions/workflows/ci.yml)
[![GitHub release](https://img.shields.io/github/v/release/taiga-tech/artifact-cli)](https://github.com/taiga-tech/artifact-cli/releases/latest)
[![crates.io](https://img.shields.io/crates/v/artifact-cli)](https://crates.io/crates/artifact-cli)
[![npm](https://img.shields.io/npm/v/@taiga-tech/artifact-cli)](https://www.npmjs.com/package/@taiga-tech/artifact-cli)
[![License: MIT](https://img.shields.io/github/license/taiga-tech/artifact-cli)](LICENSE)

Claude Codeが保存したログイン情報を使い、ターミナルからClaude Artifactsを取得・編集・公開するCLIです。人もCodexやClaude Codeなどのエージェントも、同じ `artifact` コマンドで操作できます。

> [!WARNING]
> このツールは非公式です。Anthropicとは無関係で、サポートや動作の保証はありません。Claude Codeがローカルに保存した認証情報を読み取り、公式に文書化されていない非公開APIを呼び出します。APIが変わると、予告なく動かなくなる場合があります。自分のアカウントにのみ使い、サービスの利用規約を確認したうえで、自己責任で利用してください。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/architecture-dark.svg">
  <img alt="利用者またはAIエージェントがartifactを実行する。artifactはローカルのプロジェクトと同期し、Claude Codeの認証情報を読み取り専用で参照し、api.anthropic.comへはOAuthトークン、ファイル配信ホストへはファイル取得用のトークンだけを付けて通信する。" src="docs/images/architecture-light.svg" width="100%">
</picture>

## デモ

[`examples/hello/`](examples/hello/) は2ファイルの静的ページです。`artifact create ./examples/hello --title "Hello"` を実行すると、`https://claude.ai/artifact/<UUID>` の新しいArtifactとして公開されます。下の画像は、このページをローカルのChromiumで表示したものです。

<img alt="examples/hello のページ。薄い緑の背景に白いカードがあり、見出しと2つの段落が表示されている。" src="docs/images/example-hello.png" width="720">

## 向いている用途

ArtifactをローカルのフォルダやGitリポジトリで管理し、手元のエディタやエージェントで編集して公開したい場合に使います。作成元（Claude Code、チャット、Cowork、Design）を問わず、アカウントから見える全てのArtifactを扱えます。公開の前にバージョンが照合されるため、他の人の更新を上書きする前に処理が止まります。

次の用途には向きません。

- ログイン処理: CLIはログインしません。先に `claude auth login` でログインしてください。
- サーバー側の処理: 公開できるのは静的ファイルだけです。
- ビルド前のソースの復元: `pull` で取得できるのは配信中のファイルです。ReactやAstroのプロジェクトは復元できません。
- 組織外で書かれた内容を含む共有Artifact: サービスがClaude Code以外に内容を返しません。

## 機能

| 分野               | コマンド                                                            | できること                                                   |
| ------------------ | ------------------------------------------------------------------- | ------------------------------------------------------------ |
| フォルダとの同期   | `pull`、`push`、`status`、`diff`、`watch`、`init`                   | ローカルの変更を公開する。他の更新と競合すると止まる         |
| 新規作成           | `create`、`create --type`、`types`                                  | HTML、ビルド済みの静的ファイル、スライドなどの型から作成する |
| ファイル単位の編集 | `file list`、`file get`、`file replace`、`file patch`               | ローカルにコピーを置かずに変更する                           |
| バージョン         | `history`、`rollback`                                               | 過去のファイルを、同じURLの新しいバージョンとして戻す        |
| 管理               | `list`、`info`、`rename`、`pin`、`unpin`、`share`、`open`、`delete` | 共有設定の変更と削除には `--yes` が必要                      |
| ページのデータ     | `db`、`assets`、`comments`、`profiles`、`contract`                  | ページが使うDB、アップロード済みファイル、コメントを扱う     |

全てのオプションは `artifact <command> --help` または [docs/commands.md](docs/commands.md) で確認できます。

## インストール

対応環境は、macOS（Apple siliconとIntel）、Linux（x64とarm64）、Windows（x64）です。

シェル用インストーラ（macOS・Linux）:

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/taiga-tech/artifact-cli/releases/latest/download/artifact-cli-installer.sh | sh
```

Homebrew（macOS・Linux）:

```bash
brew tap taiga-tech/tap
brew install taiga-tech/tap/artifact-cli
```

npm:

```bash
npm install -g @taiga-tech/artifact-cli
```

pnpm:

```bash
pnpm add -g @taiga-tech/artifact-cli
```

mise:

```bash
mise use -g github:taiga-tech/artifact-cli
```

cargo-binstall（GitHub Releasesのビルド済みアーカイブを取得します）:

```bash
cargo binstall artifact-cli
```

Cargo（ソースからビルドします。Rust 1.100以降が必要です）:

```bash
cargo install --locked artifact-cli
```

PowerShell用インストーラ（Windows）:

```powershell
Invoke-WebRequest -Uri https://github.com/taiga-tech/artifact-cli/releases/latest/download/artifact-cli-installer.ps1 -OutFile artifact-cli-installer.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\artifact-cli-installer.ps1
```

新しいターミナルを開き、インストールを確認します。

```console
$ artifact --version
artifact 0.1.1
```

npmパッケージにはNode.js 14.18以降が必要です。手動でインストールするためのアーカイブは [GitHub Releases](https://github.com/taiga-tech/artifact-cli/releases) にあります。

v0.1.0より後のリリースをシェルまたはPowerShellのインストーラで導入した場合は、`artifact update` で最新のリリースに更新できます（v0.1.0には含まれません）。Homebrew、npm、pnpm、mise、Cargoで導入した場合は、それぞれの更新コマンドを使います。アンインストールの手順は [更新とアンインストール](docs/commands.md#更新とアンインストール) にあります。

## クイックスタート

前提条件: 同じマシンに [Claude Code](https://code.claude.com/docs/en/overview) がインストールされていること。

1. Claude Codeでログインし、`artifact` がそのログイン情報を使えるか確認します。

   ```bash
   claude auth login
   artifact doctor --online
   ```

2. ページを作り、`--dry-run` で確認します。`--dry-run` ではファイルが確認されるだけで、何も送信されません。

   ```console
   $ mkdir hello
   $ printf '<!doctype html>\n<title>Hello</title>\n<h1>Hello from artifact-cli</h1>\n' > hello/index.html
   $ artifact create ./hello --title "Hello" --dry-run
   {
     "artifact_id": null,
     "base_version": null,
     "dry_run": true,
     "encoded_bytes": 188,
     "files": 1,
     "ok": true,
     "operation": "create",
     "paths": [
       "index.html"
     ],
     "raw_bytes": 70,
     "remote_written": false,
     "route": "direct",
     "sha256": {
       "index.html": "9816a1584b9d80d35dace9111594d0e7037d9c14e83ca63690670bce979a3948"
     }
   }
   ```

3. Artifactを作成します。作成後、共有設定は所有者のみに変更されます。

   ```bash
   artifact create ./hello --title "Hello"
   ```

4. `hello/index.html` を編集し、差分を確認してから公開します。

   ```bash
   cd hello
   artifact diff
   artifact push
   artifact open
   ```

## 使い方

### 既存のArtifactを編集する

`artifact list` で確認したID、またはブラウザのアドレスバーのURLを指定します。

```bash
artifact list
artifact pull 'https://claude.ai/artifact/<ID>' --output ./dashboard
cd dashboard
# ファイルを編集する
artifact diff
artifact push
```

`pull` の保存先は新しいディレクトリです。`push` はArtifactのファイル一式を置き換えるため、ローカルで削除したファイルは次のバージョンから外れます。`pull` の後に他の人が公開していた場合、`push` は止まります。新しいディレクトリへ `pull` し直し、変更を適用し直してください。

### ビルド先のディレクトリを公開する

`artifact` はビルドを実行しません。先にビルドし、出力先のディレクトリを一度だけ関連付けます。最初の `push` では、`info` で確認した現在のバージョンを指定します。

```bash
pnpm run build
artifact init 'https://claude.ai/artifact/<ID>' --source ./dist
artifact info
artifact push --base-version '<infoで確認したバージョン>'
```

2回目以降は `artifact push` だけで公開できます。`artifact watch` を使うと、ファイルを変更するたびに自動で公開されます。

### 公開できるファイル

- 単一の `.html` ファイル、または直下に `index.html` があるディレクトリ。
- HTML、CSS、JavaScript、TypeScript の型定義（`.d.ts`）、JSON、テキスト、Markdown、CSV、XML、SVG、画像、フォント、WebAssembly、音声、動画、PDF。
- ドットで始まるファイル、`node_modules`、`target` は対象外になります。シンボリックリンクと上記以外の種類のファイルは拒否されます。

容量の上限は [docs/protocol.md](docs/protocol.md) に記載しています。

## 設定

`artifact` はClaude Codeが保存したトークンを読み取ります。トークンの複製、表示、更新はしません。トークンの期限が切れたら、`claude auth login` でログインし直してください。

| 実行環境   | CLIが読む場所                                                                |
| ---------- | ---------------------------------------------------------------------------- |
| macOS      | Keychain項目 `Claude Code-credentials`、または `~/.claude/.credentials.json` |
| Linux・WSL | `~/.claude/.credentials.json`                                                |
| Windows    | `%USERPROFILE%\.claude\.credentials.json`                                    |

別のClaude Codeの設定ディレクトリを使う場合は、`CLAUDE_CONFIG_DIR` を設定するか `--claude-config-dir` を指定します。`~/.config/artifact-cli/logs/` へのログの記録は、`ARTIFACT_LOG=off` で止められます。

`create`、`pull`、`init` は、プロジェクトに `.artifact.toml`（Artifact ID、入力のパス、タイトル）を保存します。`create` と `pull` は、同期したバージョンを記録する `.artifact-state.json` も保存します。`.artifact-state.json` はGitの管理対象から外してください。どちらのファイルにも認証情報は含まれません。

## AIエージェントとの連携

このリポジトリには、Codex、Claude Codeなどのエージェントが `artifact` を安全に操作するためのスキル `manage-claude-artifacts` が含まれています。[skills CLI](https://github.com/vercel-labs/skills) で導入します。スキルに実行ファイルは含まれないため、`artifact` は別途インストールしてください。

```bash
pnpm dlx skills add taiga-tech/artifact-cli --skill manage-claude-artifacts
```

スキルを使わない場合も、エージェントは次の手順に従えば同じように操作できます。

- `--json` を付け、JSONと終了コードの両方を確認する。
- `artifact push` の前に `artifact diff` と `artifact push --dry-run` を実行する。
- 終了コード4（バージョン競合）では何も書き込まれていない。`pull` し直す。
- 終了コード5（結果が不明）では書き込みが反映された可能性がある。同じコマンドを再実行せず、先に `artifact history` で確認する。

全ての終了コードは [docs/commands.md](docs/commands.md#終了コードとエラーコード) に記載しています。

## 開発に参加する

開発環境は [mise](https://mise.jdx.dev/) で管理しています。テストは仮の認証情報を使うため、Claudeのアカウントは不要です。

```bash
git clone https://github.com/taiga-tech/artifact-cli.git
cd artifact-cli
mise trust
mise install
mise run check     # 整形、静的検査、テストを実行する
mise run install   # 手元でビルドしたものをインストールする
```

プルリクエストを作る前に、[AGENTS.md](AGENTS.md) でプロジェクトの規則を確認してください。リリースと検証の手順は [docs/releasing.md](docs/releasing.md) に記載しています。

## ライセンス

[MIT](LICENSE) です。リンクしている依存関係のライセンス表記は [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) にあります。
