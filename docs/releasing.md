# GitHub Actionsと配布

## CI

`.github/workflows/ci.yml` はPull Requestと `main` へのpushで実行します。Pull Requestを作っていないブランチでは、必要に応じて手動で実行できます（`gh workflow run ci.yml --ref ブランチ名`）。同じPull Requestへ新しいpushがあると、実行中の古いCIを中止します。CIはRust 1.100.1を使い、Linux、Intel Mac、Windowsで次のコマンドを実行します。

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Linuxでは `cargo-audit 0.23.0` と `cargo-deny 0.22.2` で依存関係を検査し、`cargo-about 0.9.3` で `THIRD-PARTY-LICENSES.md` を再生成して差分を確認します。ローカルでは `mise run audit`、`mise run deny`、`mise run licenses:check` を使えます。CIのテストはダミーの認証情報とローカルHTTPフィクスチャを使います。

Actionsの固定漏れは `mise run actions:check` で検出します。miseで固定したpinactが、外部Actionの `uses` にフルコミットSHA（40文字）が使われていることを、ネットワークアクセスなしで確認します。`# v7.0.1` のようなバージョンコメントがSHAと一致するかは確認しないので、Actionを更新するときは、公式のタグと照合してください。

## リリース前の確認

cargo-distとRustのバージョンは `mise.toml` が基準です。`dist-workspace.toml`（`cargo-dist-version`、`rust-toolchain-version`）と各workflowのRustのバージョンは、`mise run versions:check` が `mise.toml` との一致を確認します。この検査は `mise run check` とCIでも実行されます。バージョンを上げるときは、`mise.toml` と一緒にこれらも更新します。

`mise.toml` の `lockfile = true` により、miseのツールの取得元URLとSHA-256を、プラットフォームごとに `mise.lock` に記録します。ツールやそのバージョンを変えたら、次のコマンドで `mise.lock` を更新して一緒にコミットします。対象のプラットフォームは、CIとリリースの実行環境です。

```bash
mise lock --platform linux-x64,linux-arm64,macos-x64,macos-arm64,windows-x64
```

Rust（rustupで導入）と `cargo:` のツール（crates.ioからビルド）は、`mise.lock` にチェックサムを持ちません。Rustはバージョンだけを固定し、`cargo:` のツールはCargoがcrates.ioのチェックサムで照合します。workflowで使うmise本体のバージョン（`jdx/mise-action` の `version`）は、`mise.lock` を作ったmiseと同じかそれ以降にします。

リリースのworkflowは、dist生成の `curl | sh` ではなく、`jdx/mise-action` で `mise.toml` のcargo-distを導入します。miseは、ダウンロードしたファイルを `mise.lock` に記録したSHA-256と照合し、一致しなければ導入を止めます。このため、ロックを作った後にリリースのアセットが差し替えられた場合も検出できます。この導入は `release.yml` の手編集です。タグ作成前に、`Cargo.toml` のバージョンに対応するタグ名を `dist plan` に渡して確認できます。

```bash
mise install
mise run check
mise exec -- dist plan --tag vX.Y.Z
```

`.github/workflows/release.yml` は `v*` タグのpushで実行されます。タグは `Cargo.toml` の `package.version` に `v` を付けた名前と完全に一致する必要があります。例えばタグが `vX.Y.Z-rc.N` の場合、Cargoのバージョンも `X.Y.Z-rc.N` にします。

`THIRD-PARTY-LICENSES.md` にはartifact-cli自身のバージョンも記載されます。`Cargo.toml` のバージョンを変えたら、`Cargo.lock` を更新し、`mise run licenses` で再生成して、3つのファイルを一緒にコミットします。

ワークフローは各ターゲット向けに `cargo test --locked --target` を実行し、テストに成功した実行環境で配布用アーカイブを作ります。全ターゲットのビルドとチェックサムの照合に成功した後、`gh release create --verify-tag` でGitHub Releaseを作ります。同じタグのReleaseや下書きが見つかると公開処理は停止します。

