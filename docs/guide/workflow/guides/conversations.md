---
description: 同じ Session を呼び直したときに、前の会話を続けるか新しく始めるかを決めるときに読む。
---

# 会話の引き継ぎ

同じ Session を呼び直したときに会話を引き継ぐ範囲は、Sequence の `children` でその Session を置く要素の `lifetime` に書きます。
Session の宣言には書きません。

| 値 | 会話の範囲 |
| --- | --- |
| `transient`（省略と同じ） | 呼ぶたびに新しい会話 |
| `scoped` | その要素を持つ Sequence の 1 回の実行の中で 1 つ。Sequence を実行し直すと、新しい会話で始まる |
| `singleton` | その Session について、実行木全体で 1 つ |

ほかの値は `WFS004` です。

次の例では、計画、実装、レビューの順に進み、レビューから計画に戻ります。
戻っても、各担当は自分の前の会話を続けます。
`main` は 1 回しか動かないので、`scoped` の会話は実行木の最後まで続きます。

```yaml
description: 計画、実装、レビューを繰り返す
nodes:
  main:
    sequence:
      children:
        - plan:
            lifetime: scoped
            next: implement
        - implement:
            lifetime: scoped
            next: review
        - review:
            lifetime: scoped
            loop_guard:
              max_iterations: 3
              on_exhausted: done
            next: plan
        - done:
            next: exit
  plan:
    session:
      provider: claude
      prompts:
        user:
          - prompts/plan.md
  implement:
    session:
      provider: claude
      prompts:
        user:
          - prompts/implement.md
  review:
    session:
      provider: claude
      prompts:
        user:
          - prompts/review.md
  done:
    command:
      run: "true"
```

```lua
r.child{ node = plan, lifetime = "scoped", next = implement }
```

例を使うには、利用者の層の `prompts/` に、各担当の指示を `plan.md`、`implement.md`、`review.md` として置きます。

## 書ける場所

- `lifetime` を書けるのは、Session を置く Sequence の子だけです。Command、Sequence、Fanout を置く要素に書くと `WFS002` です。これらは会話を持たないからです。
- Fanout の子には書けません（`WFS002`）。
- Session の宣言に書くと、未知の field として `WFS002` です。

## 同時に動きうる singleton

同じ Session を `singleton` で呼ぶ 2 つの呼び出しが同時に動きうる定義は、`WFR001` です。
同時に動く 2 つの呼び出しは、どちらが後に動くかが定義から決まらず、後の呼び出しが引き継ぐ相手も決まらないからです。
次の 2 つの場合が、これに当たります。

- `singleton` で呼ぶ 2 つの要素の、`main` からの経路が、Fanout の異なる子で分かれる。
- 経路の途中に、`each` を書いた子がある。

サーバは、この判定を定義の構造だけで行います。
片方の枝が分岐でその Session を呼ばない場合も、`each` の配列が実行時に 1 件しかない場合も、誤りになります。

`scoped` の呼び出しは、同時には動きません。
1 つの Sequence の子は順に動き、同じ Session は 1 つの `children` に 1 回だけ書けるからです。

## 書けないこと

- すぐ上の親ではない、途中の祖先の Sequence の 1 回の実行を範囲にすること。範囲は、すぐ上の親の Sequence か、実行木全体のどちらかです。
- 並列の枝の間で、同じ会話を共有すること。会話が積まれる順が実行ごとに変わり、担当の振る舞いを追えなくなるからです。
- `each` の要素ごとの会話を、回をまたいで続けること。要素を回をまたいで見分ける手段が無いからです。

Fanout の子の会話を、外側のループの回をまたいで続けたい場合は、子を Sequence で包み、その中の要素に `singleton` を書きます。

## 作業場所

会話を引き継ぐ呼び出しも、ほかの呼び出しと同じく、今回の呼び出しの作業場所で動きます。
置いた要素に `isolated: true` を書いた場合は新しい worktree で、書かない場合は今回の親の worktree で動きます（[worktree の隔離](./worktrees.md)）。
前の呼び出しが使った worktree は使いません。
たとえば、`isolated: true` で置いた Sequence を実行し直すと、その中の `singleton` の Session は、前の会話を引き継いだまま新しい worktree で動きます。

会話を引き継いで provider を起動し直すとき、`prompts.system` の本文は渡り直し、`prompts.user` の本文は渡りません（[Session](./sessions.md)）。
