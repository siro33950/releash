# Releash CLI

`releash` CLI は、workflow の状態を読み、Node の Artifact を提出し、review の Thread を操作するための入口です。人間が terminal から使う場合と、agent が instruction に従って呼ぶ場合の両方を対象にします。

## 前提

### インストール

- Releash の Settings を開き、Background の「Install CLI command」を選ぶと、`/usr/local/bin/releash` に、接続先サーバの実行ファイルの隣にある `releash` への symlink を設置します。起動時には設置しません。
  - 書き込み権限が無い場合は、管理者権限を求めるダイアログが出ます。
  - サーバが translocation された場所、読み取り専用ボリューム（DMG など）、development ビルドのいずれかで動いている場合、設置は失敗し、設定画面に理由を表示します。
  - translocation された場所や読み取り専用ボリュームから起動した場合は、Releash.app を Applications に移動してから設置してください。
  - development ビルドでは設置できません。release ビルドの Releash.app から設置してください。
  - `/usr/local/bin/releash` に symlink ではないファイルがある場合は上書きしません。
- Releash が起動する子プロセス（Session の provider TUI、Terminal パネルの shell、Command Node）では、`{data_dir}/bin` が `PATH` の先頭に入り、そこに置かれた `releash` wrapper が優先されます。wrapper は `RELEASH_DATA_DIR` が未設定のときだけアプリの data dir を設定してから、daemon の実行ファイルの隣にある CLI `releash` を実行します。

### 実行

- `releash` は独立した CLI です。引数なしでは、サーバが動いていなければ同じディレクトリの `releashd` を起動します。symlink を辿った CLI の実体が `.app` の中にあり、data dir が画面の既定値と同じならそのアプリを開きます。`.app` の中でも data dir が画面の既定値と違う場合は、アプリを開かなかった理由と `releash status` と同じ状態表示を出します。`.app` の外では `releash status` と同じ状態表示を出します。
- コマンドと hook は `client-api.json` でサーバを見つけ、Connect で通信します。サーバは HTTP `/v1` を提供しません。
- CLI の説明は `releash --help` と各サブコマンドの `--help` で表示します。`-h` は要約表示です。
- `--version` はありません（指定すると引数エラーで終了コード 2）。

### data dir

- data dir は global 引数 `--data-dir <PATH>`、`RELEASH_DATA_DIR`、ビルドの既定値の順で解決します。macOS の既定値は release では `~/Library/Application Support/releash`、dev では `~/Library/Application Support/releash.dev` です。
- 時刻を表す値は、すべて UNIX epoch からの秒数（小数）です。

## コマンド一覧

