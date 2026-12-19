# artifact-cli

`artifact-cli` は、Claude Codeで保存した認証情報を使い、Claude Artifactsを操作するRust製CLIです。実行ファイル名は `artifact` です。Codexなどのエージェントも通常のシェルコマンドとして実行できます。

CLIは既存のアクセストークンを読み取り、Artifact用のHTTP APIへ直接通信します。CLIはログイン処理、トークン更新、MCPサーバーを実装していません。

> **ご利用前に**: このツールは非公式です。Anthropicとは無関係で、サポートも動作の保証もありません。Claude Codeがローカルに保存した認証情報を読み取り、公式に文書化されていない非公開APIを呼び出します。APIや認証情報の形式は予告なく変わり、動かなくなる場合があります。自分自身の認証情報にのみ使用し、他人の認証情報には使わないでください。利用はご自身の責任で行い、サービスの利用規約を確認してください。

対象は作成元（Claude Code、チャット、Cowork、Designなど）を問わず、アカウントから見える全てのArtifactです。CLIは `https://claude.ai/artifact/<UUID>` 形式のURLを出力し、入力としてはUUID、ブラウザのアドレスバーに表示される短いID（例: `https://claude.ai/artifact/5M7UeXXcx16TP3vzVFNDzd`）、`https://claude.ai/artifact/<UUID>`、`https://claude.ai/code/artifact/<UUID>` を受け付けます。組織外で書かれた内容を含む共有Artifactは、サービスがClaude Code以外へ内容を返さないため、CLIでは読み取れません（`outside_content_restricted`）。

## 実装範囲と確認状況

| 項目          | 内容                                                                                                                                                                                                                                                                                     |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 入力          | 単一のHTMLファイル、または `index.html` を含むビルド済みの静的ディレクトリ                                                                                                                                                                                                               |
| 操作          | 一覧（ページ送り・絞り込み）、詳細とアクセス状態、作成、取得、更新、履歴、復元、共有設定とメンバー、名前変更、ピン留め、削除、型の詳細、実行環境の仕様（contract）、機能の宣言、コメントの取得・返信・解決、利用者の表示名、アップロード済みデータ、DBの読み書き、ローカル差分、変更監視 |
| 認証          | Claude Codeの既存アクセストークンを読み取り専用で参照                                                                                                                                                                                                                                    |
| 出力          | 通常表示、`--json` による構造化した出力                                                                                                                                                                                                                                                  |
| 環境          | mise、Rust 1.100.1、`Cargo.lock` で固定した依存関係                                                                                                                                                                                                                                      |
| APIの位置づけ | 公開OSSの実装から確認した非公開API。Anthropicの公式連携SDKではない                                                                                                                                                                                                                       |
| 実アカウント  | この成果物の作成時点では接続試験を実施していない                                                                                                                                                                                                                                         |

