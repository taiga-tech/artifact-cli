# 参照したAPIと実装上の範囲

調査日: 2026-11-30

このCLIは、公開されている非公式OSSの実装からArtifact用HTTP APIの振る舞いを確認して作成しています。以下の記述はAnthropicが保証する公開API仕様ではありません。実アカウントでの接続試験は、この成果物の作成時点では実施していません。

## 参照元

- [kamilio/claude-artifacts: 固定したコミット](https://github.com/kamilio/claude-artifacts/tree/a8052979d58b9e99c0ea852036365df54c095fcf)
- [src/api.js](https://github.com/kamilio/claude-artifacts/blob/a8052979d58b9e99c0ea852036365df54c095fcf/src/api.js)
- [src/root.js](https://github.com/kamilio/claude-artifacts/blob/a8052979d58b9e99c0ea852036365df54c095fcf/src/root.js)
- [src/versions.js](https://github.com/kamilio/claude-artifacts/blob/a8052979d58b9e99c0ea852036365df54c095fcf/src/versions.js)
- [src/auth.js](https://github.com/kamilio/claude-artifacts/blob/a8052979d58b9e99c0ea852036365df54c095fcf/src/auth.js)
- [Claude Code公式認証ドキュメント](https://code.claude.com/docs/en/authentication)

参照元のMIT表示は [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) に含めています。CLIは参照元パッケージを実行時の依存関係にしていません。

## 管理用API

CLIは通信先を `https://api.anthropic.com` に固定します。CLIはHTTPSリダイレクトを追跡しません。APIに対するリクエストには、既存アクセストークンのBearer認証と `X-Frame-CP: go` を付けます。

| メソッド | パス | 用途 |
| --- | --- | --- |
| `GET` | `/api/frame/frames?limit=N` | 一覧 |
| `GET` | `/api/frame/{UUID}` | 現在の詳細 |
| `GET` | `/api/frame/{UUID}?ver=VERSION` | 指定バージョンの詳細 |
| `POST` | `/api/frame/deploy/direct` | 新規作成・更新 |
| `GET` | `/api/frame/versions/{UUID}` | バージョン一覧 |
| `GET` / `PATCH` | `/api/frame/perm/{UUID}` | 閲覧権限の取得・変更 |
| `DELETE` | `/api/frame/{UUID}` | 削除 |
| `GET` | `/api/frame/types?q=TEXT` | 型の一覧 |
| `POST` | `/api/frame/types/{型UUID}/create?idempotency_key=UUID` | 型からの新規作成 |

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

新規作成時、CLIは `slug` と `baseVersion` を省略します。更新時、CLIは更新先の `slug` と基準となる `baseVersion` を指定します。`mode: replace` は配信ファイル一式の置換を表します。2026-11-30の実アカウント確認では、サービスは `mode` として `replace` と `patch` を受け付けました（`patch` は送ったファイルだけを更新し、`null` の項目を削除します）。CLIは `replace` だけを使います。

型付きArtifactの詳細情報では、型が管理するファイルの各項目に `src`（型のArtifact IDとバージョン）が付きます。サービスはこれらのパスへの書き込みを `422`（`this file belongs to the artifact's type and can't be changed here`）で拒否し、`replace` で自身のファイルだけを送った場合は型のファイルを保持しました。manifestの項目で `src` などによる参照は受け付けられませんでした。

CLIはテキストをUTF-8として送信し、画像などのバイナリをBase64として送信します。CLIは1回の送信について、最大256ファイル、JSON全体16 MiBの制限を適用します。この制限は型のファイルを除いた送信内容にかかります。取得したコピーとローカルの収集には、型の説明にあるArtifact上限（4,080ファイル、256 MiB）に合わせた別の上限を適用します。

サーバーへ送信した後に接続が切れた場合、クライアント側のエラーだけでは更新の成否を判断できません。CLIはその場合に自動で再送しません。利用者は履歴を確認してから再実行します。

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

macOSの標準Keychain、Linuxのファイル、Windowsのファイルという保存先は公式認証ドキュメントで確認しています。一方、トークンをこのCLIから内部APIへ送る方式は、公式SDKとして提供されている連携ではありません。

macOSのカスタムディレクトリ用Keychain項目名は、このCLIでは推測せず未対応として扱います。CLIは指定したディレクトリのファイルだけを読みます。

## テストで確認する内容

テストはローカルHTTPサーバーと仮の認証情報を使用します。テストの対象は、リクエスト形式、認証情報の秘匿、リダイレクト拒否、ファイルの完全性、パスの逸脱防止、競合時の停止、ローカル処理の再現性です。

これらのテストは、現在のAnthropicサーバーが同じ形式を受け付けることを証明するものではありません。利用者は自身の環境で `artifact doctor --online` と読み取り操作を確認できます。

## 型からの作成

型の一覧と型からの作成は、参照元OSSに含まれていません。2026-11-30に、Claude Code 2.1.332の実行ファイルに含まれるエンドポイントとリクエストの形を確認し、実アカウントで動作を確認しました。公開仕様ではないため、変更される可能性があります。

- `GET /api/frame/types` は `types` 配列を返します。各項目は型のUUID（`slug`）、`title`、`description` などを持ちます。CLIはこの3項目だけを出力します。
- `POST /api/frame/types/{型UUID}/create?idempotency_key=UUID` に `{"target_type_version": null, "title": "..."}` を送ると、型のファイルだけを持つArtifactが作成されます。応答は新しいArtifactの `slug`、`version`、`type`、`read` などを含みます。確認時、作成直後の `read` は `owner` でした。
- 同じ `idempotency_key` で再送すると、サービスは新しいArtifactを作らず、最初に作成したArtifactを `replayed: true` 付きで返しました。CLIは作成のたびにUUID v4の新しいキーを生成し、自動再送は行いません。
- `/api/frame/deploy/direct` は `type` などの型指定を受け付けません（`unknown field`）。