| コマンド | 内容 | サーバ起動 |
|---|---|---|
| [`status`](#releash-status) | サーバの状態と互換性を表示する | 不要 |
| [`server start`](#releash-server-startstoprestart) | 未起動のサーバを起動する | 不要 |
| [`server stop`](#releash-server-startstoprestart) | 動いているサーバを停止する | 必須 |
| [`server restart`](#releash-server-startstoprestart) | サーバを同梱の版で起動し直す | 不要 |
| `completion <shell>` | shell の補完スクリプトを出力する | 不要 |
| [`workflow diagnostics`](#releash-workflow-diagnostics) | workflow 定義と `prompts` のファイルを診断する | 必須 |
| [`workflow status`](#releash-workflow-status) | WorkflowExecution の現在状態を表示する | 必須 |
| [`workflow output submit`](#releash-workflow-output-submit) | NodeExecution の Artifact または完了を提出する | 必須 |
| [`workflow output get`](#releash-workflow-output-get) | 提出済み Artifact を取得する | 必須 |
| [`review list`](#releash-review-list) | Thread 一覧を表示する | 必須 |
| [`review get`](#releash-review-get) | Thread 詳細を表示する | 必須 |
| [`review create`](#releash-review-create) | 初回 Comment とともに Thread を作成する | 必須 |
| [`review comment`](#releash-review-comment) | open Thread に Comment を追記する | 必須 |
| [`review resolve`](#releash-review-resolve) | open Thread を resolve する | 必須 |
| [`review history`](#releash-review-history) | Thread 履歴を表示する | 必須 |

結果は stdout に出ます。失敗時のメッセージは stderr に出ます。

### `releash status`

```sh
releash status [--json]
```

クライアントの release・protocol、data dir、サーバの稼働状態を表示します。稼働中は `GetServerInfo` の daemon_id・pid・起動時刻・release・protocol・capabilities・serving status、起動からの秒数、互換性の判定も表示します。未起動や古い発見ファイルの場合、または protocol に互換性が無い場合も終了コードは 0 です。壊れた発見ファイルや接続・照合の失敗は終了コード 1 です。

`--json` の項目は `client`（release・protocol）、`data_dir`、`running`、`server`（`GetServerInfoResponse` の camelCase の項目）、`uptime_seconds`、`compatibility`（`compatible` / `server_older` / `client_older`）、`guidance`、`connection`（host・port）、`discovery_file`（token を持つ発見ファイルのパス）です。未起動時は `server`・`uptime_seconds`・`compatibility`・`guidance`・`connection` が null になります。token の値は出しません。項目を追加しても、既存項目の名前と意味は維持します。

`--json` には `startup_guidance` も含まれます。
未起動時は起動と再試行の案内文、稼働中は null です。

### `releash server start|stop|restart`

```sh
releash server start [--json]
releash server stop
releash server restart
```

`start` は CLI の実体と同じディレクトリの `releashd` を独立したプロセスとして起動し、発見ファイルによる起動確認後に終了します。稼働済みなら何もせず成功します。起動したプロセスが終了した場合は終了状態と stderr の末尾を表示し、終了コード 1 になります。

`start --json` の成功時は、標準出力に `started` だけを持つ JSON を返します。
起動した場合は `{"started":true}`、すでに稼働していた場合は `{"started":false}` です。
`--json` が無い場合は、起動すると `server started`、稼働済みなら `server is already running` を表示します。

`start` の失敗時は、`--json` がある場合だけ、標準エラーに JSON の `error`（`code`、`message`、`guidance`）を返します。
`--json` が無い場合は、`error: code: message` に続けて起動と再試行の案内文を別の行に表示します。

`stop` は停止を要求し、プロセスの終了と発見ファイルの消失を確認します。proto の `shutdown_timeout_ms` までに確認できない場合、または未起動の場合は終了コード 1 です。

`restart` は稼働中なら停止後に CLI と同梱のサーバを起動し、未起動なら起動だけを行います。出力でこの2つを区別します。サーバの起動・停止には画面と同じ SDK の処理を使います。

### `releash workflow diagnostics`

```sh
releash workflow diagnostics [--worktree <PATH> | --dir <PATH>] [--json]
```

| 引数 | 説明 |
|---|---|
| `--worktree <PATH>` | 診断の対象にする worktree。相対 path は CLI を実行した directory 基準で解決する。その worktree で使われる定義と `prompts` のファイルを診断する。結果は、Settings の「Workflows」で同じ worktree を選んだときの診断と同じである。`--dir` と併用できない |
| `--dir <PATH>` | 診断対象の workflow source directory。相対 path は CLI を実行した directory 基準で解決する。`<PATH>` の直下の定義と、そこから参照する `prompts` のファイルを診断する。Lua の `require` と `prompts` の path は `<PATH>`、builtin の順に探す。`--worktree` と併用できない |
| `--json` | 診断結果 JSON をそのまま出力する |

定義と `prompts` のファイルは、次の 3 つの層から探します。出力の `<origin>` は、file がある層を示します。

| `<origin>` | 層 |
|---|---|
| `repository` | リポジトリの層。`--worktree` に指定した worktree の直下の `.releash/` |
| `user` | 利用者の層。`~/.releash`。`RELEASH_WORKFLOWS_DIR` を指定してサーバを起動した場合は、指定した directory。`--dir` を付けた場合は `<PATH>` |
| `builtin` | Releash に同梱された定義と `prompts` のファイル |

- `--worktree` を付けた場合は、リポジトリの層、利用者の層、builtin の順に探します。リポジトリの層を読むのは、利用者が信用したリポジトリの worktree だけです。信用していないリポジトリの worktree に `.releash/` がある場合は、`.releash/` を読んでいないことを `WFI001` の info で出し、利用者の層、builtin の順に探します。
- `--worktree` も `--dir` も付けない場合は、利用者の層、builtin の順に探します。結果は、Settings の「Workflows」で worktree を選んでいないときの診断と同じです。
- `--dir` を付けた場合は、`<PATH>`、builtin の順に探します。

既定の出力は、診断の対象にした定義と `prompts` のファイルを 1 行ずつ出し、続けて 1 診断 1 行を出し、空行のあとに件数を出します。file と path は、層の directory からの相対 path です。隠れた定義と `prompts` のファイルは、`hidden by` の後に優先された file を出します。同じ名前の定義が 3 つの層の全部にある場合は、利用者の層の定義と builtin の定義の両方を、隠れたものとして出します。位置と対象は、値がある場合だけ出ます。

```text
workflow <name> <origin>:<file> [hidden by <origin>:<file>]
prompt <kind> <origin>:<path>
<origin>:<path> hidden by <origin>:<path>
<severity> <code> <source>:<line>:<col> [workflow=<name>, node=<name>, field=<field>, prompt=<kind>/<path>, <origin>:<file>]: <message>

<n> error, <m> info
```

`--json` の shape（snake_case）:

| キー | 内容 |
|---|---|
| `items` | 診断の配列。要素は `code`、`severity`（`error` / `info`）、`stage`（`parse_shape` / `resolve` / `name`）、`message` と、値がある場合だけ `span`（`source`、`start_line`、`start_col`、`end_line`、`end_col`）、`workflow_name`、`node_name`、`prompt_path`、`prompt_kind`、`field`、`file`（`origin`、`path`） |
| `total` | 全体の件数 `{ "error_count", "info_count" }` |
| `workflows` | 対象にした定義と、隠れた定義の配列。要素は `name`、`origin`、`files`（`origin`、`path` の配列）、`hiddenBy`（優先された定義の file の配列）、`summary`（`error_count`、`info_count`） |
| `prompts` | 対象にした定義が `prompts` で参照するファイルの配列。要素は `path`、`kind`（`system` / `user`）、`origin`、`summary`、`hiddenFiles`（このファイルに隠れた、同じ path の file の配列。要素は `origin`、`path`） |

終了コードは、severity `error` の診断が 1 件以上あれば 3、0 件なら 0 です。`--dir` が存在しない場合はサーバの `not_found` で終了コード 1 です。`--worktree` の `<PATH>` が、登録した Repository の worktree でない場合は、診断せずに終了コード 1 です。

### `releash workflow status`

```sh
releash workflow status <EXECUTION_ID> [--json]
```

| 引数 | 説明 |
|---|---|
| `<EXECUTION_ID>` | WorkflowExecution の id（UUID 形式。形式が不正ならサーバが拒否し、終了コード 1） |
| `--json` | 現在状態を JSON で出力する |

既定の出力:

```text
execution_id:  <id>
workflow:      <workflow 名>
status:        <running | completed | unreadable>
current_node:  <node 名。無ければ空>
updated_at:    <時刻>
input_tokens:  <数>
output_tokens: <数>
```

`--json` の shape（camelCase。列挙値は snake_case）:

| キー | 内容 |
|---|---|
| `id` | WorkflowExecution の id |
| `workflowName` | workflow 名 |
| `status` | `running` / `completed` / `unreadable` |
| `currentNode` | 現在の node 名、または `null` |
| `worktreePath` | 実行対象の worktree path |
| `startedAt` / `updatedAt` / `completedAt` | 時刻（`completedAt` は未完了なら `null`） |
| `totalTokenUsage` | `{ "inputTokens", "outputTokens" }` |
| `nodeExecutions` | NodeExecution の一覧。id、node 名、kind、attempt、status、Session id、Artifact、失敗情報などを持つ |
| `artifacts` | 提出済み Artifact の一覧 |
| `fanouts` | Fanout ごとの親 NodeExecution と child NodeExecution の一覧 |
| `approvalTarget` | 承認待ちの NodeExecution、または `null` |

execution が見つからない場合は終了コード 1 です。

### `releash workflow output submit`

```sh
releash workflow output submit --node-execution <NODE_EXECUTION_ID>
releash workflow output submit --node-execution <NODE_EXECUTION_ID> --type <CONTRACT> --json <JSON>
releash workflow output submit --node-execution <NODE_EXECUTION_ID> --type <CONTRACT> --file <PATH>
```

| 引数 | 説明 |
|---|---|
| `--node-execution <NODE_EXECUTION_ID>` | 提出先の NodeExecution の id（必須） |
| `--type <CONTRACT>` | 提出する Artifact の contract。指定時は `--json` か `--file` のどちらか一つが必須 |
| `--json <JSON>` | 提出する Artifact の値（JSON 文字列）。`--type` が必須 |
| `--file <PATH>` | 提出する Artifact の値を読む JSON ファイル。`--type` が必須 |

- `--type` を付けない場合は、Artifact を持たない完了の提出になります。
- Session に渡る instruction の「完了時の必須アクション」に、この NodeExecution の id を埋めたコマンドが書かれています。Command Node では `RELEASH_NODE_EXECUTION_ID` に入っています。
- 成功時の出力は次の 1 行です。

```text
submitted: node_execution_id=<id> type=<contract>
submitted: node_execution_id=<id>
```

JSON の読み込みや parse に失敗した場合は終了コード 1 です。

### `releash workflow output get`

```sh
releash workflow output get <EXECUTION_ID> --node <NODE_NAME> [--json]
```

| 引数 | 説明 |
|---|---|
| `<EXECUTION_ID>` | WorkflowExecution の id（UUID 形式） |
| `--node <NODE_NAME>` | 対象の node 名（NodeExecution の id ではない） |
| `--json` | 結果を JSON で出力する |

既定の出力（`submitted_at` と `request_id` は値がある場合だけ出ます）:

```text
submitted: node=<node> contract=<contract。無ければ none>
submitted_at: <時刻>
request_id: <id>
timestamp: <時刻>
artifact:
<Artifact の値の JSON>
```

```text
not_submitted: node=<node>
```

`--json` の shape（snake_case）:

```json
{
  "status": "submitted",
  "contract": "review-verdict",
  "artifact": {
    "verdict": "LGTM"
  },
  "submitted_at": 1757740000.25,
  "request_id": "…",
  "timestamp": 1757740000.25
}
```

```json
{
  "status": "not_submitted"
}
```

`contract` は contract の無い Artifact では `null` です。`submitted_at` と `request_id` は値が無い場合キーごと出ません。

### review コマンド共通

- review コマンドは Connect の ClientService を呼びます。サーバが起動していない、または発見ファイルが無い場合は `unavailable`、終了コード 1 です。
- `--session-id` には AgentSession の id を渡します。Session が属する workspace の worktree を解決し、その worktree の Thread を対象にします。隔離 worktree で動く Session でも、対象は workspace 側の worktree です。
- `--session-id` が空なら終了コード 1、Session が見つからなければ終了コード 1 です。
- `create` / `comment` / `resolve` は、lifecycle が open の Session だけを受け付けます（それ以外は終了コード 1）。`list` / `get` / `history` は paused / archived の Session でも使えます。
- `--content`、`--outcome`、`--summary` は空白だけにできず、NUL を含められず、65,536 bytes までです。
- `--metadata` には、Thread のメタ情報を JSON のオブジェクトで渡します（例: `--metadata '{"owner":"implementer","blocking":true,"round":3}'`）。メタ情報はキーと値の組の集まりで、キーと値は事前の宣言なしで書けます。値に書けるのは、文字列、真偽値、整数（-9223372036854775808 から 9223372036854775807 まで）です。値は型ごと保たれ、整数の `3` と文字列の `"3"` は別の値です。オブジェクト以外を渡した場合と、値が入れ子のオブジェクト、配列、小数、null、範囲外の整数のどれかである場合は、終了コード 1 です。キーの名前と値の意味は検査しません。

### `releash review list`

```sh
releash review list [--session-id <SESSION_ID>] [--file <FILE>] [--state <STATE>] \
  [--author <AUTHOR>] [--unread <UNREAD>] [--thread-id <THREAD_ID>]... \
  [--metadata <METADATA>] [--json]
```

| 引数 | 説明 |
|---|---|
| `--session-id <SESSION_ID>` | 対象 worktree を解決する Session。省略時は `RELEASH_WORKTREE_PATH` を使う。どちらも無ければ終了コード 1 |
| `--file <FILE>` | Thread 対象の file path（repo 相対、完全一致） |
| `--state <STATE>` | `open` / `resolved` |
| `--author <AUTHOR>` | `self`（作成者が `--session-id` の Session と同じ participant）/ `other`（それ以外）。`--session-id` が必須 |
| `--unread <UNREAD>` | `true` / `false`。未読は「`--session-id` の Session と同じ participant の最後の Comment より後に、別 participant の Comment がある」こと。resolve は Comment に含めない。`--session-id` が必須 |
| `--thread-id <THREAD_ID>` | 指定 id の Thread に絞る。複数回指定でき、指定した id のどれかに一致すればよい |
| `--metadata <METADATA>` | メタ情報で絞る。指定した全部のキーを持ち、その値の型と値が指定と一致する Thread だけを返す。比べるのは Thread の今のメタ情報で、上書きされる前の値には一致しない |
| `--json` | Thread の配列を JSON で出力する |

participant は Session 単位ではなく、actor の kind・provider・model の組で決まります。CLI から作成した Comment の actor は model を持たないため、同じ provider の別 Session が CLI で作成した Thread や Comment も同じ participant として扱われます。

複数の絞り込みを指定した場合は、すべてを満たす Thread を返します。

既定の出力（Thread が無い場合は `(no review threads)`）:

```text
THREAD_ID                             STATE      AUTHOR                UPDATED
<id>                                  open       codex                 <時刻>
```

`--json` の要素は [Thread の JSON](#thread-の-json) です。

### `releash review get`

```sh
releash review get <THREAD_ID> --session-id <SESSION_ID> [--json]
```

既定の出力（`resolve:` 行は resolved の Thread だけに出ます。Comment 本文は `--json` でだけ出ます）:

```text
thread_id: <id>
state:     <Open | Resolved>
author:    <作成者の表示名>
location:  <file>:L<line>-L<end_line> | <file>:L<line> | <file> | (general)
updated:   <時刻>
comments:  <Comment 数>
resolve:   <outcome> by <resolve した actor の表示名> (<summary>)
```

`--json` は [Thread の JSON](#thread-の-json) です。Thread が見つからない場合は終了コード 1 です。

### `releash review create`

```sh
releash review create --session-id <SESSION_ID> --content <CONTENT> \
  [--file <FILE>] [--line <LINE>] [--end-line <END_LINE>] [--metadata <METADATA>] [--json]
```

| 引数 | 説明 |
|---|---|
| `--content <CONTENT>` | 初回 Comment の本文 |
| `--file <FILE>` | 対象 file。repo 相対で `/` 区切り、絶対 path・`.`・`..` を含めない、4,096 bytes まで。省略すると file を持たない Thread（`(general)`）になる |
| `--line <LINE>` | 開始行（1 以上） |
| `--end-line <END_LINE>` | 終了行（1 以上、`--line` 以上）。指定時は `--line` が必須 |
| `--metadata <METADATA>` | 立てる Thread に書くメタ情報。キーと文字列の値を合わせて 65,536 bytes まで（真偽値と整数の値は数えない）。省略するとメタ情報を持たない Thread になる |

作成者は `--session-id` の Session の Agent です。出力は `review get` と同じ形式で、作成した Thread を表示します。

`--metadata` が受け付けられない場合は、Thread を立てずに終了コード 1 で終わります。

### `releash review comment`

```sh
releash review comment <THREAD_ID> --session-id <SESSION_ID> --content <CONTENT> \
  [--metadata <METADATA>] [--json]
```

open Thread に `--session-id` の Session の Agent として Comment を追記します。resolved の Thread には追記できません（終了コード 1）。出力は `review get` と同じ形式です。

`--metadata` を付けると、追記と同時に Thread のメタ情報を書きます。Thread に無いキーは足され、すでにあるキーの値は書いた値に置き換わり、書かなかったキーの値は変わりません。1 回の追記で書けるのは、キーと文字列の値を合わせて 65,536 bytes までです（真偽値と整数の値は数えません）。`--metadata` が受け付けられない場合は、Comment を追記せず、メタ情報も変えずに終了コード 1 で終わります。

メタ情報を書く操作は `create` と `comment` だけです。キーを消す操作はありません。

### `releash review resolve`

```sh
releash review resolve <THREAD_ID> --session-id <SESSION_ID> --outcome <OUTCOME> --summary <SUMMARY> [--json]
```

| 引数 | 説明 |
|---|---|
| `--outcome <OUTCOME>` | 解決状況を表す文字列（自由記述。例: `resolved`、`wontfix`、`duplicate`） |
| `--summary <SUMMARY>` | 対応内容の要約 |

`--session-id` の Session の Agent を resolve した actor として記録します。Thread の作成者以外の Session からも resolve できます。resolved の Thread は resolve できません（終了コード 1）。出力は `review get` と同じ形式です。

### `releash review history`

```sh
releash review history <THREAD_ID> --session-id <SESSION_ID> [--json]
```

既定の出力は履歴 1 件 1 行です（形式は [現状の不揃い](#現状の不揃い) を参照）。履歴が無い場合は `(no review history)` です。

`--json` の shape（camelCase の配列）。各要素は `kind` で種類を表します。

| `kind` | キー |
|---|---|
| `thread_created` | `id`、`threadId`、`commentId`、`actor`、`target`、`content`、`at`、`metadata` |
| `comment_appended` | `id`、`threadId`、`commentId`、`actor`、`content`、`at`、`metadata` |
| `thread_resolved` | `id`、`threadId`、`actor`、`outcome`、`summary`、`at` |

`actor` と `target` の形は [Thread の JSON](#thread-の-json) と同じです。`metadata` は、その作成または追記で書いたメタ情報です。書かなかった場合は `{}` です。

### Thread の JSON

`review list`（配列の要素）、`get`、`create`、`comment`、`resolve` の `--json` は次の形です（camelCase）。

```json
{
  "id": "5f0c…",
  "worktreeName": "/path/to/repo",
  "author": {
    "kind": "agent",
    "backendId": "codex",
    "model": null,
    "displayName": "codex"
  },
  "target": {
    "filePath": "src/main.rs",
    "lineNumber": 3,
    "endLine": 5
  },
  "state": "resolved",
  "comments": [
    {
      "id": "9a41…",
      "threadId": "5f0c…",
      "author": {
        "kind": "agent",
        "backendId": "codex",
        "model": null,
        "displayName": "codex"
      },
      "content": "Claim",
      "createdAt": 1757740000.25
    }
  ],
  "resolve": {
    "actor": {
      "kind": "agent",
      "backendId": "claude",
      "model": null,
      "displayName": "claude"
    },
    "outcome": "accepted",
    "summary": "done",
    "resolvedAt": 1757740100.5
  },
  "createdAt": 1757740000.25,
  "updatedAt": 1757740100.5,
  "version": 2,
  "canResolve": false,
  "metadata": {
    "owner": "implementer",
    "blocking": true,
    "round": 3
  }
}
```

| キー | 内容 |
|---|---|
| `worktreeName` | Thread が属する workspace の worktree path |
| `author` / `actor` | `kind` は `agent` / `human`。人間の場合は `backendId` と `model` が `null`、`displayName` が `Human` |
| `target` | file を持たない Thread では 3 キーとも `null` |
| `state` | `open` / `resolved` |
| `resolve` | open の Thread では `null` |
| `version` | Thread に適用された履歴の件数 |
| `canResolve` | open なら `true` |
| `metadata` | Thread の今のメタ情報。値は書いたときの型（文字列、真偽値、整数）で出る。メタ情報を持たない Thread では `{}` |

## 補完

`releash completion zsh`（bash / fish / powershell / elvish も対応）で補完スクリプトを stdout に出します。サーバの起動は不要です。

## 終了コード

| コード | 意味 |
|---|---|
| 0 | 成功。help・completion、未起動や互換性の無いサーバの status 表示を含む |
| 1 | コマンドの失敗。対象が無い、サーバによる拒否、接続・互換性・JSON 入力・I/O の失敗 |
| 2 | clap による引数の構文エラー。必須・排他・引数どうしの関係を含む |
| 3 | `workflow diagnostics` の結果に severity `error` の診断が1件以上ある |

失敗は stderr に出ます。`--json` の出力モードでは `{"error":{"code":"not_found","message":"…"}}` の形です。code は Connect の標準コード名です。`output submit --json` は入力の JSON を渡す引数です。

hook は結果によらず終了コード 0、stdout は `{}` です。失敗の説明は stderr に出ます。

## サーバ未起動時の挙動

workflow・review・hook は、data dir の `client-api.json` から接続し、`GetServerInfo` で同一性と protocol の互換性を確認します。release は互換性の判定に使いません。

発見ファイルが無い、古い、壊れている、または接続できない場合は `unavailable` です。protocol が異なる場合、workflow・review は `failed_precondition`、終了コード 1 です。サーバが古ければ `releash server restart` を、クライアントが古ければクライアントの更新を案内します。`status` も同じ案内を表示します。RPC が `unimplemented` を返す場合も `releash server restart` を案内します。コマンドは event store を直接読み書きしません。

`status` の読み取りは接続と互換判定にも使う `GetServerInfo` の応答を使います。その他の読み取りは購読の最初の snapshot または failure を受け取って閉じます。書き込みと診断は単発の RPC を使います。

## 環境変数

### CLI が読む環境変数

| 変数 | 対象 | 内容 |
|---|---|---|
| `RELEASH_DATA_DIR` | 全コマンド | data dir。未設定または空文字なら既定値 |
| `RELEASH_WORKTREE_PATH` | `review list` | `--session-id` を省略したときの対象 worktree |

### Releash が子プロセスに注入する環境変数

| 変数 | Session（provider TUI） | Terminal パネルの shell | Command Node |
|---|---|---|---|
| `PATH` | `{data_dir}/bin` を先頭に追加 | `{data_dir}/bin` を先頭に追加 | `{data_dir}/bin` を先頭に追加 |
| `RELEASH_DATA_DIR` | data dir | data dir | data dir |
| `RELEASH_SESSION_ID` | AgentSession の id | — | — |
| `RELEASH_BASE_BRANCH` | worktree の base branch（決まる場合） | — | worktree の base branch（決まる場合） |
| `RELEASH_WORKFLOW_EXECUTION_ID` | workflow の Session は WorkflowExecution の id。単独 Session は — | — | WorkflowExecution の id |
| `RELEASH_NODE_EXECUTION_ID` | — | — | NodeExecution の id |
| `RELEASH_WORKTREE_PATH` | Session が作業する worktree path | shell を開いた worktree path | Node が実行される worktree path |
| `RELEASH_PTY_ID` | terminal の id | terminal の id | — |
| `RELEASH_PROVIDER_LIFECYCLE_*` | provider hook 用 | — | — |

Command Node には、workflow 定義の `env` も加わります。`env` に `PATH` を宣言しても、その値は Command Node に渡りません。

### agent からの使い方

CLI は `RELEASH_SESSION_ID` などを自動では読みません。instruction やコマンドで明示的に渡します。

Session から:

```sh
releash review list --session-id "$RELEASH_SESSION_ID" --state open --json
releash review create --session-id "$RELEASH_SESSION_ID" --content "根拠" --file src/main.rs --line 3 --json
```

Command Node から:

```sh
releash workflow status "$RELEASH_WORKFLOW_EXECUTION_ID" --json
releash review list --state open --json
```

2 行目は `--session-id` を省略しているため、`RELEASH_WORKTREE_PATH` の worktree が属する workspace の Thread を対象にします。

Terminal パネルの shell から:

```sh
releash review list --state open --json
```

Terminal パネルの shell でも、`--session-id` を省略すると、`RELEASH_WORKTREE_PATH` の worktree が属する workspace の Thread を対象にします。

## 現状の不揃い

- `--json` のキー命名が揃っていません。`workflow status` と `review` の全コマンドは camelCase、`workflow output get` と `workflow diagnostics` は snake_case です。列挙値はどれも snake_case です。
- `workflow output submit` の `--json` は出力形式の指定ではなく、提出する Artifact の値の入力です。出力は常に `submitted: …` の 1 行です。
- `review history` の既定の出力は、内部の debug 表現（`ThreadCreated { id: "…", thread_id: "…", … }` のような形）です。機械処理には `--json` を使ってください。
- 既定の出力で、Thread の state の表記が揃っていません。`review list` は `open` / `resolved`、`review get` / `create` / `comment` / `resolve` は `Open` / `Resolved` です。

## `releash hook receive`

`releash hook receive --provider <claude | codex>` は、Releash が provider（Claude / Codex）に設定する hook から呼ばれる専用の入口です。`--help` の一覧には出ず、手動で使うものではありません。
