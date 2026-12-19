# 検証手順と確認範囲

## 2026年11月30日の実行結果

開発環境はLinux x86_64、Rust 1.100.1です。作成時の検査では次の結果を確認しました。

| 検査                                                 | 結果                                                                          |
| ---------------------------------------------------- | ----------------------------------------------------------------------------- |
| `cargo fmt --all -- --check`                         | 成功                                                                          |
| `cargo clippy --locked --all-targets -- -D warnings` | 成功                                                                          |
| `cargo test --locked`                                | 74件成功、失敗0件                                                             |
| `cargo build --release --locked`                     | Linux x86_64で成功                                                            |
| `cargo audit`                                        | 検出した脆弱性0件、警告0件                                                    |
| `cargo deny check`                                   | advisories・licenses・sources・bansが成功。複数バージョンの警告3件            |
| リリースバイナリのサンプル検査                       | `create --dry-run`が成功。2ファイル、元データ1,073 bytes、送信JSON1,278 bytes |

RustSecデータベースの参照コミットは `ea5dfbd1213db9152043a034f2838f9cbf7a2585` です。検査ツールは `cargo-audit 0.23.0` と `cargo-deny 0.22.2` を使いました。

`cargo deny` の警告は `base64`、`getrandom`、`windows-sys` の複数バージョンが依存関係に含まれることを示します。検査は脆弱性や禁止ライセンスを報告していません。依存関係は `Cargo.lock` に固定しています。

## 2026年12月1日：#2 共通基盤

| 検査                                                                    | 結果                                       |
| ----------------------------------------------------------------------- | ------------------------------------------ |
| `mise run check`（fmt、clippy、`cargo test --locked`）                  | macOS（Darwin 25.6.0）、Rust 1.100.1で成功 |
| deployの `attempt_id`・`resend`・`replayed`、エラー分類、終了コード5・6 | ダミー応答による自動テストで確認           |
| `attempt_id`・`resend` の実環境での動作                                 | 下表のとおり確認                           |

実環境での確認は、このために作った検証用Artifactを1つだけ使いました。確認後にそのArtifactを `delete --yes` で削除し、`info` が `404` を返すことを確かめています。既存のArtifactには触れていません。

| 手順                                                                  | 結果                                                                                                                                                                 |
| --------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `create`（`attempt_id` 付き）                                         | 受け付けられ、`replayed: false`                                                                                                                                      |
| ファイルを変えて `push`（試行A）                                      | 新しいバージョンV2                                                                                                                                                   |
| 試行Aを `--resend-attempt` と最初の基準バージョンで再送（V2がライブ） | `replayed: true` でV2が返った。履歴は2件のままで、ハッシュが一致したため基準をV2に進めた                                                                             |
| ファイルを変え、未使用の `attempt_id` で `--resend-attempt`           | 通常の更新として反映され、`replayed: false` でV3                                                                                                                     |
| 試行AをV3がライブの状態で再送                                         | `409 version_conflict`（終了コード4）。何も反映されず、履歴は3件のまま                                                                                               |
| 試行B（V3を作った試行）を、ローカルのファイルを変えた状態で再送       | サービスは本文が違っても `replayed: true` でV3を返した。CLIはハッシュの不一致を検出し、`replay_differs`、`local_state_saved: false`。基準はV3のまま、履歴は3件のまま |

この結果から、次の2点が分かりました。

- サービスが再送を `replayed` として扱うのは、その試行で作られたバージョンがライブである間だけでした。それより新しいバージョンがあると、`baseVersion` の確認によって競合になります。
- サービスは再送の本文が最初の送信と同じかを確かめません。そのため、CLI側でのハッシュの照合が必要です。

この表はサービスの動作の記録です。その後、CLIは送信前に試行ごとの記録を書き、`--resend-attempt` を記録と照合するようになりました。今のCLIでは、結果が確定した試行Aの再送、未使用の `attempt_id` での再送、ファイルを変えた試行Bの再送は、どれも何も送らずに `invalid_input` で止まります。

