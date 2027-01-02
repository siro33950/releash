---
description: Session の provider、モデル、権限、agent に渡す指示を決めるとき、Session がいつ完了するかを知りたいときに読む。
---

# Session

Session は、provider の CLI（Claude Code か Codex）を起動し、agent に作業させる Node です。

```yaml
make_plan:
  session:
    provider: claude
    model: sonnet
    permission: auto
    prompts:
      system:
        - prompts/policies/planning.md
      user:
        - prompts/project-rules.md
        - prompts/make-plan.md
  input:
    - task
  artifact: plan
```

```lua
local task = r.input("task")
local make_plan = r.session{
  name = "make_plan",
  provider = "claude",
  model = "sonnet",
  permission = "auto",
  prompts = {
    system = { "prompts/policies/planning.md" },
    user = {
      "prompts/project-rules.md",
      "prompts/make-plan.md",
    },
  },
  input = { task },
  artifact = plan,
}
```

## provider とモデル

`provider` には `claude` か `codex` を書きます。
`model` に書いた値は、変換せずに provider の CLI の起動設定として渡ります。
`model` の意味は、`permission` を書いたかどうかで変わりません。

## 権限

`permission` は、agent がツールを使うときに確認を求めるかを決めます。
Releash は、次の 4 つの値を、provider ごとの起動オプションに対応させます。

| `permission` | 意味 | claude | codex |
| --- | --- | --- | --- |
| `manual` | ツールを使うたびに人に確認を求める | `--permission-mode default` | `--sandbox workspace-write --ask-for-approval on-request` |
| `auto` | 自動のレビューを挟んで自動で承認する | `--permission-mode auto` | `--approve-for-me` |
| `bypass` | 確認しない | `--permission-mode bypassPermissions` | `--dangerously-bypass-approvals-and-sandbox` |
| `read-only` | 書き込みを許さない | `--permission-mode plan` | `--sandbox read-only --ask-for-approval never` |

- `manual` で確認を求める頻度は、provider の間で同じではありません。claude の `default` では、Claude Code がツールの初回の使用ごとに確認を求めます。codex の `on-request` では、確認が要るかをモデルが判断します。
- claude の `read-only`（`plan`）は、完了のための `releash workflow output submit` も拒否します。そのため、Session は自動では完了しません。完了させるには、人が provider の側で権限を変えます。codex の `read-only` は、この提出を拒否しません。

## agent に渡す指示

agent に渡す文章は、Markdown のファイルに書き、`prompts` にそのパスを書きます。
パスの書き方と探し方は [置き場所と名前](./files.md#session-に渡すファイル) にあります。

| 欄 | 本文の扱い |
| --- | --- |
| `system` | 書いた順につなぎ、最初の指示とは別に provider へ渡す。Claude では system prompt の末尾に足し、Codex では developer の役割の独立したメッセージにする。会話を引き継いで provider を起動し直すときも渡す |
| `user` | 書いた順につなぎ、最初の指示の本文にする。会話を引き継いだ 2 回目以降の呼び出しの指示には入らない |

どちらの欄にも、複数のファイルを書けます。
Session を起動すると、Releash は、次の順に空行で区切ってつないだ 1 つの文章を、最初の指示として agent に渡します。

1. `user` のファイルの本文（書いた順）
2. input の値（パラメータごとの見出しと JSON）
3. 提出する Artifact の形の説明（`artifact` を宣言した場合）
4. 提出の手順

2 から 4 は、Releash が書き足します。
ファイルの本文は、書いたとおりの文字列として渡ります。
本文に input の値を埋め込む書き方はありません。
本文は input をパラメータ名で指し、値は 2 として渡ります。
`system` も `user` も書かない Session は誤りではなく、2 から 4 だけが最初の指示として渡ります。

会話を引き継ぐ範囲は、Session を置く要素の `lifetime` で決めます（[会話の引き継ぎ](./conversations.md)）。

## 完了

agent は、作業を終えると、提出の手順に従って成果を提出し（Submit）、応答を終えます（provider の Stop）。
同じ attempt の Submit と Stop の 2 つが揃うと、Session の呼び出しは完了します。
2 つの順は問いません。
一方だけでは完了しません。

- 提出の手順は、Releash が最初の指示の末尾に書き足します。定義と Session に渡すファイルに書く必要はありません。
- `artifact` を宣言した Session では、Contract に合う Artifact を含む Submit だけが有効です（[Artifact と Contract](./artifacts.md)）。
- 置いた要素に `approval: true` を書くと、2 つが揃った後に人の承認を待ちます（[承認](./approval.md)）。
