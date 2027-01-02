---
description: Command で shell のコマンドを実行するとき、input の値をコマンドに渡すとき、コマンドの出力を Artifact にするときに読む。
---

# Command

Command は、shell のコマンドを 1 回実行する Node です。
コマンドの文字列は `run` に、環境変数は `env` に、どちらも `command` の中に書きます。

```yaml
count_steps:
  command:
    run: 'printf "%s" "$STEPS" | jq "{count: length}"'
    env:
      STEPS: plan.steps
  input:
    - plan: plan
  artifact: step-count
```

```lua
local plan_input = r.input("plan", plan)
local count_steps = r.command{
  name = "count_steps",
  run = [[printf "%s" "$STEPS" | jq "{count: length}"]],
  env = { STEPS = plan_input.steps },
  input = { plan_input },
  artifact = step_count,
}
```

## コマンドの実行

サーバは、`run` の文字列を、worktree を作業ディレクトリにして shell で 1 回実行します。
`run` は空にできません。
`run` の文字列は、書いたとおりに shell に渡ります。
Releash は、`run` に値を埋め込みません。

## 値を渡す

Command は、input の値を環境変数で受け取ります。
`env` には、`<環境変数名>: <パラメータ>` か `<環境変数名>: <パラメータ>.<field>...` を書きます。
`run` の中では、`"$STEPS"` のように、引用符で囲んだ shell の変数として参照します。
信用できない値を、shell の構文に直接つながないためです。

- `env` で参照できるのは、同じ Command が `input` に宣言したパラメータと、その field です。宣言していないパラメータと、型付きのパラメータの Contract に無い field は、誤りです（[値の受け渡し](./wiring.md)）。
- 参照した値が string ならそのまま、string 以外なら 1 行の JSON の文字列が、環境変数の値になります。値を shell は解釈しません。
- 環境変数名は `[A-Za-z_][A-Za-z0-9_]*` です。`RELEASH_` で始まる名前は、Releash が使うので書けません。どちらに反しても `WFS004` です。
- `PATH` を書いても、参照した値は渡りません。コマンドは、Releash が組み立てた `PATH` を受け取ります。

## 結果

Command の Artifact には、宣言しなくても次の field が入ります。

| field | 型 | 内容 |
| --- | --- | --- |
| `ok` | boolean | 終了コードが 0 で、`artifact` を宣言した場合は stdout がその Contract に合ったときに true |
| `exit_code` | integer | 終了コード |
| `stdout` | string | 標準出力。100KB を超えた分を切り詰め、末尾に `... (truncated)` を付ける |
| `stderr` | string | 標準エラー出力。切り詰めは `stdout` と同じ |
| `duration` | integer | 実行時間（ミリ秒） |

`artifact` を宣言した Command は、stdout 全体に 1 つの JSON を出力します。
サーバは、stdout を JSON として読み、Contract に合えば、その field を上の field と同じ object に加えます。

```yaml
record_revision:
  command:
    run: 'jq -n --arg revision "$(git rev-parse HEAD)" ''{revision: $revision}'''
  artifact: revision_info
```

```json
{ "revision": "9e7bdf30...", "ok": true, "exit_code": 0, "stdout": "{\"revision\": \"9e7bdf30...\"}", "stderr": "", "duration": 12 }
```

- 終了コードが 0 でないか、stdout が Contract に合わない場合、Command は `ok: false` で完了します。Node の失敗にはなりません。次にどこへ進むかは、`ok` で分岐して決めます（[進む先](./edges.md)）。
- 上の field と同じ名前の field は、Contract に宣言できません（[Artifact と Contract](./artifacts.md)）。
- コマンドを起動できなかった場合の扱いは、[起動の失敗と利用者の操作](./failures.md) にあります。