## 2026年12月2日：#3 Artifact本体・履歴・共有

`mise run check` は成功しました（テスト121件）。

読み取りは既存のArtifactで行いました。書き込みは、この確認のために作ったArtifactだけで行い、最後に `delete --yes` で削除しました。削除後に `info` が `404` を返すことも確かめています。

| 手順                                                    | 結果                                                                                                                                                           |
| ------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `list --scope mine --limit 2`、続けて `--page-token`    | 2件ずつ返った。`next_page_token` で続きのページを取得でき、ページ間で重複はなかった                                                                            |
| `list --scope shared` / `all`、`list --pinned`          | `shared` は共有されたArtifactだけを返した。`--pinned` は0件（ピン留めなし）                                                                                    |
| 既定の `list`（従来の一覧）とページ送り付きの一覧の比較 | どちらも同じ39件（chat 19、code 12、cowork 6、design 1、不明 1）。ページ送り付きの一覧は `source_surface` などを返さなかったため、既定は従来の一覧のままにした |
| `info`（既存のArtifact）                                | `access` に `public: false`、`contract`、`capabilities` の名前一覧が入った                                                                                     |
| `share`（既存のArtifact）                               | メンバーの一覧、`viewers_enabled`、`commenters_enabled`、`org_read_level`、`write_mode`、`owner_account` を表示した                                            |
| `rename`（検証用）                                      | 新しいバージョンになり、`info` と `history` に新しいタイトルが出た。以前のプロジェクトからの `push` は `version_conflict` で止まった                           |
| `pin` → `list --pinned` → `unpin`                       | ピン留めすると一覧に現れ、解除すると消えた                                                                                                                     |
| `share --mode private --yes`                            | 成功した                                                                                                                                                       |
| `share --mode org --yes`                                | この検証アカウントでは `org` を割り当てられないため、CLIはPATCHを送る前に拒否した（既存の動作）                                                                |
| `share --remove <共有していないUUID> --yes`             | `changed: false`。PATCHは送らなかった                                                                                                                          |
| `share --add`、実際に共有している人への `--remove`      | **未確認**。理由：他の人のアカウントUUIDが必要なため                                                                                                           |

`share --add` は次の手順で確認します。

1. 検証用Artifactを1つ作る。
2. 同じ組織の協力者のアカウントUUIDで `share <ID> --add <UUID> --yes` を実行する。協力者のUUIDは、その人のコメントの `author.account` などで確かめる。
3. `share <ID>` で、`users` と `commenters` に追加されたことを確かめる。
4. `share <ID> --remove <UUID> --yes` を実行し、削除されたことを確かめる。
5. 検証用Artifactを削除する。
6. 手順3と4で、変更後の `viewers` と `commenters` の形を記録する。`--access view` で追加した人が `commenters` に残らないこと、`--access comment` で追加した人が `viewers` に残らないことを確かめられたら、`applied`（`src/api/sharing/change.rs`）が権限の種類も見るように直す。

2026-12-06 時点の事後確認（`applied`）は、追加した人が `read.users` にいることと、削除した人がどの一覧にもいないことだけを見ます。`--access` の種類（`viewers` か `commenters` か）は見ません。協力者のアカウントUUIDがなく、変更後の読み出しの形を実機で確かめられないため、厳しくすると成功した変更を失敗と表示するおそれがあります。上の手順6を実施するまで、この確認は緩いままにします。

## 2026年12月6日：未確認項目の再評価（#14）

CLIの通常のコマンドだけで確かめられる項目と、できない項目を分けました。実環境へ書き込む操作はしていません。

