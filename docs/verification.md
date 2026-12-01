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

## 2026年12月1日：#2 共通基盤

| 検査 | 結果 |
| --- | --- |
| `mise run check`（fmt、clippy、`cargo test --locked`） | macOS（Darwin 25.6.0）、Rust 1.100.1で成功 |
| deployの `attempt_id`・`resend`・`replayed`、エラー分類、終了コード5・6 | ダミー応答による自動テストで確認 |
| `attempt_id`・`resend` の実環境での動作 | 下表のとおり確認 |

実環境での確認は、このために作った検証用Artifactを1つだけ使いました。確認後にそのArtifactを `delete --yes` で削除し、`info` が `404` を返すことを確かめています。既存のArtifactには触れていません。

| 手順 | 結果 |
| --- | --- |
| `create`（`attempt_id` 付き） | 受け付けられ、`replayed: false` |
| ファイルを変えて `push`（試行A） | 新しいバージョンV2 |
| 試行Aを `--resend-attempt` と最初の基準バージョンで再送（V2がライブ） | `replayed: true` でV2が返った。履歴は2件のままで、ハッシュが一致したため基準をV2に進めた |
| ファイルを変え、未使用の `attempt_id` で `--resend-attempt` | 通常の更新として反映され、`replayed: false` でV3 |
| 試行AをV3がライブの状態で再送 | `409 version_conflict`（終了コード4）。何も反映されず、履歴は3件のまま |
| 試行B（V3を作った試行）を、ローカルのファイルを変えた状態で再送 | サービスは本文が違っても `replayed: true` でV3を返した。CLIはハッシュの不一致を検出し、`replay_differs`、`local_state_saved: false`。基準はV3のまま、履歴は3件のまま |

この結果から、次の2点が分かりました。

- サービスが再送を `replayed` として扱うのは、その試行で作られたバージョンがライブである間だけでした。それより新しいバージョンがあると、`baseVersion` の確認によって競合になります。
- サービスは再送の本文が最初の送信と同じかを確かめません。そのため、CLI側でのハッシュの照合が必要です。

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
