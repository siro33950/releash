---
description: 定義に書ける field、書ける場所、値を引くときに読む。
---

# 定義の言語

workflow 定義は、YAML か Lua のファイルです。
サーバは、どちらの定義も同じ内容に読み込み、同じ検査を行います。
このページは、書ける field を 1 行ずつ並べた表と、その field を説明するページへのリンクです。
初めて定義を書く場合は、[最初の workflow](../getting-started.md) から読んでください。

```yaml
description: request を要約し、要約文を出力する
nodes:
  main:
    sequence:
      children:
        - summarize:
            inputs:
              task: request
            next: print_summary
        - print_summary:
            inputs:
              result: summarize
            next: exit
  summarize:
    session:
      provider: claude
    input:
      - task
    artifact: summary
  print_summary:
    command:
      run: 'printf "%s\n" "$TEXT"'
      env:
        TEXT: result.text
    input:
      - result: summary
schemas:
  summary:
    type: object
    properties:
      text: string
    required:
      - text
```

Lua は YAML と同じ名前を使います。
表の「Lua」の列は、同じ field を Lua で書く場所です。
Lua だけの書き方は [Lua で書く](../guides/lua.md) にあります。

## 定義の全体

| field | 値 | Lua | 説明 |
| --- | --- | --- | --- |
| `description` | 必須。文字列。一覧に表示する説明 | `r.workflow{ description }` | [最初の workflow](../getting-started.md) |
| `nodes` | 必須。Node 名をキーにした map。空にできない。`main` が必要 | `r.workflow{ main }` に渡した Node から辿った Node | [子の置き方](../guides/children.md) |
| `schemas` | 任意。Contract 名をキーにした map | `r.schema.*` の値 | [Artifact と Contract](../guides/artifacts.md) |

workflow の名前は、定義のファイルの拡張子を除いた名前です。
定義の中には書きません（[置き場所と名前](../guides/files.md)）。

## Node

Node は、`nodes` の直下に 1 回だけ宣言します。
Node は、種類を決める field をちょうど 1 つ持ちます。

| 種類の field | Node の働き | Lua | 説明 |
| --- | --- | --- | --- |
| `session` | provider の CLI と対話して作業する | `r.session{}` | [Session](../guides/sessions.md) |
| `command` | shell のコマンドを 1 回実行する | `r.command{}` | [Command](../guides/commands.md) |
| `sequence` | 子を順に動かす | `r.sequence{}` | [子の置き方](../guides/children.md)、[進む先](../guides/edges.md) |
| `fanout` | 子を並列に動かす | `r.fanout{}` | [並列](../guides/fanout.md) |

種類の field と同じ階層に書ける field は、次の 2 つです。

| field | 書ける Node | 値 | Lua | 説明 |
| --- | --- | --- | --- | --- |
| `input` | すべて | 受け取るパラメータのリスト | `input = { r.input(...) }` | [値の受け渡し](../guides/wiring.md) |
| `artifact` | Session、Command | Contract 名 | `artifact = <Contract>` | [Artifact と Contract](../guides/artifacts.md) |

## 種類ごとの設定

種類ごとの設定は、種類の field の中に書きます。

| field | 種類 | 値 | 説明 |
| --- | --- | --- | --- |
| `provider` | `session` | 必須。`claude`、`codex` | [Session](../guides/sessions.md) |
| `model` | `session` | 任意。provider の CLI に渡すモデル名 | [Session](../guides/sessions.md) |
| `permission` | `session` | 任意。`manual`、`auto`、`bypass`、`read-only` | [Session](../guides/sessions.md) |
| `prompts.system` | `session` | 任意。ファイルのパスのリスト | [Session](../guides/sessions.md) |
| `prompts.user` | `session` | 任意。ファイルのパスのリスト | [Session](../guides/sessions.md) |
| `run` | `command` | 必須。空でない文字列 | [Command](../guides/commands.md) |
| `env` | `command` | 任意。環境変数名をキーにした、input の参照の map | [Command](../guides/commands.md) |
| `children` | `sequence`、`fanout` | 必須。子の要素のリスト。空にできない | [子の置き方](../guides/children.md) |

Lua では、同じ名前の引数を builder に渡します。
`children` の要素は、どれも `r.child{}` で書きます。

## 子の要素

子の要素は、`children` に書く Node 名です。
Node 名だけを書くか、Node 名をキーにした map に次の field を書きます。
Lua では、同じ名前の引数を `r.child{}` に渡します。

| field | Sequence の子 | Fanout の子 | 値 | 説明 |
| --- | --- | --- | --- | --- |
| `inputs` | 書ける | 書ける | パラメータ名をキーにした、供給元の map | [値の受け渡し](../guides/wiring.md) |
| `next` | 必須 | 書けない | 次に進む先 | [進む先](../guides/edges.md) |
| `loop_guard` | 書ける | 書けない | `max_iterations`（1 以上）と `on_exhausted` | [進む先](../guides/edges.md) |
| `each` | 書けない | 書ける | 配列を指す参照 | [並列](../guides/fanout.md) |
| `lifetime` | Session を指す要素だけ | 書けない | `transient`、`scoped`、`singleton` | [会話の引き継ぎ](../guides/conversations.md) |
| `approval` | 書ける | 書ける | `true`、`false`。省略は `false` | [承認](../guides/approval.md) |
| `isolated` | 書ける | 書ける | `true`、`false`。省略は `false` | [worktree の隔離](../guides/worktrees.md) |

## 進む先

`next` に書けるのは、次の 4 つの形です。

