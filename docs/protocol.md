# 参照したAPIと実装上の範囲

調査日: 2026-11-30

この文書は、CLIが利用する非公開のArtifact用HTTP APIの挙動と実装を記録しています。API全体の対応状況は [api-matrix.md](api-matrix.md) にまとめています。

## 管理用API

CLIは通信先を `https://api.anthropic.com` に固定します。CLIはHTTPSリダイレクトを追跡しません。APIに対するリクエストには、既存アクセストークンのBearer認証と `X-Frame-CP: go` を付けます。

| メソッド        | パス                                                    | 用途                 |
| --------------- | ------------------------------------------------------- | -------------------- |
| `GET`           | `/api/frame/frames?limit=N`                             | 一覧                 |
| `GET`           | `/api/frame/{UUID}`                                     | 現在の詳細           |
| `GET`           | `/api/frame/{UUID}?ver=VERSION`                         | 指定バージョンの詳細 |
| `POST`          | `/api/frame/deploy/direct`                              | 新規作成・更新       |
| `GET`           | `/api/frame/versions/{UUID}`                            | バージョン一覧       |
| `GET` / `PATCH` | `/api/frame/perm/{UUID}`                                | 閲覧権限の取得・変更 |
| `DELETE`        | `/api/frame/{UUID}`                                     | 削除                 |
| `GET`           | `/api/frame/types?q=TEXT`                               | 型の一覧             |
| `POST`          | `/api/frame/types/{型UUID}/create?idempotency_key=UUID` | 型からの新規作成     |

CLIは一覧の全項目を表示し、`source_surface` で絞り込みません。2026-11-30の確認では、`https://claude.ai/artifact/<UUID>` はClaude Codeとチャットの両方で作成したArtifactをブラウザで開けました。CLIはこの形式を全てのArtifact URLの出力に使います。2026-11-30の実アカウント確認では、このAPIはページ送り用のカーソルを返さず、`offset` などのパラメータを無視し、`limit` 以下の全件を返しました。IDはUUIDとして検証します。ブラウザのURLにある22文字前後の短いIDは、UUIDの128ビット値をビットコイン方式のBase58で表したものでした（2026-11-30に2組の短いIDとUUIDで確認）。CLIは短いIDを通信せずにUUIDへ変換します。組織外で書かれた内容を含む共有Artifactの詳細は、`403` と `reason: client_update_required` で拒否されました。CLIは応答本文を表示せず、`reason` だけを読んで `outside_content_restricted` に変換します。バージョン文字列はASCIIの英数字・ハイフン・アンダースコアの1〜128文字に制限します。

## アップロード

CLIはファイル名をキーにしたmanifestを送信します。次のJSONは構造の説明用で、実際のトークンやArtifact IDを含みません。

```json
{
  "title": "Dashboard",
  "favicon": "*",
  "manifest": {
    "index.html": {
      "content": "<!doctype html><title>Dashboard</title>",
      "contentType": "text/html"
    }
  },
  "mode": "replace",
  "slug": "11111111-1111-4111-8111-111111111111",
  "baseVersion": "example-version",
  "label": "example-label"
}
```

新規作成時、CLIは `slug` と `baseVersion` を省略します（ファイルを先に預ける経路では、予約したIDを `slug` に指定し、`baseVersion` は省略します）。更新時、CLIは更新先の `slug` と基準となる `baseVersion` を指定します。`mode: replace` は配信ファイル一式の置換を表します。`push`・`create`・`rollback` は `mode: replace` を使い、`file replace`・`file patch` は `mode: patch` を使います。

`mode: patch` について、2026-12-02に検証用Artifactで次のことを確かめました。

