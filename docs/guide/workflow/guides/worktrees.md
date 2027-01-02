---
description: Node の呼び出しを専用の branch と worktree で動かすとき、その worktree を後の Node に渡すときに読む。
---

# worktree の隔離

実行は、起動時に選んだ worktree で始まります。
Sequence か Fanout の子の要素に `isolated: true` を書くと、その呼び出しは専用の worktree で動きます。

```yaml
main:
  sequence:
    children:
      - implement:
          isolated: true
          next: review
      - review:
          inputs:
            branch: implement.worktree.branch
          next: exit
```

```lua
r.child{ node = implement, isolated = true, next = review }
r.child{ node = review, inputs = { branch = implement.worktree.branch }, next = r.exit }
```

| 値 | 呼び出しの作業場所 |
| --- | --- |
| `false`（省略と同じ） | 親の worktree |
| `true` | attempt ごとに、親の worktree の HEAD から作る新しい branch と worktree |

- 値は `true` か `false` です。ほかの値は `WFS004` です。
- 隔離は、置き場所ごとに決めます。Node の宣言と、Lua の Node の builder に書くと、`WFS002` です。
- `main` は置き場所を持たないので、隔離できません。`main` の全体を隔離するには、`main` の子に Sequence を置き、その要素に `isolated: true` を書きます。
- Sequence か Fanout の呼び出しを隔離すると、その子は同じ worktree で動きます。子の要素にも `isolated: true` を書くと、直近の隔離した worktree から、子の呼び出しごとに新しい worktree を作ります。
- 会話を引き継ぐ Session も、今回の呼び出しの要素の指定に従います（[会話の引き継ぎ](./conversations.md#作業場所)）。

## Artifact の worktree

Releash は、隔離した呼び出しの Artifact に `worktree: { branch, path }` を加えます。
`branch` と `path` は string です。

- `artifact` を宣言しない Session も、隔離すると、`worktree` だけを持つ Artifact を残します。そのため、Sequence の Artifact に現れ、Fanout の Artifact の値は `null` になりません。
- 隔離した Sequence か Fanout の `worktree` は、子の Artifact と同じ階層に入ります。
- 配線と分岐は、`worktree.branch` と `worktree.path` を参照できます。たとえば、`seq.work.worktree.path` は、`seq` の子 `work` の要素に `isolated: true` を書いたときだけ解決できます。書いていない場合は `WFR001` です。
- `worktree` は Releash が加えるキーなので、どの Node の Artifact の Contract にも、直下に宣言できません（`WFN002`）。置いた要素の `isolated` の値にはよりません。

## 作った worktree の扱い

- branch と path は、Artifact を残す前から、Node の詳細、API、CLI に出ます。失敗した後も残ります。
- worktree を作れなかった場合、サーバはその事実を記録し、Node を実行中のままにします。Session と Command の起動に失敗した場合の扱いは、[起動の失敗と利用者の操作](./failures.md) にあります。
- Releash は、隔離した worktree の成果を元の worktree に統合しません。worktree と branch も消しません。統合は、人か後の Node が git で行います。