| 形 | 書き方 | Lua | 説明 |
| --- | --- | --- | --- |
| Node | `next: <Node>` | `next = <Node>` | [進む先](../guides/edges.md) |
| 終了 | `next: exit` | `next = r.exit` | [進む先](../guides/edges.md) |
| 真偽の分岐 | `next` に `check`、`pass`、`fail` | `next = { check, pass, fail }` | [進む先](../guides/edges.md) |
| 列挙の分岐 | `next` に `match`、`cases`、`default` | `next = { match, cases, default }` | [進む先](../guides/edges.md) |

## 供給元

`inputs` の値に書ける供給元は、次のとおりです。

| 供給元 | 書ける要素 | Lua | 説明 |
| --- | --- | --- | --- |
| `request` | すべて | `r.request` | [値の受け渡し](../guides/wiring.md) |
| `<兄弟の Node>`、`<兄弟の Node>.<field>...` | Sequence の子 | Node の値、`<Node>.<field>` | [値の受け渡し](../guides/wiring.md) |
| `<親のパラメータ>`、`<親のパラメータ>.<field>...` | すべて | `r.input()` の値 | [値の受け渡し](../guides/wiring.md) |
| `item`、`item.<field>...` | `each` を書いた Fanout の子 | `r.item` | [並列](../guides/fanout.md) |

## Contract

`schemas` の値に書ける field は、次のとおりです。

| field | 型 | 値 | Lua | 説明 |
| --- | --- | --- | --- | --- |
| `type` | すべて | `object`、`array`、`string`、`boolean`、`integer`、`number` | `r.schema.<型>` | [Artifact と Contract](../guides/artifacts.md) |
| `properties` | `object` | field 名をキーにした Contract の map | `properties` | [Artifact と Contract](../guides/artifacts.md) |
| `required` | `object` | `properties` にある field 名のリスト | `required` | [Artifact と Contract](../guides/artifacts.md) |
| `items` | `array` | 同じ `schemas` にある Contract 名 | `items` | [Artifact と Contract](../guides/artifacts.md) |
| `enum` | `string` | 空でない文字列のリスト | `enum` | [Artifact と Contract](../guides/artifacts.md) |

`enum` を持たない `string` は、`type: string` の代わりに、値に `string` とだけ書けます。

## 誤った field

サーバは、定義の誤りを、型、参照の解決、名前の規則の 3 つで見つけます。
どの field にも、次の規則が当たります。

- 表に無い field と、その場所に書けない field を書くと、`WFS002` です。Node の宣言に書いた `approval` と `isolated`、Fanout の子に書いた `next` が、これに当たります。
- 必須の field が無いと、`WFS003` です。
- 値の形か範囲が違うと、`WFS004` です。
- 旧い書き方と、同じ意味の別名は受け付けません。どれも上の 3 つのどれかになります。
- Lua の定義の内容の誤りは、同じ内容の YAML の定義の誤りと、同じコードと文言になります。Lua の書き方の誤りは、[Lua で書く](../guides/lua.md) にあります。

コードの一覧は [Diagnostic](./diagnostics.md) にあります。

## 名前

名前の規則は、書く場所によらず同じです。

| 名前 | 規則 | 誤り |
| --- | --- | --- |
| workflow 名、Node 名、input のパラメータ名、Contract 名、Contract の field 名 | 先頭が ASCII 英数字、2 文字目以降が ASCII 英数字、`-`、`_` | `WFN001` |
| 参照の field path の各段 | 同上 | `WFN001` |
| Command の環境変数名 | `[A-Za-z_][A-Za-z0-9_]*`。`RELEASH_` で始まる名前は使えない | `WFS004` |

次の語は、それぞれの名前に使えません。
使うと `WFN002` です。

| 名前 | 使えない語 |
| --- | --- |
| Node 名 | `exit`、`request`、`item`、`worktree` |
| input のパラメータ名 | `request`、`item` |
| Contract 名 | `request` |
| Artifact の Contract の直下の field | すべての Node で `worktree`。Command ではさらに `ok`、`exit_code`、`stdout`、`stderr`、`duration` |

Node 名に使えない 4 語は、参照の中で Node 名と区別できない語です。

| 語 | 参照の中での意味 |
| --- | --- |
| `exit` | 辺の行き先に書くと、Sequence を終える |
| `request` | 配線の供給元に書くと、起動時の依頼文を指す |
| `item` | 配線の供給元に書くと、`each` で動かすその回の要素を指す |
| `worktree` | 隔離した Sequence と Fanout の Artifact で、子の名前と同じ階層にある worktree の情報を指す |

種類の名前（`session` など）と field の名前（`next`、`approval` など）は、Node 名に使えます。

## 上限

| 対象 | 上限 | 超えたとき |
| --- | --- | --- |
| 1 つの定義の Node の数 | 256 | `WFS004` |
| 1 つの Fanout の `children` の要素の数 | 64 | `WFS004` |
| Command の Artifact の `stdout` と `stderr` | 100KB | 超えた分を切り詰め、末尾に `... (truncated)` を付ける |
| Session も Command も始まらないまま続けて完了できる、動かす子が 0 件の Fanout の数 | 1,000 | 次の 1 件の完了で、実行が失敗する（[並列](../guides/fanout.md)） |
| Lua の評価のメモリ | 64MB | `WFS010` |
| Lua の評価の命令数 | 50,000,000 | `WFS010` |
| Lua の 1 回の評価で builder が作る値の数 | 100,000 | `WFS010` |