- `title` と `favicon` を付けないと `400` でした。現在の値を付けると受け付けられ、タイトルは変わりませんでした。CLIは常に取得済みの値を付けます。
- 内容を持つ項目はファイルの追加・置換、`null` の項目は削除になり、送らなかったファイルは残りました。
- `baseVersion` が現在のバージョンと違うと `409 version_conflict` でした。
- `index.html` の削除は `422` で拒否されました。CLIは送る前に拒否します。
- 300ファイルの追加を、256件と44件の2回に分けて送ると、2回目の `baseVersion` に1回目が返したバージョンを指定して受け付けられ、最終的に303ファイルになりました。
- 型付きArtifactで、型が管理しないパス（`project/` 以下）の追加は受け付けられました。型が管理するパスへの変更をサービスが拒否するかはpatchでは試していません。CLIは送る前に拒否します。

型付きArtifactの詳細情報では、型が管理するファイルの各項目に `src`（型のArtifact IDとバージョン）が付きます。サービスはこれらのパスへの書き込みを `422`（`this file belongs to the artifact's type and can't be changed here`）で拒否し、`replace` で自身のファイルだけを送った場合は型のファイルを保持しました。manifestの項目で `src` などによる参照は受け付けられませんでした。

CLIはテキストをUTF-8として送信し、画像などのバイナリをBase64として送信します。CLIは1回の直接送信について、最大256ファイル、JSON全体16 MiBの制限を適用します。これを超える送信は、次の「ファイルを先に預ける経路」に切り替えます。この制限は型のファイルを除いた送信内容にかかります。取得したコピーとローカルの収集には、型の説明にあるArtifact上限（4,080ファイル、256 MiB）に合わせた別の上限を適用します。

サーバーへ送信した後に接続が切れた場合、クライアント側のエラーだけでは更新の成否を判断できません。CLIはその場合に自動で再送しません。

## 送信の試行と再送

CLIはdeployのたびに、新しいUUIDを `attempt_id` として付けます（`POST /api/frame/deploy/direct?attempt_id=UUID`）。再送は `slug` を指定した更新でだけ使えます。

- CLIは自動では再送しません。結果が分からないとき（通信断、408・5xx、不完全な応答）は `outcome_unknown` と `attempt_id` を返します。`resend=1` を送るのは、利用者が `push --resend-attempt` を指定したときだけです。サービスは再送の本文が最初の送信と同じかを確かめないため、CLIは送信前に試行ごとの記録（更新先、基準バージョン、ファイルのSHA-256、タイトル、ラベル、宣言）を書き、再送がこれと一致しなければ何も送りません。
- 2026-12-01に、検証用Artifactで実環境の動作を確認しました（[verification.md](verification.md)）。
  - 再送が `replayed: true` で答えられるのは、その試行で作られたバージョンがライブである間だけでした。より新しいバージョンがあると `409` の競合になります。
  - サービスは、再送の本文が最初の送信と同じかを確かめません。そのため、CLIは `replayed` の応答を受けたら、返されたバージョンのファイルのSHA-256をローカルの内容と照合します。一致したときだけ、ローカルの基準を進めます。

## 一覧・アクセス状態・名前変更・ピン留め・共有メンバー

2026-12-02に実アカウントで確認しました。読み取りは既存のArtifactで行いました。書き込みは、検証用に作って最後に削除したArtifactで行いました。

- `GET /api/frame/artifacts?rel=R&kind=page,document&sort=last_viewed&limit=N[&page_token=T]` は `artifacts` と `next_page_token` を返しました。
  - 各行は `id`、`kind`、`rel`、`title`、`type_title`、`created_at`、`updated_at`、`starred`、`audience`（確認時は `"owner"` などの文字列）、`owner_account` などを持ちます。
  - `page_token` で次のページを取得でき、ページ間で重複はありませんでした。
  - `rel=shared` は共有されたArtifactだけを返しました。
  - この一覧は `source_surface`、`label`、`owner_email`、閲覧数を返しませんでした。既定の `list` と同じ39件を返しました。そのため、CLIはフラグのない `list` ではこれまでどおり `/api/frame/frames` を使い、`--scope mine|shared`、`--pinned`、`--page-token` を指定したときだけこの一覧を使います。
  - CLIはピン留めの絞り込みに、一覧の `starred` を使います。
  - この一覧が400・403・404を返した場合、CLIはページ送りのない `/api/frame/frames` に切り替えます。