| 実行環境           | Rustターゲット               |
| ------------------ | ---------------------------- |
| `ubuntu-24.04`     | `x86_64-unknown-linux-musl`  |
| `ubuntu-24.04-arm` | `aarch64-unknown-linux-musl` |
| `macos-15-intel`   | `x86_64-apple-darwin`        |
| `macos-15`         | `aarch64-apple-darwin`       |
| `windows-2025`     | `x86_64-pc-windows-msvc`     |

Linuxはx64・arm64ともにmuslを静的リンクします。macOSバイナリは署名・公証なしで配布します。

GitHub Releaseの作成に成功すると、正式版タグではHomebrew tapとnpmとcrates.ioの公開ジョブが実行されます。各ジョブは、配布元のActions Variableが `true` の場合だけ実行されます。Homebrewは `ENABLE_HOMEBREW_PUBLISH`、npmは `ENABLE_NPM_PUBLISH`、crates.ioは `ENABLE_CRATES_IO_PUBLISH` です。Variableがない場合、ジョブはスキップされ、Releaseだけが公開されます。distの `publish-prereleases = false` を明示し、3つの公開ジョブは `announcement_is_prerelease` が真偽値の `false` の場合だけ実行します。RCではGitHubのプレリリースと検証用アセットを作ります。

## リリースの手順

作業はworktreeで行い、元のリポジトリのブランチは切り替えません。`X.Y.Z` は公開するバージョンに置き換えます。

1. リリースに含める変更を、先に `main` へマージします。
2. `main` からリリース用のworktreeを作ります。

   ```bash
   git fetch origin
   git worktree add --no-track -b release/vX.Y.Z ../artifact-cli-vX.Y.Z origin/main
   cd ../artifact-cli-vX.Y.Z
   ```

3. `Cargo.toml` の `version` と、READMEの `artifact --version` の表示例を変えます。続けて `Cargo.lock` と `THIRD-PARTY-LICENSES.md` を更新し、検査します。

   ```bash
   cargo update -p artifact-cli
   mise run licenses
   mise run check
   git commit -am "chore: release X.Y.Z"
   cargo package --list --locked            # 未コミットの変更があると失敗する
   mise exec -- dist plan --tag vX.Y.Z
   ```

4. 変更をPull Requestで `main` にマージし、`main` のCIが成功するのを待ちます。
5. マージコミットにタグを付けてpushします。**正式版のタグをpushすると、GitHub Release、Homebrew、npm、crates.ioに公開されます。** npmとcrates.ioでは、同じバージョンを公開し直せません。

   ```bash
   git fetch origin
   git tag -a vX.Y.Z -m "vX.Y.Z" origin/main
   git push origin refs/tags/vX.Y.Z
   ```

6. 公開ワークフローの成功を確認し、「公開後の検証」を行います。npmは、公開ジョブが成功してから一覧に反映されるまで数分かかることがあります。
7. リリース用のworktreeとブランチを削除します。

RCでは、`X.Y.Z-rc.N` のバージョンで同じ手順を使います。GitHubのプレリリースだけが作られ、Homebrew、npm、crates.ioには公開されません。`main` にマージする前の変更をRCで検証する場合は、そのブランチから作ったworktreeでバージョンを変え、そのコミットにタグを付けます。タグだけをpushし、RCのバージョンは `main` にマージしません。

ランナーの不足などでジョブが失敗した場合は、失敗したジョブだけを再実行します。

```bash
gh run rerun <run-id> --failed
```

## 配布ファイル

バージョンはReleaseのタグで指定します。アセット名は `artifact-cli-<target>.tar.gz`（Windowsは `.zip`）で、バージョンは含みません。各アーカイブには実行ファイル、`README.md`、`LICENSE`、`THIRD-PARTY-LICENSES.md`、`docs/`、`examples/hello/` が入ります。tar.gzを展開すると同名のディレクトリができ、ZIPにはルートに実行ファイルが入ります。

