---
description: Node を宣言して Sequence と Fanout の子に置くとき、同じ Node を複数の場所で使うとき、main から届かない Node がどう扱われるかを知りたいときに読む。
---

# 子の置き方

Node は、`nodes` の直下に 1 回だけ宣言します。
Sequence と Fanout は、`children` に Node の名前を並べて、その Node を子に置きます。
Node の宣言には、その Node を何に使うか（種類と設定、`input`、`artifact`）を書きます。
置いた要素には、その置き場所での動かし方（配線、進む先、承認、隔離など）を書きます。

```yaml
nodes:
  main:
    sequence:
      children:
        - make_plan:
            inputs:
              task: request
            next: checks
        - checks:
            next: exit
  checks:
    fanout:
      children:
        - lint
        - test
  make_plan:
    session:
      provider: claude
    input:
      - task
  lint:
    command:
      run: 'pnpm lint'
  test:
    command:
      run: 'pnpm test'
```

## 要素の 2 つの形

`children` の要素は、次のどちらかで書きます。

| 形 | 例 | 意味 |
| --- | --- | --- |
| 名前 | `- lint` | `nodes` の Node を置く |
| 名前をキーにした map | `- make_plan:` の下に `next` など | `nodes` の Node を置き、この置き場所での指定を書く |

- field を 1 つも持たない map は、名前だけの形と同じ意味です。
- Sequence の子は `next` が必須なので、map の形で書きます。
- 要素に書ける field と、Sequence の子と Fanout の子の違いは、[子の要素](../reference/workflow-language.md#子の要素) の表にあります。表に無い field と、その親の子に書けない field は `WFS002` です。
- Lua では、どの要素も `r.child{ node = ..., ... }` で書きます。`node` には、builder をその場で呼んで渡してもかまいません。

## Sequence と Fanout

- Sequence は、`children` の先頭の要素から動かし、要素ごとに書いた `next` の先へ進みます（[進む先](./edges.md)）。
- Fanout は、`children` の要素を並列に動かします（[並列](./fanout.md)）。
- Sequence と Fanout の子には、4 種類のどの Node も置けます。Sequence の中に Fanout を置くように、入れ子にできます。
- `children` は空にできません。Sequence と Fanout の設定に書くのは、`children` だけです。

## 同じ Node を複数の場所に置く

同じ Node を、複数の Sequence や Fanout の子に置けます。
宣言は 1 つのままです。

- 呼び出すたびに、その置き場所の要素に書いた指定に従って動きます。同じ Node でも、ある親では承認を求め、別の親では求めない、という書き分けができます。
- 親ごとに、その親が呼び出した子の Artifact を集めます。
- 同じ `children` に同じ名前を 2 回書くと、`WFN003` です。
- Lua では、同じ Node の値を、複数の親の `r.child` に渡します。関数で別々の Node を作る書き方は、[Lua で書く](./lua.md) にあります。

## 循環

`children` を辿って自分に戻る Node があると、`WFR001` です。
`main` から届く Node の子に `main` を置くと循環するので、誤りになります。
`main` から届かない Node の子に `main` を置いても、循環しなければ誤りになりません。

## main から届かない Node

`main` から `children` を辿って届かない Node は、実行されません。
届かないこと自体は、誤りになりません。
ただし、届かない Node の宣言も、届く Node と同じ検査を受けます。

Sequence の先頭の要素から `next` と `on_exhausted` を辿って届かない子も、誤りになりません。

Lua の定義には、`main` から `r.child` を辿って届く Node だけが入ります。