- `GET /api/frame/read/{id}` は次の項目を返しました。CLIはこの3項目だけを出力し、`capabilities` は名前だけにします。
  - `public`
  - `contract`（例：`0.2.47`）
  - `capabilities`（名前をキーとするオブジェクト）
- `POST /api/frame/retitle/{id}` に `{"title"}` を送ると、`title` と `version` が返りました。履歴には新しいバージョンが増えました。それより前にpullしたディレクトリからpushすると、`409` の競合になりました。
- `POST /api/frame/favorite/{id}` でピン留め、`DELETE` で解除できました。結果は一覧の `starred` に反映されました。
- `GET /api/frame/perm/{id}` は次の項目を返しました。
  - `read.mode`・`read.users`
  - `viewers`、`commenters`、`editors`
  - `orgReadLevel`、`write.mode`
  - `viewersEnabled`、`commentersEnabled`
  - `owner_account`、`version`
- メンバーの変更では、CLIは `read`・`viewers`・`commenters` を計算し、`If-Match` を付けてPATCHします。他の人のアカウントUUIDが必要なため、このPATCHは実環境で確認していません。
- 共有設定の変更、削除、名前変更、ピン留めで通信断・408・5xxが起きた場合、CLIは結果不明（`outcome_unknown`）として扱います。

## 型の詳細と実行環境の仕様

2026-12-02に実アカウントで確認しました。読み取りは既存の型で行いました。書き込みは、検証用に作って最後に削除したArtifactで行いました。

- `GET /api/frame/types/{型UUID}` は次の項目を返しました。CLIは、ほかの項目と安全でないパスのファイルを出力しません。
  - `title`、`description`
  - `url`（`https://claude.ai/artifact/<短いID>`）
  - `release.version`
  - `files`（`path`、`size`、`content_type`）
- `GET /api/frame/types/{型UUID}/files/{パス}` は `text`、`truncated`、`chars`、`size_bytes` を返しました。CLIはパスを検証し、区切りごとにパーセントエンコードします。
- `GET /api/frame/types/{型UUID}/instances?limit=N&rel=mine|shared` は `instances` を返しました。各項目は `slug`、`rel`、`title`、`created_at`、`published_at` を持ちます。
- `GET /api/frame/contract/latest` は次の項目を返しました。
  - `version`（確認時は `0.2.99`）
  - `capabilities`（機能名の配列）
  - `core`
  - `claude`
- `/api/frame/contract/{version}/prompt` と `/api/frame/contract/{version}/{名前}.d.ts` は、JSONではなくテキストを返しました。CLIは、JSONの文字列で返った場合も受け付けます。`latest` を解決した後は、具体的なバージョンで取得します。
- deployの `contract` と `capabilities` について、次のことを確かめました。
  - 機能を宣言してから、宣言を送らずにpushしても、宣言は維持されました。
  - `capabilities: {}` を送ると、宣言は消えました。消えた後の `/api/frame/read/{id}` は、`capabilities` を返しませんでした。
  - `capabilities` は既存の宣言に足されるのではなく、置き換わりました。`db`・`user` を宣言したArtifactに `{"db":{}}` を送ると、`user` が外れました。
  - `contract` だけを送った場合、宣言は変わりませんでした。

## コメントと利用者情報

2026-12-02に、検証用に作って最後に削除したArtifactで確認しました。コメントは利用者がブラウザで書き、「Send to Claude」を押しました。

- `GET /api/frame/comments/{id}?names=1` は `threads`、`names`、`viewer` を返しました。
  - スレッドは `id`（UUID）、`anchor`（`path` はCSSセレクター、`label` は見出しと本文の抜粋）、`comments`、`claude_activated_at`、`resolved_at`、`resolved_by` を持ちます。
  - コメントは `id`、`author`（`account`。Claudeの返信には `role` が付く）、`text`、`created_at`、`to_claude_at` を持ちます。
  - CLIは、これらと `names` から引いた表示名だけを出力します。
