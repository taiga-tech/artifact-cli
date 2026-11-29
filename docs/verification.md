# 検証手順と確認範囲

## 2026年11月30日の実行結果

開発環境はLinux x86_64、Rust 1.100.1です。作成時の検査では次の結果を確認しました。

| 検査 | 結果 |
| --- | --- |
| `cargo fmt --all -- --check` | 成功 |
| `cargo clippy --locked --all-targets -- -D warnings` | 成功 |
| `cargo test --locked` | 74件成功、失敗0件 |
| `cargo build --release --locked` | Linux x86_64で成功 |
| `cargo audit` | 検出した脆弱性0件、警告0件 |
| `cargo deny check` | advisories・licenses・sources・bansが成功。複数バージョンの警告3件 |
| リリースバイナリのサンプル検査 | `create --dry-run`が成功。2ファイル、元データ1,073 bytes、送信JSON1,278 bytes |

RustSecデータベースの参照コミットは `ea5dfbd1213db9152043a034f2838f9cbf7a2585` です。検査ツールは `cargo-audit 0.23.0` と `cargo-deny 0.22.2` を使いました。

`cargo deny` の警告は `base64`、`getrandom`、`windows-sys` の複数バージョンが依存関係に含まれることを示します。検査は脆弱性や禁止ライセンスを報告していません。依存関係は `Cargo.lock` に固定しています。

## ソースコードの検査

利用者は `Cargo.toml` と `mise.toml` があるディレクトリで次のコマンドを実行できます。

```bash
mise install
mise run check
mise run audit
mise run deny
mise run release
```

`mise run check` は次の3つを実行します。

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

`mise run release` は `cargo build --release --locked` を実行します。`mise run audit` と `mise run deny` は固定バージョンの検査ツールを使います。検査結果は取得したRustSecデータベースに依存するため、利用者は実行時の出力も確認します。

## ローカルテストの対象

テストは仮の認証情報とローカルHTTPサーバーを使用します。テストは実際のClaudeアカウント、ブラウザでのログイン、Anthropicへの書き込みを行いません。

| 対象 | 確認内容 |
| --- | --- |
| 認証 | 読み取り専用、期限、認証情報の秘匿、不正な形式、アクセス権限 |
| HTTP | リクエスト形式、リダイレクト拒否、エラー処理、認証情報を送るホストの分離 |
| ファイル | パス、容量、manifestの完全性、サイズ・SHA-256、バイナリの保持 |
| 更新 | バージョン競合、配信ファイルの置換、変更中の入力の扱い |
| 設定 | Artifact IDと入力パスの対応、同期状態、ローカル保存失敗 |
| CLI | 引数、終了コード、JSON、通信しない試行処理 |

テストの件数と成否は `cargo test --locked` の結果に表示されます。GitHub ActionsはLinux・Intel Mac・Windowsでこれらの検査を実行する設定です。

## 配布処理の確認

作成時、ワークフローのYAML構造とシェル構文を確認しました。また、配布処理に書かれたPythonコードを仮バイナリで実行し、5種類のターゲットについて次の項目を確認しました。

- アーカイブ名と拡張子
- 実行ファイル、文書、サンプルの格納場所
- READMEから参照する文書とサンプルの相対パス
- アーカイブごとのSHA-256
- 5アーカイブをまとめた `SHA256SUMS`

GitHub Actionsの実行や実際のGitHub Release作成は、このローカル確認には含まれません。

## この環境では確認していない内容

- 実際のClaudeアカウントでのAPI接続とArtifactの作成・更新
- 実際のmacOS Keychainへのアクセス
- macOS・Windows上での実行
- Linux ARM64・Mac ARM64向けのビルドと実行
- GitHub Actions上のビルド、attestation、Release作成

これらの実行環境やアカウントを利用した試験は、ローカルHTTPサーバーのテストとは別の確認です。

## 利用者の環境で接続を確認する

利用者は、ログイン済みのClaude Codeと同じアカウント・設定を選んで実行します。

```bash
artifact doctor
artifact doctor --online
artifact list
```

`doctor --online` と `list` は読み取り処理です。利用者が更新対象を決めた後、`pull`、編集、`push --dry-run`、`push` の順で使用できます。`create --dry-run` と `push --dry-run` はサーバーへ接続しないため、認証や配信先の状態を検証しません。