`artifact-cli-installer.sh` はmacOS・Linux用、`artifact-cli-installer.ps1` はWindows用です。実行すると対象アーカイブを取得し、`artifact` を利用者の環境へインストールします。

### SHA-256の確認

対象アーカイブと対応する `.sha256` ファイルを同じディレクトリに保存します。全アーカイブとnpmパッケージを取得した場合は、まとめて `sha256.sum` で照合できます。

```bash
grep -v '^$' artifact-cli-x86_64-apple-darwin.tar.gz.sha256 | shasum -a 256 -c
grep -v '^$' sha256.sum | shasum -a 256 -c
```

Windowsでは `Get-FileHash -Algorithm SHA256 .\artifact-cli-x86_64-pc-windows-msvc.zip` の結果を対応する `.sha256` の値と比較します。

### ビルド来歴の確認

公開リポジトリでは、各ターゲットのアーカイブと対応する `.sha256` を `actions/attest` でattestします。非公開リポジトリでは既定でスキップします。対応するGitHub Enterprise Cloud契約がある場合は、従来どおりRepository Variableの `ENABLE_PRIVATE_ATTESTATIONS` を `true` に設定できます。

```bash
gh attestation verify artifact-cli-x86_64-apple-darwin.tar.gz \
  --repo taiga-tech/artifact-cli \
  --signer-workflow taiga-tech/artifact-cli/.github/workflows/release.yml \
  --source-ref refs/tags/vX.Y.Z
```

`--repo` だけでは、リポジトリ内のどのworkflowやrefで作られたattestationも受け入れます。`--signer-workflow` と `--source-ref` で、検証するタグの `release.yml` が作ったものに限定します。

### 更新用の実行ファイル

`dist-workspace.toml` の `install-updater = true` により、Releaseには各ターゲットの更新用の実行ファイル `artifact-cli-<target>-update` が添付されます。シェルとPowerShellのインストーラは、これを `artifact-cli-update` として `artifact` と同じディレクトリに導入します。`artifact update` は、このファイルを実行します。Homebrew、npm、mise、cargoで導入した場合、更新用の実行ファイルは入りません。

