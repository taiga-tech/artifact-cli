# API対応表

Issue #1 で扱うArtifact関連APIについて、CLIの対応と確認状況をまとめた表です。どれもAnthropicが公開している仕様ではありません。変更される可能性があります。

## 前提

| 項目       | 内容                                                                                                                                                                    |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 表の確認日 | 2026-12-02                                                                                                                                                              |
| 通信先     | 管理APIは `https://api.anthropic.com` に固定する。リダイレクトは追跡しない。ファイルは `https://{UUID}.frame.claudeusercontent.com` から取得し、OAuthトークンは送らない |

### 状態の書き方

| 列                           | 値                                                                                                                                                                |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 仕様                         | `形式未検証`：実アカウントでのリクエストや応答形式の確認記録がない。`実機 YYYY-MM-DD`：実アカウントで形式を確認した                                               |
| 実装                         | `済`：CLIから実行でき、ダミー応答の自動テストがある。`未`：まだ実装していない                                                                                     |
| 実環境（読み取り・書き込み） | 確認した日付、`未確認`、該当なしの `—`、または `未記録`（2026-11-30の作業で使ったが、`protocol.md` や `verification.md` に記録がないもの。#10で確認して記録する） |

書き込みの実環境確認は、確認のために新しく作ったArtifactだけで行い、確認後はそのArtifactだけを削除します。既存のArtifactは編集も削除もしません。

## 再送と競合の共通方針

- 更新（deploy）は、送るたびに `attempt_id` を付けます。CLIが自動で再送することはありません。
- 結果が分からないときは、終了コード5の `outcome_unknown` と `attempt_id` を返します。pushの場合は、利用者が `push --resend-attempt` で同じ試行に `resend=1` を付けて送れます。`create`・`create --type`・`rollback` は送り直しの対象外で、利用者は一覧や履歴で反映されたかを確認します。
- `409 publish_settling`、`429`、`503`（deploy以外）は終了コード6を返し、サービスが返した `Retry-After` も出力します。この場合もCLIは自動で再試行しません。
- 競合（`409`・`412`）は終了コード4を返して止まります。CLIは `force` も、最新バージョンを基準にした送り直しも使いません。

## 対応表

### Artifact本体・ファイル・履歴（#3、#8、#9）

