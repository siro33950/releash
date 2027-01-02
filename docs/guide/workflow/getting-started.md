---
description: 初めて workflow 定義を書くときに読む。1 つの定義を書いて置き、検査して起動するまでを通す。
---

# 最初の workflow

このページでは、起動時に入力した依頼文を Session が要約し、その要約を Command が出力する workflow を作ります。
定義を書き、置き場所に置き、検査してから起動します。

## 用語

**workflow** は、agent の作業と shell のコマンドを組み合わせた手順の定義です。
定義は、手順の部品である **Node** の集まりです。
Node には次の 4 種類があります。

| 種類 | 働き |
| --- | --- |
| Session | provider の CLI（Claude Code か Codex）を起動し、agent に作業させる |
| Command | shell のコマンドを 1 回実行する |
| Sequence | 子の Node を順に動かす |
| Fanout | 子の Node を並列に動かす |

Node は、完了すると **Artifact**（JSON の object）を残します。
後の Node は、Artifact を入力として受け取ったり、分岐の条件に使ったりします。
Artifact の形は **Contract** で宣言します。

## 定義を書く

次の定義を `summarize-request.yml` として保存します。
拡張子を除いたファイル名 `summarize-request` が、workflow の名前になります。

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
      prompts:
        user:
          - prompts/summarize.md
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

実行は `main` という名前の Node から始まります。
この定義では、次の順に動きます。

1. `main` は Sequence なので、先頭の子 `summarize` から動かします。
2. `summarize` の input `task` には、起動時に入力した依頼文 `request` が入ります。
3. `summarize` の agent は、Contract `summary` に合う Artifact を提出して完了します。
4. `main` は、`summarize` の `next` に書いた `print_summary` へ進みます。
5. `print_summary` の input `result` には、`summarize` の Artifact が入ります。コマンドは、その `text` を環境変数 `TEXT` で受け取って出力します。
6. `print_summary` の `next` は `exit` なので、`main` が完了し、実行が終わります。

Node が受け取る値は、その Node の `input` に宣言します。
値の出どころは、その Node を子に置く親の `inputs` に書きます。
この分け方により、同じ Node を別の親に置いても、Node の宣言は変わりません（[値の受け渡し](./guides/wiring.md)）。

## agent への指示を書く

`summarize` の `prompts.user` に書いたファイルの本文が、agent への最初の指示になります。
次の本文を `prompts/summarize.md` として保存します。

```markdown
# request を要約する

input の `task` の依頼を 3 行以内で要約する。
```

本文には、input の値を埋め込みません。
Releash が、本文の後に input の値と、Artifact を提出する手順を足して、agent に渡します（[Session](./guides/sessions.md)）。

## 置く

2 つのファイルを、利用者の層 `~/.releash/` に置きます。

```text
~/.releash/
├── summarize-request.yml
└── prompts/
    └── summarize.md
```

リポジトリの中に置く場合は、worktree の直下の `.releash/` に置きます。
どの層に置くかと、同じ名前の定義があるときにどれが使われるかは、[置き場所と名前](./guides/files.md) にあります。

## 検査する

サーバの起動中に、次のコマンドで定義を検査します。

```bash
releash workflow diagnostics --dir ~/.releash
```

誤りがあると、その位置と内容が出ます。
たとえば、`env` の `TEXT` を `result.body` と書き間違えると、次の Diagnostic が出ます。
Contract `summary` に `body` という field が無いからです。

```text
error WFR001 27:9 [workflow=summarize-request, node=print_summary, field=command.env.TEXT, user:summarize-request.yml]: unresolved reference 'result.body'
```

`error` の Diagnostic が 1 つでもある定義は起動できません。
コードの意味と出力の読み方は、[Diagnostic](./reference/diagnostics.md) にあります。

## 起動する

worktree を選んで `summarize-request` を起動し、依頼文を入力します。
Session の agent が要約を提出すると、`print_summary` が要約を出力して、実行が終わります。

## 次に読むもの

- 書ける field の一覧: [定義の言語](./reference/workflow-language.md)
- 分岐とループ: [進む先](./guides/edges.md)
- 並列: [並列](./guides/fanout.md)
- 人の承認を挟む: [承認](./guides/approval.md)
- 定義を Lua で書く: [Lua で書く](./guides/lua.md)