| 項目                                                                                                 | 状況                             | 理由と確認手順                                                                                                                                                                                                                              |
| ---------------------------------------------------------------------------------------------------- | -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `share --add`、実際に共有している人への `--remove`、`--access` の種類の事後確認                      | 未確認                           | 同じ組織の協力者のアカウントUUIDが必要。手順は上の `share --add` の節（手順6まで）                                                                                                                                                          |
| 普通のスレッドへの返信、`comments reply` の成功と `--id` の再送                                      | 未確認                           | 他の人のコメントと、claude.ai で「Send to Claude」したスレッドが必要。手順は `comments` の節                                                                                                                                                |
| 型が管理するファイルのコピー、HTML・XMLのコピー、`file patch` で型が管理するパスを指定したときの応答 | 未確認                           | CLIは、サービスに送る前に拒否する（`type_file_locked` など）。サービスの応答を見るには、CLIを通さない直接のリクエストが必要で、認証情報を扱うため行わない。確認するなら、拒否の判定を外した確認用ビルドで、型付きの検証用Artifactだけに送る |
| 組織をまたぐコピー                                                                                   | 未確認                           | 別の組織のアカウントが必要。CLIは `cross_org_ok` を送らない                                                                                                                                                                                 |
| 予約だけして使わなかったArtifact ID                                                                  | 未確認                           | 予約は、16 MiBを超える `create` のステージング経路でだけ起きる。途中で失敗させる再現（`upload` の直前で止める）に、通信を途中で止める環境が必要                                                                                             |
| 通信障害による `outcome_unknown`                                                                     | 未確認（ダミー応答のテストのみ） | 通信を送信後に遮断できる環境が必要。テストは `src/commands/sync/tests/resend.rs` と `src/api/tests/incomplete.rs`                                                                                                                           |

## 2026年12月2日：#4 型の詳細と実行環境の仕様

`mise run check` は成功しました（テスト131件）。

| 手順                                                                  | 結果                                                                                            |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `contract`                                                            | `0.2.99` に解決した。15個の機能名と `core`、`claude: true` が返った                             |
| `contract 0.2.99 --prompt` / `--defs db` / `--defs`                   | 説明文（約18,000文字）と型定義をテキストで取得した。`--defs` は `claude` とすべての機能を返した |
| `types show Slides`                                                   | `release`、`url`、41個のファイルの一覧を返した                                                  |
| `types read Slides SKILL.md`                                          | 本文を返した（`truncated: false`）                                                              |
| `types instances Slides --scope mine --limit 5`                       | 5件を返した                                                                                     |
| `create --capability db --capability user`（検証用）                  | `access.capabilities` が `db`・`user`、contractは `0.2.99` になった                             |
| フラグなしで `push`                                                   | 宣言は `db`・`user` のまま残った                                                                |
| `push --clear-capabilities`                                           | 宣言が消えた（`access.capabilities` が返らなくなった）                                          |
| `delete --yes`                                                        | 削除後、`info` は `404` を返した                                                                |
| 2つ目の検証用Artifactを `db`・`user` で作成し、`push --capability db` | 宣言は `db` だけになった（置き換え）                                                            |
| 続けて `push --contract 0.2.99` だけ                                  | 宣言は `db` のまま変わらなかった                                                                |
| 2つ目の検証用Artifactを `delete --yes`                                | 削除後、`info` は `404` を返した                                                                |

`watch` が宣言を送らないことは、構造上の保証だけです（`watch` は宣言を持たない更新処理を使います）。`watch` はカレントディレクトリを使うので、並列に動くテストでは扱いにくく、送信内容を検査するテストはありません。

読み取りは既存の型だけで行いました。書き込みは、この確認のために作ったArtifactだけで行いました。

## 2026年12月2日：#5 コメントと利用者情報

`mise run check` は成功しました（テスト143件）。

