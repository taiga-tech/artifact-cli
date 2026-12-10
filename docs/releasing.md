# GitHub Actionsと配布

## CI

`.github/workflows/ci.yml` はPull Requestと `main` へのpushで実行します。Pull Requestを作っていないブランチでは、必要に応じて手動で実行できます（`gh workflow run ci.yml --ref ブランチ名`）。同じPull Requestへ新しいpushがあると、実行中の古いCIを中止します。CIはRust 1.100.1を使い、Linux、Intel Mac、Windowsで次のコマンドを実行します。

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Linuxでは `cargo-audit 0.23.0` と `cargo-deny 0.22.2` で依存関係を検査し、`cargo-about 0.9.3` で `THIRD-PARTY-LICENSES.md` を再生成して差分を確認します。ローカルでは `mise run audit`、`mise run deny`、`mise run licenses:check` を使えます。CIのテストはダミーの認証情報とローカルHTTPフィクスチャを使います。

Actionsの固定漏れは `mise run actions:check` で検出します。miseで固定したpinactが、外部Actionの `uses` にフルコミットSHAとバージョンコメントがあることをネットワークアクセスなしで確認します。

## リリース前の確認

miseと `dist-workspace.toml` の両方でcargo-dist 0.34.0を固定しています。Rustは `mise.toml` と同じ1.100.1をリリースでも使います。タグ作成前に、`Cargo.toml` のバージョンに対応するタグ名を `dist plan` に渡して確認できます。

```bash
mise install
mise run check
mise exec -- dist plan --tag v0.1.0
```

`.github/workflows/release.yml` は `v*` タグのpushで実行されます。タグは `Cargo.toml` の `package.version` に `v` を付けた名前と完全に一致する必要があります。例えば `v0.1.0-rc.1` を使う場合、Cargoのバージョンも `0.1.0-rc.1` にします。

ワークフローは各ターゲット向けに `cargo test --locked --target` を実行し、テストに成功した実行環境で配布用アーカイブを作ります。全ターゲットのビルドとチェックサムの照合に成功した後、`gh release create --verify-tag` でGitHub Releaseを作ります。同じタグのReleaseや下書きが見つかると公開処理は停止します。

| 実行環境           | Rustターゲット               |
| ------------------ | ---------------------------- |
| `ubuntu-24.04`     | `x86_64-unknown-linux-musl`  |
| `ubuntu-24.04-arm` | `aarch64-unknown-linux-musl` |
| `macos-15-intel`   | `x86_64-apple-darwin`        |
| `macos-15`         | `aarch64-apple-darwin`       |
| `windows-2025`     | `x86_64-pc-windows-msvc`     |

Linuxはx64・arm64ともにmuslへの静的リンクに切り替えました。macOSバイナリは署名・公証なしで配布します。

## 配布ファイル

バージョンはReleaseのタグで指定します。アセット名は `artifact-cli-<target>.tar.gz`（Windowsは `.zip`）で、旧形式の `-v0.1.0-` 部分がなくなります。各アーカイブには実行ファイル、`README.md`、`LICENSE`、`THIRD-PARTY-LICENSES.md`、`docs/`、`examples/hello/` が入ります。tar.gzを展開すると同名のディレクトリができ、ZIPにはルートに実行ファイルが入ります。

`artifact-cli-installer.sh` はmacOS・Linux用、`artifact-cli-installer.ps1` はWindows用です。実行すると対象アーカイブを取得し、`artifact` を利用者の環境へインストールします。

### SHA-256の確認

対象アーカイブと対応する `.sha256` ファイルを同じディレクトリに保存します。全アーカイブを取得した場合は一覧の `sha256.sum` も使えます。

```bash
grep -v '^$' artifact-cli-x86_64-apple-darwin.tar.gz.sha256 | shasum -a 256 -c
grep -v '^$' sha256.sum | shasum -a 256 -c
```

Windowsでは `Get-FileHash -Algorithm SHA256 .\artifact-cli-x86_64-pc-windows-msvc.zip` の結果を対応する `.sha256` の値と比較します。

### ビルド来歴の確認

公開リポジトリでは、各ターゲットのアーカイブと対応する `.sha256` を `actions/attest` でattestします。非公開リポジトリでは既定でスキップします。対応するGitHub Enterprise Cloud契約がある場合は、従来どおりRepository Variableの `ENABLE_PRIVATE_ATTESTATIONS` を `true` に設定できます。

```bash
gh attestation verify artifact-cli-x86_64-apple-darwin.tar.gz --repo taiga-tech/artifact-cli
```

## miseから取得する

リリース作成後はmiseのGitHubバックエンドでも取得できます。非公開リポジトリへは、アクセス権があるGitHubアカウントでmiseが参照できる認証を設定します。

```bash
mise use -g github:taiga-tech/artifact-cli@0.1.0
artifact --version
```

## リリースワークフローの更新

`allow-dirty = ["ci"]` で、生成後に適用したプロジェクト固有の検査とActionの固定を許可しています。テンプレートを比較する際は、作業ツリーの一時コピーで `allow-dirty` を外し、`mise exec -- dist generate --mode ci` を実行します。生成したファイルとの差分を確認し、設定の変更に対応する箇所を `release.yml` に反映します。タグ・同梱物の検査、各ターゲットのテスト、attestationの条件、配布前の検証、Release作成の保護を引き継ぎます。外部Actionの参照を追加・変更したら、コミットSHAに固定して検査します。

```bash
mise exec -- pinact run .github/workflows/release.yml
mise run actions:check
```