APIの根拠と実装上の制限は [docs/protocol.md](docs/protocol.md) に記載しています。API全体の対応状況と確認状況は [docs/api-matrix.md](docs/api-matrix.md)、終了コードとエラーコードは [docs/commands.md](docs/commands.md#終了コードとエラーコード) を参照してください。

## インストール

### ソースコードからビルドする

この手順は `Cargo.toml` と `mise.toml` を含むソースコード一式を対象にします。利用者は、そのディレクトリで以下のコマンドを実行します。mise自体の導入方法は [mise公式ドキュメント](https://mise.jdx.dev/getting-started.html) に記載されています。

```bash
mise trust
mise install
mise run check
mise run install
artifact --version
```

`cargo install` はインストール先を表示します。シェルが `artifact` を見つけられない場合、利用者はそのディレクトリを `PATH` に追加します。インストール前でも、利用者は `mise exec -- cargo run --locked -- --help` でヘルプを確認できます。

### リリース版をインストールする

[GitHub Releases](https://github.com/taiga-tech/artifact-cli/releases) から、利用するバージョンのインストーラまたはアーカイブを取得します。リリースが公開されている場合は、以下のURLの `v0.1.0` を対象バージョンのタグに置き換えて実行できます。

macOS・Linux

```bash
curl --proto '=https' --tlsv1.2 -fL -o artifact-cli-installer.sh https://github.com/taiga-tech/artifact-cli/releases/download/v0.1.0/artifact-cli-installer.sh
sh ./artifact-cli-installer.sh
```

Windows（PowerShell）

```powershell
Invoke-WebRequest -Uri https://github.com/taiga-tech/artifact-cli/releases/download/v0.1.0/artifact-cli-installer.ps1 -OutFile artifact-cli-installer.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File .\artifact-cli-installer.ps1
```

インストール後は新しいターミナルで `artifact --version` を実行して確認します。

v0.1.0より後のリリースをインストーラで導入した場合は、`artifact-cli-update` で最新のリリースに更新できます（v0.1.0には含まれません）。Homebrew、npm、miseで導入した場合は、それぞれの更新コマンドを使います。

miseを使う場合は `mise use -g github:taiga-tech/artifact-cli@0.1.0` で取得できます。アーカイブから手動で導入する場合は、自分のOSとCPUに合う `artifact-cli-<target>.tar.gz` または `artifact-cli-<target>.zip` を展開し、`artifact`（Windowsは `artifact.exe`）を実行します。Linuxはx64・arm64のmusl版です。バージョンはReleaseのタグに含まれ、アーカイブ名には含まれません。

アーカイブのSHA-256は、Releaseに掲載される対応ファイル（`.sha256`）で照合できます。公開リポジトリのリリースでは `gh attestation verify` でビルド来歴も確認できます。検証コマンドは [docs/releasing.md](docs/releasing.md#sha-256の確認) を参照してください。

### パッケージマネージャーから導入する

各配布先に正式版が公開された後は、次のコマンドで導入できます。

| 配布先                               | コマンド                                   |
| ------------------------------------ | ------------------------------------------ |
| Homebrew（macOS・Linux）             | `brew install taiga-tech/tap/artifact-cli` |
| npm                                  | `npm install -g @taiga-tech/artifact-cli`  |
| crates.io（ソースからビルド）        | `cargo install artifact-cli --locked`      |
| cargo-binstall（ビルド済みバイナリ） | `cargo binstall artifact-cli`              |

npmはインストール時に対応するバイナリをダウンロードします。cargo-binstallには、crates.ioのクレートと同じバージョンのGitHub Releaseが必要です。導入後は `artifact --version` で確認できます。

### エージェント用スキルを導入する

このリポジトリは、Codex・Claude Codeなどのエージェントが `artifact` を安全に操作するためのスキル `manage-claude-artifacts` を `.agents/skills/` に含みます。利用者は [skills CLI](https://github.com/vercel-labs/skills) で導入できます。スキルは `artifact` 実行ファイルを含まないため、上記の手順で別途インストールします。

```bash
# 現在のプロジェクトへ導入する
pnpm dlx skills add taiga-tech/artifact-cli --skill manage-claude-artifacts

# ユーザー全体へ導入する
pnpm dlx skills add taiga-tech/artifact-cli --skill manage-claude-artifacts -g

# 導入先のエージェントを指定する
pnpm dlx skills add taiga-tech/artifact-cli --skill manage-claude-artifacts -a codex claude-code
```

更新は `pnpm dlx skills update`、削除は `pnpm dlx skills remove manage-claude-artifacts` で行います。ソースコード一式がある場合、`pnpm dlx skills add <ソースのパス>` でローカルから導入することもできます。

## 認証

利用者は、従来どおり公式Claude Codeでログインします。

```bash
claude auth login
artifact doctor
artifact doctor --online
```

`doctor` はローカルの保存内容だけを確認します。`doctor --online` は一覧取得のAPIを読み取り専用で呼び出し、サーバーがトークンを受け付けるか確認します。

| 実行環境                                                    | CLIが読む保存先                                                                                            |
| ----------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| macOS・標準設定                                             | `Claude Code-credentials` というmacOS Keychain項目。項目が存在しない場合だけ `~/.claude/.credentials.json` |
| Linux・WSL                                                  | `~/.claude/.credentials.json`                                                                              |
| Windows                                                     | `%USERPROFILE%\.claude\.credentials.json`                                                                  |
| `CLAUDE_CONFIG_DIR` または `--claude-config-dir` の指定あり | 指定ディレクトリの `.credentials.json`                                                                     |

明示した `--claude-config-dir` は環境変数より優先されます。

```bash
CLAUDE_CONFIG_DIR="$HOME/.claude-work" artifact doctor
artifact --claude-config-dir "$HOME/.claude-work" doctor
```

macOSのカスタムディレクトリについて、このCLIはファイル保存された認証情報に対応します。ディレクトリごとに分かれたKeychain項目の検索には対応していません。CLIは別のアカウントの標準Keychainへ切り替えません。

CLIは `CLAUDE_SECURESTORAGE_CONFIG_DIR` の指定を受け付けません。CLIは `ANTHROPIC_API_KEY` や環境変数に書いたトークンも認証元として使用しません。

CLIはアクセストークンの期限切れ、または残り60秒以下を検出すると処理を停止します。利用者は同じ設定のClaude Codeで `claude auth login` を実行し、CLIを再実行します。保存データに期限がない場合、`doctor` は期限を不明として表示します。

認証情報の保存先は [Claude Code公式認証ドキュメント](https://code.claude.com/docs/en/authentication#credential-management) に基づきます。このCLIは認証情報をファイルへ複製せず、認証情報そのものをログや診断結果へ出力しません。

## 既存Artifactを編集する

利用者は `list` から取得したID、またはArtifactのURLを指定します。

```bash
artifact list

ARTIFACT_ID='実際のArtifact IDまたはURL'
artifact pull "$ARTIFACT_ID" --output ./dashboard
cd dashboard

# 利用者またはCodexがHTML・CSS・JavaScriptを編集します。
artifact diff
artifact push --dry-run
artifact push
artifact open
```

`pull` は新しいディレクトリに元の配信ファイルを保存します。保存先が既に存在する場合、CLIは上書きせずエラーにします。取得したファイルは配信済みの成果物です。CLIは、ビルド前のReactやAstroのプロジェクトを復元する機能を持ちません。

`push` は同じArtifactのファイル一式を置き換えます。ローカルに存在しなくなったファイルは、更新後の配信対象から外れます。スライドやDesign Systemなど型から作成したArtifactでは、型が管理するファイルを送らず、Artifact自身のファイルだけを置き換えます（[詳細](docs/commands.md#型付きartifact)）。CLIは保存済みのバージョンを更新条件に使い、その後に他の更新が入っている場合、競合として停止します。

## 新しいArtifactを作成する

サンプルは [examples/hello/](examples/hello/) にあります。

```bash
artifact create ./examples/hello --title "Hello" --dry-run
artifact create ./examples/hello --title "Hello"
```

`create --dry-run` は認証情報や通信を使わず、ファイル構成と容量を確認します。CLIはローカル設定も書き込みません。

`create` は作成後に閲覧権限を所有者のみに設定し、設定結果を再取得して確認します。作成と権限変更は別々のAPI呼び出しです。CLIは、作成した瞬間から所有者のみに限定されることを保証しません。権限設定に失敗した場合、作成自体は既に完了している可能性があります。利用者はエラーに表示されたArtifactをClaude側で確認します。

CLIはJavaScriptプロジェクトの依存関係の導入やビルドを実行しません。利用者はプロジェクトで `pnpm install --frozen-lockfile`、`pnpm run build` などを実行し、生成した静的ファイルを指定します。

## 既存のローカルディレクトリを関連付ける

```bash
ARTIFACT_ID='実際のArtifact IDまたはURL'
artifact init "$ARTIFACT_ID" --source ./dist --title "Dashboard"
artifact info
artifact push --base-version 'infoで確認した現在のバージョン' --dry-run
artifact push --base-version 'infoで確認した現在のバージョン'
```

`init` は現在のディレクトリに設定を作成します。CLIは `init` の実行時にAPIへ通信しないため、最初の `push` では `--base-version` の指定が必要です。

設定ファイルの例:

```toml
schema_version = 1
artifact = "11111111-1111-4111-8111-111111111111"
source = "dist"
title = "Dashboard"
```

`.artifact.toml` はArtifact ID、相対パス、表示名を保持します。`.artifact-state.json` は同期時点のバージョン、ファイルのSHA-256、型付きArtifactでは型が管理するファイルの一覧を保持します。両方のファイルは認証情報を保持しません。利用者は `.artifact-state.json` をGitの管理対象から外します。

## コマンド一覧

| コマンド                                                     | 処理                                                                                                                                                 |
| ------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `doctor [--online]`                                          | ローカル認証情報を確認。`--online` はAPIへの読み取りを追加                                                                                           |
| `list [--limit 1000] [--scope mine\|shared\|all] [--pinned]` | 全サーフェスと共有分を含むArtifactの一覧を取得。指定範囲は1〜1000件                                                                                  |
| `info [IDまたはURL]`                                         | 詳細情報を取得。省略時はプロジェクト設定を利用                                                                                                       |
| `init ID --source PATH`                                      | ローカルディレクトリを既存Artifactに関連付け                                                                                                         |
| `create [PATH]`                                              | 静的ファイルから新規作成                                                                                                                             |
| `types [--query TEXT]`                                       | 型（スライド、ドキュメント、Design Systemなど）の一覧を取得                                                                                          |
| `create --type TYPE --output DIR`                            | 型からArtifactを新規作成し、新しいディレクトリへ取得                                                                                                 |
| `pull ID --output DIR`                                       | 元の配信ファイルを新しいディレクトリへ保存                                                                                                           |
| `push`                                                       | バージョン条件付きで配信ファイルを置換                                                                                                               |
| `file list/get/replace/patch`                                | ローカルのコピーなしで、ファイルを1つずつ読み、変更。`patch` は追加・削除・他のArtifactからのコピーも（[詳細](docs/commands.md#ファイル単位の操作)） |
| `contract [VERSION]`                                         | 実行環境の仕様（宣言できる機能、作成者向けの説明、型定義）を表示                                                                                     |
| `comments list/reply/resolve`、`profiles`                    | コメントスレッドの読み取り、Claude名義の返信、解決、利用者プロフィール（[詳細](docs/commands.md#コメントと利用者情報)）                              |
| `assets list/upload/get/copy/delete`                         | アップロード済みデータの一覧・追加・取得・コピー・削除（[詳細](docs/commands.md#アップロード済みデータ)）                                            |
| `db whoami/get/list/query/set/update/delete/edit/batch`      | ページが使うDBの読み書き。更新には版の条件が必須（[詳細](docs/commands.md#db)）                                                                      |
| `rename`、`pin`、`unpin`                                     | タイトルの変更、サイドバーのピン留めの追加・解除                                                                                                     |
| `status`                                                     | 最後に保存した状態とローカルを比較                                                                                                                   |
| `diff [--remote]`                                            | 追加・変更・削除したパスを表示。`--remote` は現在の配信内容と比較                                                                                    |
| `history [IDまたはURL]`                                      | サービスが保持している履歴を取得                                                                                                                     |
| `share [IDまたはURL]`                                        | 共有設定を確認。`--mode`・`--add`・`--remove` と `--yes` で変更                                                                                      |
| `rollback [ID] --to-version VERSION`                         | 過去のファイルを新しいバージョンとして反映                                                                                                           |
| `open [IDまたはURL] [--print]`                               | ブラウザで表示。`--print` はURLを表示                                                                                                                |
| `delete ID --yes`                                            | 明示したArtifactを削除。ローカルファイルは保持                                                                                                       |
| `watch [--once]`                                             | 同期済みプロジェクトの変更を監視し、保存内容が安定した後に反映                                                                                       |

詳細な引数、通信と書き込みの有無は [docs/commands.md](docs/commands.md) に記載しています。`artifact <command> --help` でも各引数を確認できます。

`diff` はファイル単位の比較です。CLIは行単位の差分を表示しません。`status` と通常の `diff` は配信先の更新を確認しません。

`watch` は、`pull`・`create`・`push` で同期状態を保存したプロジェクトを対象にします。CLIは既定で2秒ごとに変更を調べ、変更後の750ミリ秒の間隔で同じ内容を確認してから反映します。競合や認証エラーが起きた場合、CLIは監視を停止します。

## JSONと終了コード

```bash
artifact --json list
artifact --json status
artifact --json push --dry-run
```

通常の成功出力は整形済みJSONです。`--json` は結果を1行で標準出力へ出力します。`watch --json` は、更新ごとに1行のJSONを出力します。`open --json` はブラウザを起動せずURLを返します。

配信先の更新に成功した後でローカル状態の保存に失敗した場合、CLIは `ok: false`、`remote_written: true`、`local_state_saved: false` を返し、終了コード1で停止します。利用者は返されたArtifact IDとバージョンを保持し、再送する前に配信先を確認します。

| 終了コード | 意味                                      |
| ---------- | ----------------------------------------- |
| `0`        | 成功                                      |
| `1`        | 通信、ファイル処理、API応答などのエラー   |
| `2`        | 引数、入力ファイル、設定のエラー          |
| `3`        | 認証情報の不足、期限切れ、HTTP 401        |
| `4`        | 配信先のバージョン競合                    |
| `5`        | 書き込みの結果が不明（`outcome_unknown`） |
| `6`        | サービスが拒否（制限・混雑・一時停止）    |

## ログ

CLIは、配信先への書き込みと失敗したコマンドを `~/.config/artifact-cli/logs/` に記録します。認証情報と送受信の本文は記録しません。`--verbose` を付けると、HTTPリクエスト（メソッド、パス、ステータス、所要時間）も記録します。`ARTIFACT_LOG=off` で記録を止められます。場所の変更、無効化、記録する項目は[コマンドの文書](docs/commands.md#ログ)を参照してください。

## 制限

- CLIは1回の直接送信について最大256ファイル、アップロードJSON全体16 MiBの上限を適用します。16 MiBを超える送信は、ファイルを先に預ける経路に自動で切り替えます（1ファイル18 MiBまで。[詳細](docs/commands.md#大きな送信とコピー)）。型付きArtifactでは、型のファイルは送信しないため、この上限に数えません。取得やローカルの収集は、サービスのArtifact上限に合わせて最大4080ファイル、合計256 MiBまで扱います。バイナリファイルのBase64化により、送信時の容量は元ファイルより増えます。
- ディレクトリには `index.html` が必要です。単一HTMLファイルは `index.html` として配信されます。
- CLIはドットで始まるファイル・ディレクトリ、`node_modules`、`target` を配信対象から外します。
- CLIはシンボリックリンク、パスの逸脱、不正なUTF-8テキスト、未対応の拡張子を拒否します。
- CLIは静的ファイルを配信します。SSRとバックエンドには対応しません。DBは `db` コマンドで読み書きできますが、`pull` と `rollback` はDBとアップロード済みデータを取得・復元しません。
- 非公開APIや認証情報の形式が変更された場合、このCLIにも変更が必要です。

## 開発

```bash
mise run build
mise run test
mise run check
mise run audit
mise run deny
mise run licenses
mise run licenses:check
mise run release
```

`mise run format` は Markdown と Rust をまとめて整形します。片方だけを整形するには `mise run format:md` または `mise run format:rust` を実行します。`mise run check` は整形状態の確認、静的検査、テストを実行し、ファイルを書き換えません。整形の確認で失敗した場合は `mise run format` を実行してください。

テストは仮の認証情報とローカルHTTPサーバーを使います。テストは実際のClaudeアカウントを必要としません。GitHub ActionsはLinux、Intel Mac、Windowsで整形・静的検査・テストを実行する構成です。リリース処理はLinuxとMacのARM64も含みます。

`mise run audit` は固定した `cargo-audit 0.23.0` を使ってRustSecの脆弱性情報を確認します。`mise run deny` は `cargo-deny 0.22.2` と `deny.toml` を使って依存関係の方針を検査します。これらのタスクは検査ツールと脆弱性データベースの取得に通信を使用します。CIのLinuxジョブも同じ検査を実行します。確認手順と未確認の範囲は [docs/verification.md](docs/verification.md) に記載しています。

`mise run licenses` は、実行ファイルへリンクする依存クレートのライセンス表記を `THIRD-PARTY-LICENSES.md` に生成します（`cargo-about 0.9.3`）。依存関係を変更したら、再生成してコミットしてください。`mise run licenses:check` は、ファイルが最新かを確認します。CIも同じ確認を実行します。

このプロジェクトのライセンスは [MIT](LICENSE) です。
