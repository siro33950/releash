---
description: 子を並列に動かすとき、配列の要素ごとに子を動かすとき、要素が 0 件のときにどうなるかを知りたいときに読む。
---

# 並列

Fanout は、`children` の要素を並列に動かし、すべての子が終わると完了します。
`children` の要素は、最大 64 です。

```yaml
checks:
  fanout:
    children:
      - lint
      - review_one:
          each: files
          inputs:
            path: item
  input:
    - files
```

```lua
local files = r.input("files")
local checks = r.fanout{
  name = "checks",
  children = {
    r.child{ node = lint },
    r.child{ node = review_one, each = files, inputs = { path = r.item } },
  },
  input = { files },
}
```

- `each` を書かない子は、1 回動きます。
- `each` を書いた子は、配列の要素の数だけ動きます。
- 1 つの Fanout に、両方を混ぜられます。
- Fanout の子は辺を持たないので、`next` と `loop_guard` を書けません（`WFS002`）。
- Fanout の子は、兄弟の Artifact を受け取れません（[値の受け渡し](./wiring.md)）。
- Fanout の Artifact の形は、[Artifact と Contract](./artifacts.md#fanout) にあります。

## 要素ごとに子を動かす

`each` には、配列を指す参照を書きます。
参照できるのは、Fanout 自身の input と、その field です。
Fanout の外の Artifact は、直接指せません。
外の配列は、Fanout を置く親が、Fanout の input に配線します。

```yaml
main:
  sequence:
    children:
      - list_files:
          next: checks
      - checks:
          inputs:
            files: list_files.files
          next: exit
```

`each` を書いた子は、その回の要素を、`inputs` の供給元 `item`（Lua では `r.item`）で受け取ります。
要素の field は、`item.<field>...` で受け取れます。
`item` は、`each` を書いた子の `inputs` にだけ書けます。

- 参照でない値を `each` に書くと、`WFS004` です。
- `each` が Fanout 自身の input を指さない場合と、指す input の Contract が配列でない場合は、`WFR001` です。Contract の無い input を指す `each` の型は、確かめません。
- 要素を型付きの input で受ける場合、配列の要素の Contract と、その input の Contract が一致しなければなりません。一致しないと `WFR001` です。Lua では、2 つの Contract を名前で比べるので、同じ Contract の値を使います。

```yaml
review_files:
  fanout:
    children:
      - review_one:
          each: files
          inputs:
            path: item
  input:
    - files: file-list
review_one:
  session:
    provider: claude
    prompts:
      user:
        - prompts/review-file.md
  input:
    - path: file-path
  artifact: review
schemas:
  file-path: string
  file-list:
    type: array
    items: file-path
```

## 動かす子が 0 件の Fanout

`each` を書いた子しか無く、どの配列も空の Fanout は、Session も Command も待たずに完了します。
この完了が、Session も Command も始まらないまま 1,000 回続いた後に、動かす子が 0 件の Fanout がもう 1 つ完了しようとすると、実行は失敗します。
`loop_guard` を書かないループの中に、この Fanout がある場合に、実行が止まらなくなるのを防ぐためです。

- Session か Command が 1 つ始まると、回数は 0 に戻ります。
- 置いた要素に `approval: true` を書いた Fanout の呼び出しは、承認を待って完了するので、この回数に数えません。
- これは実行時の制限です。定義の検査ではないので、Diagnostic は出ません。