| 手順                                                                                              | 結果                                                                                                                             |
| ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| 既存のArtifact15件で `comments list --all`                                                        | すべて成功した。スレッドはなかった                                                                                               |
| 検証用Artifactを `--capability user` で作成し、利用者がコメントを書いて「Send to Claude」を押した | 約9秒後に claude.ai のClaudeが返信した（「Send to Claude」の仕様どおり）。`answered: true`、`awaiting_claude: false`             |
| `comments reply`（`--id` なし）                                                                   | 送らずに `summon_already_answered` を返した                                                                                      |
| 返信を送った場合                                                                                  | サービスは `409 summon_already_answered` で拒否した（修正前のCLIは `version_conflict` と誤って表示していたため、分類を追加した） |
| 利用者が2つ目のスレッドで再び「Send to Claude」を押した                                           | 約7秒後に claude.ai のClaudeが返信し、CLIから返信する前に回答済みになった                                                        |
| `comments resolve`（2スレッド）                                                                   | 両方とも解決済みになり、`resolved_at`・`resolved_by` が付いた                                                                    |
| `profiles`（`user` を宣言）                                                                       | `profiles: {}`（知らないIDは含まれない）                                                                                         |
| `push --clear-capabilities` の後の `profiles`                                                     | `capability_not_declared`                                                                                                        |
| `delete --yes`                                                                                    | 削除後、`info` は `404` を返した                                                                                                 |

**未確認**：「Send to Claude」されていない普通のスレッドへの返信。CLIは送る前に止める（`invalid_input`）ため、サービスが本当に拒否するか（`403 Claude is not activated on this thread` と想定）は試していません。優先度が低いので、ほかの未確認項目とまとめて確認します。確認するには、次の手順を行います。

1. 検証用Artifactに、利用者が普通のコメントを書く（「Send to Claude」は押さない）。
2. CLIの事前チェックを一時的に外して返信を送り、応答を記録する。確認後は変更を元に戻す。
3. 拒否された場合は、事前チェックを「実環境で確認済み」と記録する。返信できた場合は、普通のスレッドにも返信できるようにCLIを直す。
4. 検証用Artifactを削除する。

**未確認**：返信が成功した場合の応答と、同じ `--id` での `replayed`。理由：「Send to Claude」は claude.ai のClaudeに依頼を渡す仕様のため、CLIより先に claude.ai のClaudeが答え、スレッドが回答済みになったため。確認するには、claude.ai のClaudeより先にCLIから返信できた場合に、次の手順を行います。

1. 検証用Artifactでコメントを書き、「Send to Claude」を押す。
2. すぐに `comments list --awaiting` でスレッドを確かめる。
3. `comments reply <ID> <THREAD> <本文> --id <UUID>` で返信する。
4. 同じ `--id` で再実行し、`replayed: true` を確かめる。
5. 検証用Artifactを削除する。

## 2026年12月2日：#6 アップロード済みデータ

`mise run check` は成功しました（テスト156件）。

| 手順                                                                    | 結果                                                                                                                                                          |
| ----------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 既存のArtifact8件で `assets list`                                       | 5件は一覧と `usage` を返した。`assets` を宣言していない3件は `403 capability_disabled` を返した（`capability_not_declared` に分類を追加した）                 |
| 検証用Artifact（`--capability assets`）に png と svg を `assets upload` | png は同じ `sha256` で保存された。svg は書き換えられて `sha256` が変わり、修正前のCLIは成功を失敗と表示した（SVGは `sanitized: true` として扱うよう修正した） |
| `assets get --output`                                                   | png は元のファイルとバイト単位で一致した。svg は一覧の `sha256` と一致した                                                                                    |
| もう1つの検証用Artifactへ `assets copy`                                 | 新しいIDで `from_id` 付きのデータができた                                                                                                                     |
| `assets delete --yes`（svg 2件）                                        | 両方 `deleted: true` になり、一覧から消えた                                                                                                                   |
| 検証用Artifact2つを `delete --yes`                                      | どちらも削除後、`info` は `404` を返した                                                                                                                      |

## 2026年12月2日：#7 DB

`mise run check` は成功しました（テスト168件）。

