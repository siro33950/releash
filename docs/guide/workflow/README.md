---
description: workflow 定義の文書のうち、どのページを読めばよいかを探すときに読む。
---

# workflow 定義

Releash の workflow 定義を書く人に向けた文書です。
初めて書く場合は、[最初の workflow](./getting-started.md) から読んでください。

## リファレンス

| ページ | いつ読むか |
| --- | --- |
| [定義の言語](./reference/workflow-language.md) | 定義に書ける field、書ける場所、値を引くとき |
| [Diagnostic](./reference/diagnostics.md) | Diagnostic のコードの意味と、診断の出力の読み方を知りたいとき |

## ガイド

| ページ | いつ読むか |
| --- | --- |
| [最初の workflow](./getting-started.md) | 初めて定義を書くとき |
| [置き場所と名前](./guides/files.md) | 定義と prompts のファイルを置くとき、同じ名前のファイルがあるとき、リポジトリの定義を読ませるとき |
| [子の置き方](./guides/children.md) | Node を Sequence と Fanout の子に置くとき、同じ Node を複数の場所で使うとき |
| [値の受け渡し](./guides/wiring.md) | Node に値を渡すとき、前の Node の Artifact を参照するとき |
| [Artifact と Contract](./guides/artifacts.md) | Node が残す値の形を知りたいとき、その形を宣言するとき |
| [進む先](./guides/edges.md) | 分岐とループを書くとき |
| [並列](./guides/fanout.md) | 子を並列に動かすとき、配列の要素ごとに子を動かすとき |
| [Session](./guides/sessions.md) | agent の provider、権限、指示を決めるとき |
| [Command](./guides/commands.md) | shell のコマンドを実行するとき |
| [会話の引き継ぎ](./guides/conversations.md) | 同じ Session を呼び直したときの会話を決めるとき |
| [承認](./guides/approval.md) | 人の承認を挟むとき |
| [worktree の隔離](./guides/worktrees.md) | 呼び出しを専用の worktree で動かすとき |
| [Lua で書く](./guides/lua.md) | 定義を Lua で書くとき、関数で部品を作るとき |
| [起動の失敗と利用者の操作](./guides/failures.md) | 起動に失敗したとき、Retry、Terminal、アーカイブ、復元の振る舞いを知りたいとき |

CLI のコマンドは [Releash CLI](../cli.md) にあります。
定義の言語を変えるときの原則は、[workflow 定義の言語の設計原則](../../design/WORKFLOW_LANGUAGE.md) にあります。