- 「Send to Claude」は、claude.ai のClaudeに依頼を渡す機能です。2回とも、claude.ai のClaudeが約7〜9秒後に返信し、スレッドは回答済みになりました。
- 回答済みのスレッドに `POST /api/frame/comments/{id}/{thread}` で返信すると、`409 summon_already_answered` が返りました。CLIはこれを `summon_already_answered` として扱い、送る前にも同じ判定をします。返信が成功した場合の応答と、同じ `id` での `replayed` は確認できていません。
- `POST /api/frame/comments/{id}/{thread}/session-resolve` に `{"resolved": true}` を送ると、スレッドが解決済みになり、`resolved_at` と `resolved_by` が付きました。
- `POST /api/frame/user/profiles/{id}` は、`user` を宣言したArtifactでは `profiles` を返しました（知らないIDは含まれません）。宣言していないArtifactでは `not_declared` で拒否されました。CLIはこれを `capability_not_declared` として扱います。

## アップロード済みデータ

2026-12-02に確認しました。読み取りは既存のArtifactで、書き込みは検証用に作って最後に削除した2つのArtifactで行いました。

- `POST /api/frame/blob/{id}/agent-list` に `{"limit","after"?}` を送ると、`assets`、`usage`、`next` が返りました。
  - 各データは `opaque_id`、`url`（`/_blob/<id>`）、`size_bytes`、`content_type`、`sha256`、`created_at` を持ちます。
  - `usage` の上限は、確認時は5000ファイル・1 GiBでした。
  - `assets` 機能を宣言していないArtifactでは `403 capability_disabled` が返りました。CLIはこれを `capability_not_declared` として扱います。
- `POST /api/frame/blob/{id}/agent-upload` に、ファイルの中身をそのまま、その `Content-Type` で送ると、保存したデータの情報が返りました。
  - PNGは送ったものと同じ内容で保存されました。
  - SVGは書き換えられ、`sha256` とサイズが変わりました（サニタイズ）。
- 配信先の `/_f/{ver}/_blob/{id}?__frame_t=<ファイル取得用トークン>` は、保存したデータを返しました。CLIは管理APIの認証情報を送りません。
- `POST /api/frame/blob/{id}/agent-copy` に `{"from","ids"}` を送ると、新しいIDのデータが `from_id` 付きで返りました。
- `POST /api/frame/blob/{id}/{asset}/agent-delete` に `{}` を送ると、`deleted: true` が返りました。

## DB

2026-12-02に、検証用に作って最後に削除したArtifact（`db`・`user` を宣言）で確認しました。

- すべての操作は、`POST /api/frame/db/agent` に `{slug, verb, args, asLevel?, requireVersion?}` を送ります。
- `whoami` は `{id}`（`u_` で始まるID）を返しました。
- `set` には `{path, data, replace: true, ifVersion?}` を送ります。応答は `{version, usage}` でした。新しい文書のバージョンは1でした。
- `requireVersion: true` を付けた場合、既存の文書に `ifVersion` なしで `set` すると `409` が返りました。古い `ifVersion` での `update` も `409` でした。CLIは、どちらも `version_conflict` として扱います。
- `get` は `{exists, data, version, updatedAt}` を返しました。削除した文書は `exists: false` になりました。
- `list` と `query` は `{docs, nextCursor}` を返しました。`limit` と `cursor` でページを送れました。`where`（`[{field, op, value}]`）と `orderBy`（`{field, direction}`）で絞り込みと並べ替えができました。
- `str_replace` は、`{path, field, old_str, new_str, idem, ifVersion}` で文字列の一部を置き換えました。
- `batch` は、`{ops: [{op, path, data?, replace?, ifVersion?}]}` に対して、各書き込みのバージョンを `results` で返しました。
- `data/users/<自分のID>` への書き込みと読み取りができました。
- `asLevel: "view"` での `get` も応答しました。
- `db` を宣言していないArtifactでは、`capability_not_declared` になりました。