| 手順                                                                | 結果                                                                      |
| ------------------------------------------------------------------- | ------------------------------------------------------------------------- |
| 既存のArtifactで `db whoami` / `db list`                            | `db` を宣言していないため、`capability_not_declared` になった（読むだけ） |
| 検証用Artifact（`--capability db --capability user`）で `db whoami` | `u_` で始まるIDを返した                                                   |
| `db set`（新規）→ `db get`                                          | バージョン1で作成され、データを返した                                     |
| 既存の文書に `--if-version` なしで `db set`                         | `version_conflict`（何も書き込まれなかった）                              |
| `db update --if-version 99`（古い値）                               | `version_conflict`                                                        |
| `db update --if-version <正しい値>`                                 | 成功し、バージョンが進んだ                                                |
| `db batch`（set 2件と update 1件）                                  | 3件の `version` を返した                                                  |
| `db list --limit 2`、`--all`                                        | 2件と `next_cursor` を返した。`--all` では3件すべてを返した               |
| `db query --where done == false --order-by n:desc`                  | 条件に合う文書だけを返した                                                |
| `db edit`                                                           | 文字列の一部が置き換わった                                                |
| `data/users/me` への `set` と `get`                                 | `me` が自分のIDに置き換わり、読み書きできた                               |
| `db get --as-level view`                                            | 応答した                                                                  |
| `db delete --if-version`                                            | 削除され、`get` は `exists: false` を返した                               |
| 検証用Artifactを `delete --yes`                                     | 削除後、`info` は `404` を返した                                          |

## ソースコードの検査

利用者は `Cargo.toml` と `mise.toml` があるディレクトリで次のコマンドを実行できます。

```bash
mise install
mise run check
mise run audit
mise run deny
mise run release
```

`mise run check` は `depends` で次のタスクを実行します。

- `format:md:check` で Markdown の整形状態を確認する
- `format:rust:check` で `cargo fmt --all -- --check` を実行する
- `lint` で `cargo clippy --locked --all-targets -- -D warnings` を実行する
- `test` で `cargo test --locked` を実行する

`mise run check` はファイルを書き換えません。整形するには `mise run format` を実行します。`mise run release` は `cargo build --release --locked` を実行します。`mise run audit` と `mise run deny` は固定バージョンの検査ツールを使います。検査結果は取得したRustSecデータベースに依存するため、利用者は実行時の出力も確認します。

## ローカルテストの対象

テストは仮の認証情報とローカルHTTPサーバーを使用します。テストは実際のClaudeアカウント、ブラウザでのログイン、Anthropicへの書き込みを行いません。

| 対象     | 確認内容                                                                 |
| -------- | ------------------------------------------------------------------------ |
| 認証     | 読み取り専用、期限、認証情報の秘匿、不正な形式、アクセス権限             |
| HTTP     | リクエスト形式、リダイレクト拒否、エラー処理、認証情報を送るホストの分離 |
| ファイル | パス、容量、manifestの完全性、サイズ・SHA-256、バイナリの保持            |
| 更新     | バージョン競合、配信ファイルの置換、変更中の入力の扱い                   |
| 設定     | Artifact IDと入力パスの対応、同期状態、ローカル保存失敗                  |
| CLI      | 引数、終了コード、JSON、通信しない試行処理                               |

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

## 2026年12月2日：#8 ファイル単位のpatchと直接編集

| 検査                                                                                         | 結果                                                                           |
| -------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------ |
| `mise run check`                                                                             | macOS（Darwin 25.6.0）、Rust 1.100.1で成功                                     |
| 更新条件、title/favicon、`null` 削除、分割の連鎖、途中停止、型ファイルの拒否、出力の新規作成 | ダミー応答による自動テストで確認（`tests_file_cmd.rs`、`tests_file_split.rs`） |

表のテストファイル名は確認当時のものです。現在は `src/commands/file/tests/` の `cmd.rs` と `split.rs` です。

実環境での確認は、このために作った検証用Artifactを2つ（通常1つ、型付き1つ）だけ使い、確認後に `delete --yes` で削除して `info` が `404` を返すことを確かめました。既存のArtifactには触れていません。

