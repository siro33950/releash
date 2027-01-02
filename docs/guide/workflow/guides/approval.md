---
description: Node の呼び出しの完了に、人の承認を挟むときに読む。
---

# 承認

Sequence か Fanout の子の要素に `approval: true` を書くと、その呼び出しは、本来の完了条件を満たした後に承認を待ちます（WaitingApproval）。
人が承認（Approve）すると、完了します。

```yaml
description: 報告を承認する
nodes:
  main:
    sequence:
      children:
        - report:
            approval: true
            next: exit
  report:
    session:
      provider: claude
      prompts:
        user:
          - prompts/write-report.md
```

```lua
r.child{ node = report, approval = true, next = r.exit }
```

4 種類のどの Node を置く要素にも書けます。

| Node | `approval: false`（省略と同じ） | `approval: true` |
| --- | --- | --- |
| Session | Submit と provider の Stop が揃うと完了 | 揃った後に Approve で完了 |
| Command | プロセスが終了すると完了 | 終了した後に Approve で完了 |
| Fanout | すべての子が終わると完了 | 終わった後に Approve で完了 |
| Sequence | `exit` に着くと完了 | 着いた後に Approve で完了 |

- 値は `true` か `false` です。ほかの値は `WFS004` です。
- 承認は、Node ではなく置き場所ごとに決めます。同じ Node を 2 つの親に置き、一方だけで承認を求められます（[子の置き方](./children.md)）。
- Node の宣言と、Lua の Node の builder（`r.session{}` など）に書くと、`WFS002` です。
- 実行は `main` を置き場所なしに始めるので、`main` の呼び出しには承認を求められません。