| メソッド         | パス                                       | 主な引数・条件                                                  | 更新・再送の条件                                                                                 | CLI                                                               | 担当     | 仕様                                                      | 実装   | 実環境 読み取り        | 実環境 書き込み                                                        |
| ---------------- | ------------------------------------------ | --------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------- | -------- | --------------------------------------------------------- | ------ | ---------------------- | ---------------------------------------------------------------------- |
| `GET`            | `/api/frame/frames?limit=N`                | 最大1000件。ページ送りなし。`source_surface` などを含む         | —                                                                                                | `list`（既定）。`/artifacts` が使えないときの代わり               | 既存・#3 | 実機 2026-11-30                                           | 済     | 2026-11-30・2026-12-02 | —                                                                      |
| `GET`            | `/api/frame/artifacts`                     | `rel=mine\|shared\|all`、`kind`、`sort`、`limit`、`page_token`  | —                                                                                                | `list --scope --pinned --page-token`                              | #3       | 実機 2026-12-02                                           | 済     | 2026-12-02             | —                                                                      |
| `GET`            | `/api/frame/{id}[?ver=V]`                  | 詳細、ファイル一覧、`assetToken`                                | —                                                                                                | `info`、`pull`、`file list                                        | get      | replace                                                   | patch` | 既存                   | 実機 2026-11-30                                                        | 済  | 2026-11-30 | —   |
| `GET`            | `/api/frame/read/{id}`                     | 公開の有無、contract、capabilities                              | —                                                                                                | `info`（`access`）                                                | #3       | 実機 2026-12-02                                           | 済     | 2026-12-02             | —                                                                      |
| `POST`           | `/api/frame/deploy/direct`                 | `mode=replace`、`slug`、`baseVersion`、`manifest`               | `baseVersion`。`attempt_id`。明示したときだけ `resend=1`                                         | `create`、`push`、`rollback`。再送は `push --resend-attempt` だけ | 既存・#2 | 実機 2026-11-30、`attempt_id`・`resend` は実機 2026-12-01 | 済     | —                      | 2026-12-01（検証用Artifactで確認。[verification.md](verification.md)） |
| `POST`           | `/api/frame/deploy/direct`（`mode=patch`） | `title`・`favicon`（必須）。削除は `null`。`baseVersion` が必須 | `baseVersion` は読み取った版。`attempt_id`。256件・16 MiBを超える変更は `--split` のときだけ分割 | `file replace`、`file patch`。再送なし                            | #8       | 実機 2026-12-02                                           | 済     | —                      | 2026-12-02（検証用Artifactのみ。[verification.md](verification.md)）   |
| `POST`           | `/api/frame/deploy/prepare`                | `{slug?, shas}` → `missing`                                     | 送信前の確認                                                                                     | 未定                                                              | #9       | 形式未検証                                                | 未     | —                      | 未確認                                                                 |
| `POST`           | `/api/frame/upload`                        | 不足しているデータ、他のArtifactからのコピー（`from`）          | —                                                                                                | 未定                                                              | #9       | 形式未検証                                                | 未     | —                      | 未確認                                                                 |
| `GET`            | `/api/frame/versions/{id}`                 | `live`、`history`、各バージョンの `title`・`label`・`note`      | —                                                                                                | `history`                                                         | 既存・#3 | 実機 2026-12-02                                           | 済     | 2026-12-02             | —                                                                      |
| `POST`           | `/api/frame/retitle/{id}`                  | `{"title"}` → `{title, version}`。新しいバージョンになる        | 基準バージョンの条件なし。失敗時は `outcome_unknown`                                             | `rename`                                                          | #3       | 実機 2026-12-02                                           | 済     | —                      | 2026-12-02（検証用Artifactのみ）                                       |
| `POST`・`DELETE` | `/api/frame/favorite/{id}`                 | ピン留め・解除。一覧の `starred` に反映される                   | 失敗時は `outcome_unknown`                                                                       | `pin`、`unpin`                                                    | #3       | 実機 2026-12-02                                           | 済     | —                      | 2026-12-02（検証用Artifactのみ）                                       |
| `DELETE`         | `/api/frame/{id}`                          | —                                                               | `--yes` とIDの明示が必須。失敗時は `outcome_unknown`                                             | `delete`                                                          | 既存・#3 | 実機 2026-12-01                                           | 済     | —                      | 2026-12-01・2026-12-02（検証用Artifactのみ）                           |

### 共有（#3）

| メソッド | パス                   | 主な引数・条件                                                                                                                                    | 更新・再送の条件                                  | CLI                                   | 担当     | 仕様            | 実装 | 実環境 読み取り | 実環境 書き込み                                                                           |
| -------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- | ------------------------------------- | -------- | --------------- | ---- | --------------- | ----------------------------------------------------------------------------------------- |
| `GET`    | `/api/frame/perm/{id}` | 公開範囲、`users`・`viewers`・`commenters`・`editors`、`orgReadLevel`、`write`、`viewersEnabled`・`commentersEnabled`、`owner_account`、`version` | —                                                 | `share`                               | 既存・#3 | 実機 2026-12-02 | 済   | 2026-12-02      | —                                                                                         |
| `PATCH`  | `/api/frame/perm/{id}` | 公開範囲の変更                                                                                                                                    | `If-Match: version`。失敗時は `outcome_unknown`   | `share --mode --yes`、`create`        | 既存・#3 | 実機 2026-12-02 | 済   | —               | 2026-12-02（`private` のみ。この検証アカウントでは `org` を割り当てられない）             |
| `PATCH`  | `/api/frame/perm/{id}` | メンバーと権限（`read.users`、`viewers`、`commenters`。アカウントUUIDで指定）                                                                     | `If-Match: version`。送った後に読み直して確認する | `share --add/--remove --access --yes` | #3       | 形式未検証      | 済   | —               | 未確認（他の人のアカウントUUIDが必要。変更が不要な場合にPATCHを送らないことだけ確認した） |

### 型と実行環境の仕様（#4）