| 手順                                                                | 結果                                                   |
| ------------------------------------------------------------------- | ------------------------------------------------------ |
| `file list`                                                         | 版、パス、サイズ、`sha256`、`type_managed` を取得      |
| `title`・`favicon` なしのpatch                                      | `400`（何も反映されず）                                |
| `title`・`favicon` 付きの `--put` と `--delete`                     | 反映。送らなかったファイルは残り、タイトルは変わらない |
| 古い `--base-version` のpatch                                       | `version_conflict`（終了コード4）                      |
| `file replace`（`--dry-run`、本番）、`file get`、`--output` の2回目 | 反映・読み取りできた。既存の出力先は拒否               |
| `index.html` の削除                                                 | `422`                                                  |
| 300ファイルの追加（`--split` なしは送らず拒否、あり）               | 2回に分けて反映され、合計303ファイル                   |
| 型付きArtifact：型のファイルへの `--put`、自身のパスへの `--put`    | 前者はCLIが送る前に拒否、後者は反映                    |

確認していない項目：型が管理するパスへのpatchを、サービスが拒否するかどうか（CLIが事前に拒否するため送っていません）。ネットワーク障害による `outcome_unknown` は、ダミー応答でだけ確認しました。

Codexによるレビューを2回受けて修正したあと、最終版のバイナリで検証用Artifactをもう1つ作り、`file patch --dry-run`（`live_version`・`would_conflict`）、`file patch`、古い基準での `--dry-run`（`would_conflict: true`）、`file replace`、`file get` を確かめて削除しました（`info` は `404`）。

`file get --output` は、出力先の親ディレクトリがシンボリックリンクの場合、そのリンク先に新しいファイルを作ります。`pull` の保存先と同じ扱いで、最後の要素だけが既存のファイルやリンクを拒否します。

## 2026年12月2日：#9 大きな送信とコピー

| 検査                                                                                                  | 結果                                                                                                                |
| ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `mise run check`                                                                                      | macOS（Darwin 25.6.0）、Rust 1.100.1で成功                                                                          |
| 経路の選択、prepare・uploadの検証、途中失敗、`push --resend-attempt` での預け直し、コピーの検証と拒否 | ダミー応答による自動テストで確認（`tests_staged.rs`、`tests_staged_create.rs`、`tests_file_copy.rs`、`staging.rs`） |

表のテストファイル名は確認当時のものです。現在は順に `src/commands/sync/tests/staged.rs`、`src/commands/sync/tests/staged_create.rs`、`src/commands/file/tests/copy.rs`、`src/api/publish/staging.rs` です。