## エラー応答の分類

CLIはエラー応答の本文を表示しません。本文から読み取るのは、次の短いコードだけです。

- `reason`
- 文字列の `error`
- `code`
- `error.code`

いずれも `[a-z][a-z0-9_.-]{0,63}` に一致するものに限ります。あわせて、整数秒の `Retry-After` を読み取ります。

| 応答                                                                     | CLIのエラー                                              |
| ------------------------------------------------------------------------ | -------------------------------------------------------- |
| `401`                                                                    | `authentication_required`                                |
| `403` と `client_update_required`                                        | `outside_content_restricted`                             |
| `403`・`404` と `not_declared` または `capability_disabled`              | `capability_not_declared`                                |
| `409` と `summon_already_answered`                                       | `summon_already_answered`                                |
| `409`（DBの `version_mismatch`）                                         | `version_conflict`（DBの文書の競合として案内）           |
| `409` と `publish_settling`                                              | `publish_settling`（以前の送信は届いており、保存処理中） |
| `409`（上記以外）、`412`                                                 | `version_conflict`                                       |
| `422` で本文に「belongs to the artifact's type」を含む                   | `type_file_locked`                                       |
| `429` と `daily_new`・`daily_pushes`・`rate_limited`・`contract_rollout` | `plan_limit`                                             |
| `429`（上記以外）                                                        | `rate_limited`                                           |
| `503`                                                                    | `service_unavailable`（deployでは `outcome_unknown`）    |