| メソッド         | パス                                                      | 主な引数・条件                                                                                    | 更新・再送の条件                                   | CLI                                                                      | 担当 | 仕様            | 実装 | 実環境 読み取り | 実環境 書き込み                  |
| ---------------- | --------------------------------------------------------- | ------------------------------------------------------------------------------------------------- | -------------------------------------------------- | ------------------------------------------------------------------------ | ---- | --------------- | ---- | --------------- | -------------------------------- |
| `GET`            | `/api/frame/types[?q=TEXT]`                               | —                                                                                                 | —                                                  | `types`                                                                  | 既存 | 実機 2026-11-30 | 済   | 2026-11-30      | —                                |
| `POST`           | `/api/frame/types/{type}/create?idempotency_key=K`        | `{"target_type_version":null,"title"}`                                                            | 同じキーで送ると `replayed`。CLIは自動で再送しない | `create --type`                                                          | 既存 | 実機 2026-11-30 | 済   | —               | 2026-11-30                       |
| `GET`            | `/api/frame/types/{type}`                                 | 詳細。`title`、`description`、`url`、`release.version`、`files`（`path`・`size`・`content_type`） | —                                                  | `types show`                                                             | #4   | 実機 2026-12-02 | 済   | 2026-12-02      | —                                |
| `GET`            | `/api/frame/types/{type}/files/{path}`                    | 付属ファイル。`text`、`truncated`、`chars`、`size_bytes`                                          | —                                                  | `types read`                                                             | #4   | 実機 2026-12-02 | 済   | 2026-12-02      | —                                |
| `GET`            | `/api/frame/types/{type}/instances`                       | `limit`、`rel=mine\|shared` → `instances`（`slug`、`rel`、`title`、`created_at`、`published_at`） | —                                                  | `types instances`                                                        | #4   | 実機 2026-12-02 | 済   | 2026-12-02      | —                                |
| `GET`            | `/api/frame/contract/{latest\|version}[/prompt]`          | `version`、`capabilities`、`core`、`claude`。`/prompt` は本文のテキスト                           | —                                                  | `contract`、`contract --prompt`                                          | #4   | 実機 2026-12-02 | 済   | 2026-12-02      | —                                |
| `GET`            | `/api/frame/contract/{version}/{claude\|capability}.d.ts` | TypeScriptの型定義（テキスト）                                                                    | —                                                  | `contract --defs`                                                        | #4   | 実機 2026-12-02 | 済   | 2026-12-02      | —                                |
| （deployの項目） | `contract`、`capabilities`                                | 送らなければ保存済みの宣言を維持し、`{}` を送ると消える                                           | 利用者が明示したときだけ送る                       | `create`・`push` の `--capability`、`--clear-capabilities`、`--contract` | #4   | 実機 2026-12-02 | 済   | —               | 2026-12-02（検証用Artifactのみ） |

### コメントと利用者情報（#5）

| メソッド | パス                                                | 主な引数・条件                                                                                                                    | 更新・再送の条件                                                                             | CLI                | 担当 | 仕様                        | 実装 | 実環境 読み取り                  | 実環境 書き込み                                                                                                                                                                      |
| -------- | --------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- | ------------------ | ---- | --------------------------- | ---- | -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `GET`    | `/api/frame/comments/{id}?names=1`                  | `threads`（`id`、`anchor`、`comments`、`claude_activated_at`、`resolved_at`、`resolved_by`）、`names`、`viewer`                   | —                                                                                            | `comments list`    | #5   | 実機 2026-12-02             | 済   | 2026-12-02                       | —                                                                                                                                                                                    |
| `POST`   | `/api/frame/comments/{id}/{thread}`                 | `{"id": クライアントUUID, "text", "answers_summon"?}`。Claude名義で表示される。回答済みのスレッドは `409 summon_already_answered` | 同じ `id` で送ると `replayed`（形式未検証）。失敗時は `outcome_unknown` と `--id` での再実行 | `comments reply`   | #5   | 実機 2026-12-02（拒否のみ） | 済   | —                                | 未確認（「Send to Claude」を押すと、claude.ai のClaudeが約7〜9秒後に返信する仕様のため、CLIの返信は `409 summon_already_answered` になった。成功時と `replayed` は確認できていない） |
| `POST`   | `/api/frame/comments/{id}/{thread}/session-resolve` | `{"resolved": true}`                                                                                                              | `claude_activated_at` のあるスレッドだけ。失敗時は `outcome_unknown`                         | `comments resolve` | #5   | 実機 2026-12-02             | 済   | —                                | 2026-12-02（検証用Artifactのみ）                                                                                                                                                     |
| `POST`   | `/api/frame/user/profiles/{id}`                     | `{"ids": [...]}`（1〜64件）→ `profiles`。知らないIDは含まれない                                                                   | `user` を宣言していないと `capability_not_declared`                                          | `profiles`         | #5   | 実機 2026-12-02             | 済   | 2026-12-02（検証用Artifactのみ） | —                                                                                                                                                                                    |