実環境では、検証用Artifactを5つだけ使い、確認後にすべて `delete --yes` で削除して `info` が `404` を返すことを確かめました。既存のArtifactには触れていません。形式の調査（[protocol.md](protocol.md#ファイルを先に預ける経路prepare・upload)）に3つ、最終版のCLIの確認に2つを使いました。

| 手順（最終版のCLI）                                                           | 結果                                                                               |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| `create --dry-run`（約33 MiB）                                                | `route: staged`、通信なし                                                          |
| `create`（17 MiBのテキスト、14 MiBのPNG）                                     | 経路を使って作成。一覧のサイズとハッシュがローカルと一致                           |
| `push`（大きなファイルを変更、`index.html` だけを変更）                       | どちらも反映                                                                       |
| `file patch --put`（17 MiBのPNG）                                             | 反映。19 MiBのファイルはCLIが読み取る前に拒否（18 MiB上限）                        |
| `file patch --copy-from --copy`（14 MiBのPNGと18 MiBのテキスト）、`--dry-run` | 反映。コピー先のサイズ・ハッシュ・種類がコピー元と一致。`--dry-run` は何も送らない |
| `--copy index.html=…`                                                         | CLIが拒否                                                                          |

確認していない項目：`push --resend-attempt` をサービス上で通すこと（ダミー応答のみ）、`rollback` が経路を通ること（`push` と同じ計画と預け入れを使いますが、自動テストも実環境も通していません）、通信障害による `outcome_unknown`、予約したまま使わなかったArtifact IDの扱い（プローブで1つ予約し、そのIDでdeployしてから削除したため、未使用のIDは作っていません）。

## 2026年12月3日：#10 最終確認

### 別のエージェントによる実環境の確認

Codexに、`AGENTS.md` と同梱スキルだけを頼りにCLIを操作させました。検証用Artifactを3つ作り（タイトルは `cli-codex-verify-…`）、すべて削除して `info` が `404` を返すことを確かめています。既存のArtifactには触れていません。

| 範囲                                                                                                                                                                       | 結果                                                                                             |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| 小さなArtifactの `file list`・`get`・`replace`（`--dry-run` と本実行）・`patch`（`--put`・`--delete`）、古い基準での競合、`index.html` 削除の拒否、`--output` の上書き拒否 | 文書どおり。競合は終了コード4で、版もファイルも変わらなかった。拒否は通信を禁止した状態でも成立  |
| 17 MiBのテキストと12 MiBのバイナリの `create --dry-run`・`create`・`push`・`file patch --put`                                                                              | `route: staged`。サイズと `sha256` がローカルと一致。dry-runは通信もファイル書き込みもしなかった |
| `file patch --copy-from --copy`（17 MiBのPNGとテキスト）                                                                                                                   | 取得元の版が固定され、`sha256` が一致。`index.html`・HTMLのコピーは拒否                          |
| `--json` の出力、終了コード、エラー表示                                                                                                                                    | 47回すべて標準出力に1行のJSON、標準エラー出力は空。終了コード0・1・2・4が文書の表と一致          |

### ステージング経路の追加確認

検証用Artifactを1つ作って確認し、削除しました（`info` は `404`）。

| 手順                                                             | 結果                                                                                |
| ---------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `create`（13 MiBのバイナリ）→ `push`（`index.html` を変更）      | どちらも `route: staged`                                                            |
| 反映済みの試行を、最初の基準バージョンで `push --resend-attempt` | `route: staged`、`replayed: true`。同じバージョンが返り、履歴は増えなかった         |
| `rollback --to-version V1 --dry-run`                             | `route: staged`、`staged_files: 1`                                                  |
| `rollback --to-version V1`                                       | 新しいバージョンとして反映。`index.html` の内容と大きなファイルのサイズが元に戻った |

### `db edit --idem`（2026-12-06、検証用Artifact1件。確認後に削除し、404を確認）

| 操作                                                           | 結果                                                              |
| -------------------------------------------------------------- | ----------------------------------------------------------------- |
| `db set` で `{"t":"a"}`、`db edit --old a --new 'a!' --idem T` | バージョン2。`t` は `a!`                                          |
| 同じ `--idem T` で同じ編集を再実行                             | 同じバージョン2を返し、文書は変わらなかった                       |
| 同じ `--idem T` で `--new 'a?'`（引数を変更）                  | 引数が違っても、バージョン2を返し、適用されなかった               |
| `--idem` なしで `--old a --new 'a#'`                           | バージョン3。`t` は `a#!`（新しい値は新しい編集として適用された） |

確認していない項目：値の有効期間、`--if-version` が古いときに再送がどう扱われるか。

これで、#9の記録にあった「`push --resend-attempt` と `rollback` が経路を通ること」は実環境で確認できました。確認していない項目は次のとおりです。

- 型が管理するファイル、HTML・XMLのコピー、組織をまたぐコピー（CLIは拒否するか、許可の項目を送りません）。
- 予約だけして使わなかったArtifact IDの扱い。
- 通信障害による `outcome_unknown`（ダミー応答のみ）。
- `share --add`、実際に共有している人への `--remove`、普通のスレッドへの返信（他の人のアカウントなどが必要。手順は上の各節）。
