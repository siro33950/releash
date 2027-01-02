---
description: Sequence の子が次にどこへ進むか、Artifact の値で分岐する書き方、ループを回数で止める書き方を知りたいときに読む。
---

# 進む先

Sequence の子は、完了すると、その要素の `next` に書いた先へ進みます。
`next` は、Sequence のどの子にも必須です。
並べた順に次の子へ進む場合も書きます。
無いと `WFS003` です。
Fanout の子は並列に動くので、`next` と `loop_guard` を書けません（`WFS002`）。

```yaml
children:
  - tested:
      next:
        check: tested.clean
        pass: reporter
        fail: conductor
  - conductor:
      loop_guard:
        max_iterations: 10
        on_exhausted: reporter
      next:
        match: conductor.decision
        cases:
          retest: tested
          done: reporter
        default: reporter
  - reporter:
      next: exit
```

```lua
r.child{ node = tested, next = { check = tested.clean, pass = reporter, fail = conductor } }
r.child{
  node = conductor,
  loop_guard = { max_iterations = 10, on_exhausted = reporter },
  next = { match = conductor.decision, cases = { retest = tested, done = reporter }, default = reporter },
}
r.child{ node = reporter, next = r.exit }
```

## 4 つの形

| 形 | YAML | Lua | 進み方 |
| --- | --- | --- | --- |
| Node | `next: <Node>` | `next = <Node>` | その Node へ進む |
| 終了 | `next: exit` | `next = r.exit` | Sequence を終える。その Sequence の Node は完了する |
| 真偽の分岐 | `check`、`pass`、`fail` | `{ check, pass, fail }` | `check` の指す boolean が true なら `pass` へ進む。false か、値が無ければ `fail` へ進む |
| 列挙の分岐 | `match`、`cases`、`default` | `{ match, cases, default }` | `match` の指す値に合う `cases` のキーがあれば、その値の行き先へ進む。どのキーにも当たらないか、値が無ければ `default` へ進む |

## 行き先

行き先を書く所（`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted`）には、同じ `children` に名前がある Node か、`exit` を書きます。
その Sequence 自身や、それを含む Sequence など、同じ `children` に無い名前は `WFR001` です。
`exit` は Releash が用意する名前なので、Node 名に使えません。

## 分岐の条件

`check` と `match` には、配線と同じ `<Node>.<field>...` の形で、その要素の Node の Artifact の field を書きます（[値の受け渡し](./wiring.md#field-path)）。
ほかの Node の Artifact を指すと `WFR001` です。

- `check` に書けるのは、boolean の field を 1 つ指す参照だけです。参照でない値は `WFS004`、boolean でない field を指す参照は `WFR001` です。
- `match` の指す field は、`enum` を持つ string です。`cases` のキーには、`enum` の値だけを書きます。`enum` を持たない field を指す参照と、`enum` に無いキーは `WFR001` です。
- `default` は、`cases` が `enum` の値をすべて書いていても必須です。無いと `WFS003` です。
- `check` と `match` の指す field は、Contract の `required` でなくてかまいません。値が無いときの行き先は、`fail` と `default` が決めます。
- Command の `ok` は、宣言しなくても `check` に使えます。
- `artifact` を宣言しない Session の field では、分岐できません。
- Sequence を置く要素では、`<Sequence>.<子>.<field>...` で分岐できます（例: `review_scan.check_full_review_threads.has_open_threads`）。Fanout を置く要素では、`<Fanout>.<子>.<field>...` で分岐できます。

比較や計算の式は書けません。
分岐に使う boolean と列挙の値は、Command か Session の Artifact として作ります。

## ループを回数で止める

前の子へ戻る `next` を書くと、ループになります。
ループを回数で止めるには、ループの中の要素に `loop_guard` を書きます。

- その要素を始めた回数が `max_iterations` に達していると、進行はその要素を始める代わりに、`on_exhausted` の行き先へ進みます。
- `max_iterations` は 1 以上です。1 未満は `WFS004` です。
- `loop_guard` は任意です。ループを作る Sequence でも、書かなくてかまいません。