終了コードは [commands.md](commands.md#終了コードとエラーコード) を参照してください。

## 元ファイルの取得

詳細応答には、配信バージョン、元ファイルのmanifest、ファイル取得用の `assetToken` が含まれます。CLIは利用者向けの詳細出力から `assetToken` を除きます。

CLIは各ファイルを次の固定したホスト形式から取得します。

```text
https://{UUID}.frame.claudeusercontent.com/_f/{VERSION}/_src/{PATH}
```

CLIはファイル取得用のトークンをクエリ引数に付けます。CLIはOAuthアクセストークンをこの配信ホストへ送信しません。また、CLIはこのURLをログへ出力しません。

詳細応答にmanifestがない場合、CLIは同じホストの `/_f/{VERSION}/_files.json` を確認します。CLIはファイル数、パス、バージョンの対応を検証します。利用可能なサイズとSHA-256が返された場合、CLIは取得したバイト列と比較します。

CLIはmanifestが不完全な場合に一部だけを取得して成功と扱いません。旧形式の単一HTMLへの切り替えは、ファイル数が未指定または1である場合に限ります。

## 認証情報の境界

CLIは `.credentials.json` の `claudeAiOauth.accessToken` と、存在する場合は `expiresAt` を参照します。CLIはリフレッシュトークンを構造体へ取り込みません。

macOSの標準Keychain、Linuxのファイル、Windowsのファイルという保存先は [Claude Code公式認証ドキュメント](https://code.claude.com/docs/en/authentication) で確認しています。一方、トークンをこのCLIから内部APIへ送る方式は、公式SDKとして提供されている連携ではありません。

macOSのカスタムディレクトリ用Keychain項目名は、このCLIでは推測せず未対応として扱います。CLIは指定したディレクトリのファイルだけを読みます。

## テストで確認する内容

テストはローカルHTTPサーバーと仮の認証情報を使用します。テストの対象は、リクエスト形式、認証情報の秘匿、リダイレクト拒否、ファイルの完全性、パスの逸脱防止、競合時の停止、ローカル処理の再現性です。

これらのテストは、現在のAnthropicサーバーが同じ形式を受け付けることを証明するものではありません。利用者は自身の環境で `artifact doctor --online` と読み取り操作を確認できます。

## 型からの作成

型の一覧と型からの作成は、2026-11-30に、Claude Code 2.1.332の実行ファイルに含まれるエンドポイントとリクエストの形を確認し、実アカウントで動作を確認しました。公開仕様ではないため、変更される可能性があります。

- `GET /api/frame/types` は `types` 配列を返します。各項目は型のUUID（`slug`）、`title`、`description` などを持ちます。CLIはこの3項目だけを出力します。
- `POST /api/frame/types/{型UUID}/create?idempotency_key=UUID` に `{"target_type_version": null, "title": "..."}` を送ると、型のファイルだけを持つArtifactが作成されます。応答は新しいArtifactの `slug`、`version`、`type`、`read` などを含みます。確認時、作成直後の `read` は `owner` でした。
- 同じ `idempotency_key` で再送すると、サービスは新しいArtifactを作らず、最初に作成したArtifactを `replayed: true` 付きで返しました。CLIは作成のたびにUUID v4の新しいキーを生成し、自動再送は行いません。
- `/api/frame/deploy/direct` は `type` などの型指定を受け付けません（`unknown field`）。

## ファイルを先に預ける経路（prepare・upload）

大きな送信は、内容を先に預けてから、deployで `sha256` を使って参照します。2026-12-02に検証用Artifactで次のことを確かめました。

- `POST /api/frame/deploy/prepare`：`{slug, shas:[…]}` を送ると、`slug`、まだ預かっていない `missing`、`live` などが返ります。`slug` を省略して `{}` を送ると、サービスがIDを1つ予約して返します。予約したIDにバージョンはなく、`baseVersion` なしのdeployで、そのIDのArtifactが作成されました。
- `POST /api/frame/upload`：`{slug, files:[{path, content, contentType}]}` を送ると、`{files:[{path, sha256, size}]}` が要求と同じ順で返ります。`sha256` は元のバイト列のもので、バイナリはBase64の本文を送っても、元のバイト列のハッシュとサイズが返りました。SVGは書き換えられませんでした。
- deployの `manifest` の項目に `{sha256, contentType}` を使えます（`replace`・`patch` の両方）。預けた内容は、deploy時に参照した項目だけが反映されます。
- 大きさ：直接のdeployは25 MiBの本文を受け付け、40 MiBは `413 request_too_large` でした。uploadは27 MiBの本文を受け付け、32 MiB以上は `413` でした。21 MiBのファイルも反映できました。CLIの上限はいずれもサービスより小さくしてあります（直接送信16 MiB、1回のupload 26 MiB、1ファイル18 MiB）。
- コピー：uploadに `{path, from:{slug, path, ver?}}` を送ると、同じArtifactの別の版から内容を預けられ、`{path, sha256, size, contentType}` が返ります。存在しないパスは `422`、エントリ文書（`index.html`）は `400` でした。SVGとPNGは取得元とバイト単位で一致しました。
- 確認していないこと：型が管理するファイルや、HTML・XMLのコピー（CLIは取得元で拒否します）、組織をまたぐコピー（CLIは許可を示す項目を送りません）、予約だけして使わなかったIDの扱い。

CLIは、直接送信の本文が16 MiB以下ならそのまま送り、超えたときだけこの経路を使います。この判断はエンコード後のサイズだけで決まり、通信しません。経路を使うとき、`index.html` は常に本文に載せ、それ以外のファイルを預けます。後から加わる項目（機能の宣言、予約したID）の分として256 KiBを空けるため、本文が約15.75 MiBを超えると経路を切り替え、`index.html` だけで約15.75 MiBを超える場合は送れません。prepareとuploadは何も公開せず、同じ内容を何度預けても害がないため、失敗したら同じコマンドを再実行できます。CLIは、uploadの応答が送った内容（パス・ハッシュ・サイズ）と一致しなければdeployしません。