### アップロード済みデータ（#6）

| メソッド | パス                                         | 主な引数・条件                                                                                                        | 更新・再送の条件                                               | CLI             | 担当 | 仕様            | 実装 | 実環境 読み取り                  | 実環境 書き込み                  |
| -------- | -------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | --------------- | ---- | --------------- | ---- | -------------------------------- | -------------------------------- |
| `POST`   | `/api/frame/blob/{id}/agent-list`            | `{"limit","after"?}` → `assets`、`usage`、`next`。`assets` を宣言していないと `403 capability_disabled`               | —                                                              | `assets list`   | #6   | 実機 2026-12-02 | 済   | 2026-12-02                       | —                                |
| `POST`   | `/api/frame/blob/{id}/agent-upload`          | ファイルの生データと `Content-Type` → `opaque_id`、`url`、`size_bytes`、`content_type`、`sha256`。SVGは書き換えられる | 再送しない。失敗時は `outcome_unknown`（`assets list` で確認） | `assets upload` | #6   | 実機 2026-12-02 | 済   | —                                | 2026-12-02（検証用Artifactのみ） |
| `POST`   | `/api/frame/blob/{id}/agent-copy`            | `{"from","ids"}`（1〜10件）→ `assets`（`from_id` と新しい `opaque_id`）                                               | 失敗時は `outcome_unknown`                                     | `assets copy`   | #6   | 実機 2026-12-02 | 済   | —                                | 2026-12-02（検証用Artifactのみ） |
| `POST`   | `/api/frame/blob/{id}/{asset}/agent-delete`  | `{}` → `deleted`                                                                                                      | 対象と `--yes` を明示したときだけ。失敗時は `outcome_unknown`  | `assets delete` | #6   | 実機 2026-12-02 | 済   | —                                | 2026-12-02（検証用Artifactのみ） |
| `GET`    | 配信先 `/_f/{ver}/_blob/{asset}?__frame_t=…` | OAuthは送らない。一覧のサイズとSHA-256で検証する                                                                      | —                                                              | `assets get`    | #6   | 実機 2026-12-02 | 済   | 2026-12-02（検証用Artifactのみ） | —                                |

### DB（#7）

| メソッド | パス                  | 主な引数・条件                                                                               | 更新・再送の条件                                                                                                                                                                                     | CLI                               | 担当 | 仕様            | 実装 | 実環境 読み取り                                                                                   | 実環境 書き込み                  |
| -------- | --------------------- | -------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------- | ---- | --------------- | ---- | ------------------------------------------------------------------------------------------------- | -------------------------------- |
| `POST`   | `/api/frame/db/agent` | `verb`：`whoami`、`get`、`list`、`query`（`where`・`orderBy`・`limit`・`cursor`）。`asLevel` | —                                                                                                                                                                                                    | `db whoami/get/list/query`        | #7   | 実機 2026-12-02 | 済   | 2026-12-02（検証用Artifactのみ。`db` を宣言していない既存Artifactでは `capability_not_declared`） | —                                |
| `POST`   | `/api/frame/db/agent` | `verb`：`set`、`update`、`delete`、`str_replace`、`batch`。`asLevel`、`requireVersion`       | `requireVersion: true` と `ifVersion`。更新・削除・編集は `--if-version` か `--unconditional` が必須。古いバージョンは `409 version_mismatch`。`str_replace` には `idem`。失敗時は `outcome_unknown` | `db set/update/delete/edit/batch` | #7   | 実機 2026-12-02 | 済   | —                                                                                                 | 2026-12-02（検証用Artifactのみ） |

