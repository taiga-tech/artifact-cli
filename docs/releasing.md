# GitHub Actionsと配布

## CI

`.github/workflows/ci.yml` はPull Requestと `main` へのpushで実行します。Pull Requestを作っていないブランチでは自動実行しないため、必要な場合は手動で実行します（`gh workflow run ci.yml --ref ブランチ名`）。同じPull Requestへ新しいpushがあると、実行中の古いCIを中止します。`main` のCIは中止しません。CIはRust 1.100.1を指定し、次のコマンドをLinux、Intel Mac、Windowsで実行します。

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

CIはClaude Codeの実際の認証情報を必要としません。利用者はClaudeのトークンをGitHub Secretsへ登録する必要もありません。

Linuxの依存関係検査ジョブは `cargo-audit 0.23.0`、`cargo-deny 0.22.2`、`cargo-about 0.9.3` をバージョン指定付きで導入し、`cargo audit` と `cargo deny check` を実行します。また、`THIRD-PARTY-LICENSES.md` を再生成して差分がないことを確認します。ローカルでは、利用者は `mise run audit` と `mise run deny` で同じ検査を実行できます。

## リリース

`.github/workflows/release.yml` は `v*` 形式のタグがpushされた場合に実行します。ワークフローはタグ名と `Cargo.toml` のバージョンの一致を確認します。例えば `version = "0.1.0"` に対応するタグ名は `v0.1.0` です。

利用者がリリースを作成する場合のコマンド:

```bash
git tag v0.1.0
git push origin v0.1.0
```

この操作により、ワークフローはビルドとテストに成功したアーカイブをGitHub Releaseとして公開します。既存のリリースは上書きしません。

| 実行環境           | Rustターゲット              |
| ------------------ | --------------------------- |
| `ubuntu-24.04`     | `x86_64-unknown-linux-gnu`  |
| `ubuntu-24.04-arm` | `aarch64-unknown-linux-gnu` |
| `macos-15-intel`   | `x86_64-apple-darwin`       |
| `macos-15`         | `aarch64-apple-darwin`      |
| `windows-2025`     | `x86_64-pc-windows-msvc`    |

各ジョブは対象アーキテクチャの実行環境上でテストとビルドを行います。実行環境のラベルは [GitHub公式の一覧](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) で確認しています。LinuxバイナリはGNU libc向けです。macOSバイナリにはAppleの署名や公証を付けません。

配布ファイル名の例:

```text
artifact-cli-v0.1.0-x86_64-apple-darwin.tar.gz
artifact-cli-v0.1.0-x86_64-apple-darwin.tar.gz.sha256
artifact-cli-v0.1.0-x86_64-pc-windows-msvc.zip
SHA256SUMS
```

アーカイブは実行ファイル、README、LICENSE、`THIRD-PARTY-LICENSES.md`、`docs/`、`examples/hello/` を含みます。`THIRD-PARTY-LICENSES.md` は依存クレートのライセンス表記で、`mise run licenses` が生成します。文書とサンプルの相対パスはソースコード側と同じです。ワークフローはアーカイブごとのSHA-256と全アーキテクチャの一覧を生成します。

利用者は、対象アーカイブと対応する `.sha256` ファイルを同じディレクトリへ保存して確認できます。

```bash
shasum -a 256 -c artifact-cli-v0.1.0-x86_64-apple-darwin.tar.gz.sha256
```

## ビルド来歴

公開リポジトリでは、ワークフローは `actions/attest` によりビルド来歴を記録します。非公開リポジトリでは、この処理は既定で実行しません。

GitHubの公式説明では、非公開・内部リポジトリのattestationはEnterprise Cloud向けです。対象の契約を利用する場合、管理者はRepository Variableの `ENABLE_PRIVATE_ATTESTATIONS` に `true` を設定できます。[actions/attestの公式説明](https://github.com/actions/attest/tree/1e69f48acb82d1966a394da916b4c1698aa569d6)

記録が存在する配布ファイルは、GitHub CLIで確認できます。

```bash
gh attestation verify artifact-cli-v0.1.0-x86_64-apple-darwin.tar.gz --repo taiga-tech/artifact-cli
```

## miseから取得する

リリース作成後、利用者は次のコマンドを実行します。

```bash
mise use -g github:taiga-tech/artifact-cli@0.1.0
artifact --version
```

miseのGitHubバックエンドはGitHub Releasesのアーカイブから実行環境に合うファイルを選択します。CLIはRustのターゲット名をファイル名に含めています。非公開リポジトリの場合、利用者はmiseが参照できるGitHubの認証を設定します。[mise公式GitHubバックエンド](https://mise.jdx.dev/dev-tools/backends/github.html)

## GitHub Actionsの固定値

2026-11-30に公式リポジトリのリリースとGit参照を照合しました。ワークフローは以下のコミットを指定します。

| Action                      | 確認したリリース                                                           | コミット                                   |
| --------------------------- | -------------------------------------------------------------------------- | ------------------------------------------ |
| `actions/checkout`          | [v7.0.1](https://github.com/actions/checkout/releases/tag/v7.0.1)          | `3d3c42e5aac5ba805825da76410c181273ba90b1` |
| `actions/upload-artifact`   | [v7.0.2](https://github.com/actions/upload-artifact/releases/tag/v7.0.2)   | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` |
| `actions/download-artifact` | [v8.0.2](https://github.com/actions/download-artifact/releases/tag/v8.0.2) | `9000827ccba6bdab643e8b6fd33ac0654aef8333` |
| `actions/attest`            | [v4.2.2](https://github.com/actions/attest/releases/tag/v4.2.2)            | `1e69f48acb82d1966a394da916b4c1698aa569d6` |

メンテナンス時、利用者は変更内容を確認してコミットを更新します。ワークフローは可変のメジャーバージョンタグを実行しません。