更新用の実行ファイルは、distがaxodotdevの [axoupdater](https://github.com/axodotdev/axoupdater) の既製のバイナリを使って作ります。distはこれにチェックサムを付けないため、`release.yml` を手編集して、attestationの対象に加えています。

```bash
gh attestation verify artifact-cli-x86_64-apple-darwin-update \
  --repo taiga-tech/artifact-cli \
  --signer-workflow taiga-tech/artifact-cli/.github/workflows/release.yml \
  --source-ref refs/tags/vX.Y.Z
```

更新の経路で検証される範囲は次のとおりです。

| 段階                                                 | 検証されること                                                  | 検証されないこと                                        |
| ---------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------- |
| インストーラが更新用の実行ファイルを導入する         | なし。チェックサムがないため照合されません                      | 取得したファイルが `release.yml` の作ったものであること |
| 利用者が `gh attestation verify` を実行する          | タグの `release.yml` が作ったファイルであること                 | distがビルド時に取得したaxoupdaterが本物であること      |
| `artifact update`（`artifact-cli-update`）が更新する | なし。最新のインストーラをGitHubのReleaseから取得して実行します | 取得したインストーラとアーカイブのattestation           |

このため、更新の安全性は、GitHubのReleaseのアセットが差し替えられていないことを前提にします。シェルとPowerShellのインストーラによる新規の導入と同じ前提です。

### npmでの導入

npmのパッケージに実行ファイルは入っていません。`postinstall` の `install.js` が、GitHubのReleaseから対象アーカイブをHTTPSで取得して展開します。`postinstall` を無効にして導入した場合は、`artifact` の初回実行時に取得します。

`install.js` はdistが生成します。dist 0.34.0の `install.js` は、取得したアーカイブのチェックサムを照合しません。

| 対象                                 | 検証されること                                                                              | 検証されないこと                                                            |
| ------------------------------------ | ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| npmのパッケージ（`install.js` など） | npmが、レジストリに登録されたハッシュと照合します。CIから公開した版にはprovenanceも付きます | provenance。導入時には検証されないため、`npm audit signatures` で確かめます |
| `install.js` が取得する実行ファイル  | なし                                                                                        | 取得したファイルが `release.yml` の作ったものであること                     |

npmのprovenanceの対象はnpmのパッケージだけで、実行ファイルは含みません。このため、npmでの導入も、GitHubのReleaseのアセットが差し替えられていないことを前提にします。実行ファイルまで検証する場合は、npmを使わずにアーカイブを取得し、「ビルド来歴の確認」の手順で確かめてから導入します。

## 公開後の検証

`.github/workflows/verify-release.yml` は、公開済みのReleaseを利用者と同じ方法で導入して確認します。手動で起動し、検証するタグを指定します。

```bash
gh workflow run verify-release.yml -f tag=vX.Y.Z
gh workflow run verify-release.yml -f tag=vX.Y.Z -f update_to=vA.B.C   # 入れ替え先のリリースを指定する
```

| 実行環境           | ターゲット                   | 導入方法                 |
| ------------------ | ---------------------------- | ------------------------ |
| `ubuntu-24.04`     | `x86_64-unknown-linux-musl`  | シェルのインストーラ     |
| `ubuntu-24.04-arm` | `aarch64-unknown-linux-musl` | シェルのインストーラ     |
| `macos-15`         | `aarch64-apple-darwin`       | シェルのインストーラ     |
| `macos-15-intel`   | `x86_64-apple-darwin`        | シェルのインストーラ     |
| `windows-2025`     | `x86_64-pc-windows-msvc`     | PowerShellのインストーラ |

各ジョブは、アーカイブのSHA-256と、`release.yml` がタグから作ったattestationを `gh attestation verify` で確認し、インストーラで一時ディレクトリに導入します。インストーラはアーカイブを別に取得するため、導入した実行ファイルが検証済みのアーカイブ内のものと同じSHA-256であることを確認します。導入した `artifact --version` がタグのバージョンと一致することも確認します。

Releaseに更新用の実行ファイル（`artifact-cli-<target>-update`）がある場合は、続けて次を確認します。v0.1.0のように更新用の実行ファイルがないReleaseでは、この確認を省きます。

- 更新用の実行ファイルのattestationを、アーカイブと同じ条件で確認します。
- インストーラが `artifact-cli-update` を導入し、その中身がattestationを確認したファイルと同じSHA-256であることを確認します。
- `artifact update --tag <update_to>` で、導入を `update_to`（既定は `v0.1.0`）のリリースに入れ替え、`artifact --version` がそのバージョンになることを確認します。古いリリースを指定できるので、プレリリースが1つだけでも入れ替えを確かめられます。Windowsでは `artifact` が先に終了するため、最大2分待ちます。

ワークフローはリポジトリのコードを取得せず、外部のActionも使いません。workflowの手動起動には、このファイルがデフォルトブランチにある必要があります。`--ref` にブランチを指定すると、そのブランチにあるファイルの内容で実行されます。

## miseから取得する

リリース作成後はmiseのGitHubバックエンドでも取得できます。非公開リポジトリへは、アクセス権があるGitHubアカウントでmiseが参照できる認証を設定します。

```bash
mise use -g github:taiga-tech/artifact-cli@X.Y.Z
artifact --version
```

## 初回配布の手順

1. **公開前の残件を確認する。** リポジトリを公開し、RCで配布を検証します。Homebrewとnpmが取得するアーカイブにはGitHub Releasesへの公開アクセスが必要です。
2. **Homebrew tapとGitHub Appを用意する。** `taiga-tech/homebrew-tap` を公開リポジトリとして作成し、READMEで初期化します。続いて、tapへの書き込みに使うGitHub Appを作ります。 [distのHomebrew設定](https://axodotdev.github.io/cargo-dist/book/installers/homebrew.html) · [actions/create-github-app-token](https://github.com/actions/create-github-app-token)
   - Settings → Developer settings → GitHub Apps → New GitHub App で作成します。WebhookのActiveは外し、Repository permissionsは `Contents: Read and write` だけを付けます。インストール先は自分のアカウントに限定します。
   - Appの画面でPrivate keyを生成し、Install Appで `homebrew-tap` だけにインストールします。
   - 配布元 `taiga-tech/artifact-cli` に、Actions Variable `HOMEBREW_TAP_APP_CLIENT_ID`（AppのClient ID）と、Actions Secret `HOMEBREW_TAP_APP_PRIVATE_KEY`（`.pem` の内容全体）を登録します。登録後、ダウンロードした `.pem` を削除します。
   - 公開ジョブは、実行のたびに `homebrew-tap` の `Contents` だけに書き込める短命のトークンを発行します。tapのデフォルトブランチに `Formula/artifact-cli.rb` をpushできるように、ブランチ保護を設定しないでください。
   - 正式タグの直前に、配布元のActions Variable `ENABLE_HOMEBREW_PUBLISH` を `true` にします。
   - 公開ジョブのトークン発行は、`release.yml` の手編集です。`dist generate` で再生成した場合は、この手順とコミットハッシュ固定を入れ直してください。
3. **npmのTrusted Publishingを設定する。** `@taiga-tech` で `@taiga-tech/artifact-cli` を公開できるアカウントを使います。公開ジョブは、トークンを使わず、OIDCでnpmに認証します。dist 0.34.0の標準テンプレートは `NPM_TOKEN` を使うため、`release.yml` の `publish-npm` を手編集しています。
   - パッケージがnpmにない間は、Trusted Publisherを設定できないと考えられます。初回は、リリースの `artifact-cli-npm-package.tar.gz`（RCなど）を手元から `npm publish --access public --tag next` で公開します。
   - npmのパッケージ設定で、Trusted Publisherに GitHub Actions を選びます。Organization or user は `taiga-tech`、Repository は `artifact-cli`、Workflow filename は `release.yml` です。実際に `npm publish` を実行するジョブではなく、呼び出し元の `release.yml` を登録します。
   - 許可する操作で `npm publish` を選びます。選ばないと `npm stage publish` だけが許可され、公開ジョブが失敗します。
   - 設定から2日以内に最初の公開を成功させます。過ぎると設定が失効するので、正式タグの直前に設定します。
   - 公開ジョブは `id-token: write` 権限を持ち、npm 11.5.1以上を確認してから公開します。Node 24系のnpmがこの条件を満たします。
   - npmは、provenance（ビルド来歴）を自動で付けます。パッケージの `repository.url` はGitHubのリポジトリと一致している必要があります。
   - 設定後は、npmの公開設定で「2要素認証を必須にし、トークンを許可しない」を選べます。 [distのnpm設定](https://axodotdev.github.io/cargo-dist/book/installers/npm.html) · [npmのTrusted Publishing](https://docs.npmjs.com/trusted-publishers/) · [npmのトークン仕様](https://docs.npmjs.com/about-access-tokens/#direct-publishing-is-being-deprecated)
   - Trusted Publisherを登録したら、正式タグの直前に、配布元のActions Variable `ENABLE_NPM_PUBLISH` を `true` にします。
4. **crates.ioへ初回公開する。** Trusted Publisherは、パッケージがcrates.ioにないと登録できません。このため、初回だけは手元から公開します。RCで初回公開すると、最初の正式版からCIで公開できます。
   - パッケージ名の空きを確認します。`Cargo.toml` に `publish = false` がある場合は外します。
   - 公開するバージョンのタグをpushし、GitHubのReleaseができたことを確かめます。cargo-binstallが、同じバージョンのReleaseのアーカイブを使うためです。
   - crates.ioのアカウントのメールアドレスを確認し、Account Settings → API Tokensで初回用のトークンを作ります。期限は短くし、Scopesは `publish-new`、Cratesは `artifact-cli` に限定します。
   - 元のリポジトリは切り替えず、タグのworktreeから公開します。元のリポジトリで実行すると、チェックアウト中の別のバージョンを公開するおそれがあります。トークンが履歴に残らないように、別のターミナルで実行します。

     ```bash
     git fetch --tags
     git worktree add --detach ../artifact-cli-publish vX.Y.Z-rc.N
     cd ../artifact-cli-publish
     git describe --tags --exact-match   # タグ名が表示されることを確かめる
     cargo publish --locked --dry-run    # 表示されるバージョンを確かめる
     read -rs CARGO_REGISTRY_TOKEN && export CARGO_REGISTRY_TOKEN
     cargo publish --locked
     unset CARGO_REGISTRY_TOKEN
     ```

   - 公開は取り消せません。yankしても、同じバージョンは再公開できません。Cargoは、未コミットの変更があると公開を止めます。
   - 初回用のトークンはCIのSecretに登録せず、公開後すぐに失効させます。worktreeは `git worktree remove` で削除します。 [Cargo Bookの公開手順](https://doc.rust-lang.org/cargo/reference/publishing.html) · [crates.ioの初回公開とTrusted Publishing](https://blog.rust-lang.org/2025/07/11/crates-io-development-update-2025-07/#trusted-publishing)
5. **crates.ioのCI公開を有効にする。** crates.ioのパッケージ設定でTrusted Publisherに所有者 `taiga-tech`、リポジトリ `artifact-cli`、呼び出し元ワークフロー `release.yml` を登録し、配布元のActions Variable `ENABLE_CRATES_IO_PUBLISH` を `true` にします。以降は、正式版のタグをpushすると `publish-crates.yml` が実行され、OIDCで取得した一時トークンで公開します。手元からの公開は不要です。 [crates.ioのTrusted Publishing](https://crates.io/docs/trusted-publishing) · [GitHubの再利用ワークフローとOIDC](https://docs.github.com/en/actions/how-tos/secure-your-work/security-harden-deployments/oidc-with-reusable-workflows)
6. **cargo-binstallからの導入を確認する。** crates.io上のcrateと同じバージョンのGitHub Releaseを用意してから、クリーンな環境で `cargo binstall artifact-cli` と `artifact --version` を確認します。Linuxのmuslアセットを直接確認する場合は、x64なら `--target x86_64-unknown-linux-musl`、arm64なら `--target aarch64-unknown-linux-musl` を指定できます。 [cargo-binstallのメタデータ仕様](https://github.com/cargo-bins/cargo-binstall/blob/main/SUPPORT.md)

## リリースワークフローの更新

`allow-dirty = ["ci"]` で、生成後に適用したプロジェクト固有の検査とActionの固定を許可しています。テンプレートを比較する際は、作業ツリーの一時コピーで `allow-dirty` を外し、`mise exec -- dist generate --mode ci` を実行します。生成したファイルとの差分を確認し、設定の変更に対応する箇所を `release.yml` に反映します。タグ・同梱物の検査、各ターゲットのテスト、attestationの条件、配布前の検証、Release作成の保護、正式版の公開ジョブとその起動条件を引き継ぎます。外部Actionの参照を追加・変更したら、コミットSHAに固定して検査します。

```bash
mise exec -- pinact run .github/workflows/release.yml
mise run actions:check
```