### 配信先からのファイル取得（既存）

| メソッド | パス                                | 主な引数・条件                                            | 更新・再送の条件 | CLI                                                             | 担当 | 仕様       | 実装 | 実環境 読み取り | 実環境 書き込み |
| -------- | ----------------------------------- | --------------------------------------------------------- | ---------------- | --------------------------------------------------------------- | ---- | ---------- | ---- | --------------- | --------------- |
| `GET`    | `/_f/{ver}/_src/{path}?__frame_t=…` | 元ファイル。manifestに値があればサイズとSHA-256を検証する | —                | `pull`、`diff --remote`、`rollback`、`file get`、`file replace` | 既存 | 形式未検証 | 済   | 未記録          | —               |
| `GET`    | `/_f/{ver}/_files.json`             | manifestがないときに使う                                  | —                | `pull`、`file list`                                             | 既存 | 形式未検証 | 済   | 未確認          | —               |

## 対象外と未確認

| 操作                                                       | 理由                                                                                             | 確認事項                                                                                    |
| ---------------------------------------------------------- | ------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------- |
| スレッドの新規作成、本人名義でのコメント、`/resolve`       | 想定される応答は `403 this comment action requires a claude.ai session`（形式未検証）            | OAuthで実行できるようになったか                                                             |
| 「Send to Claude」されていないスレッドへのClaude名義の返信 | 想定される応答は `403 Claude is not activated on this thread`（形式未検証）。CLIは送る前に止める | サービスが実際に拒否するか（[verification.md](verification.md) の手順で、後でまとめて確認） |
| 組織外から共有されたArtifactの一覧（`/frames/external`）   | ブラウザセッションが必要                                                                         | 同上                                                                                        |
| `rel=favorited`・`rel=template` での一覧                   | `403 artifacts listing serves session-credential callers only` で拒否される                      | 同上。CLIはピン留めの絞り込みを `starred` で代用する（2026-12-02に確認）                    |
| メールアドレスでの共有                                     | ルートはアカウントUUIDしか受け付けない。名前からUUIDを引くAPIが確認できていない                  | 名前からUUIDを引くAPIがあるか                                                               |
| 更新通知（`/subscribe/{id}`）                              | Claude Code自身のセッションが発行するwebhookに依存する                                           | なし（`watch` は定期的な問い合わせで代用する）                                              |
| 組織外で書かれた内容を含むArtifactの詳細                   | `403 client_update_required`。CLIはClaude Codeを名乗らない                                       | なし（`outside_content_restricted` として案内する）                                         |

## `src/api/` の分野別の配置

| ファイル                          | 担当                                                           |
| --------------------------------- | -------------------------------------------------------------- |
| `mod.rs`                          | `ApiClient`、接続先の固定、ヘッダー、IDとバージョンの検証      |
| `response.rs`                     | エラー応答の分類（`Retry-After` と機械可読なコードだけを読む） |
| `limits.rs`                       | 送受信サイズの上限                                             |
| `deploy.rs`                       | deployと `Attempt`（`attempt_id`・`resend`）                   |
| `control.rs`                      | ページ送りのない一覧、詳細、履歴、削除                         |
| `sharing.rs`、`sharing_change.rs` | 共有設定の取得・変更、メンバー変更の計算                       |
| `artifacts.rs`                    | ページ送り付きの一覧、アクセス状態、名前変更、ピン留め         |
| `contract.rs`                     | 実行環境の仕様、説明文、型定義                                 |
| `comments.rs`                     | コメントスレッド、返信、解決、プロフィール                     |
| `blobs.rs`                        | アップロード済みデータの一覧・追加・取得・削除・コピー         |
| `db.rs`                           | DBの呼び出し、パスの検証、文書の出力                           |
| `types.rs`、`snapshot.rs`         | 型の一覧・作成・詳細・ファイル・インスタンス、ファイル取得     |
| `files_read.rs`                   | 1つの版のファイル一覧と単一ファイルの読み取り                  |
| （予定）`staging.rs`              | #9                                                             |

ファイルは約300行を目安にします。応答の型はAPIごとに定義し、DBの文書など中身を決められないデータだけをJSONのまま扱います。
