---
description: Node が残す Artifact の形と、その形を Contract で宣言する書き方を知りたいときに読む。
---

# Artifact と Contract

**Artifact** は、Node が完了したときに残す JSON の object です。
後の Node は、Artifact を input として受け取り（[値の受け渡し](./wiring.md)）、分岐の条件にも使います（[進む先](./edges.md)）。
**Contract** は、Artifact と input の型です。

## Node の種類ごとの Artifact

Session と Command は、`artifact` に書いた Contract で Artifact の形を宣言します。
Sequence と Fanout の Artifact は、子の Artifact から決まるので、`artifact` を書けません。
書くと `WFS002` です。

### Session

`artifact` を宣言した Session の agent は、その Contract に合う JSON を提出しないと完了できません。

```json
{ "title": "ログイン画面を直す", "steps": ["原因を調べる", "修正する"], "risk": "low" }
```

`artifact` を宣言しない Session は、Artifact を持ちません。
ただし、置いた要素に `isolated: true` を書くと、`worktree` だけを持つ Artifact を残します（[worktree の隔離](./worktrees.md)）。

### Command

Command の Artifact は、標準の結果の field（`ok`、`exit_code`、`stdout`、`stderr`、`duration`）と、宣言した Contract の field を、1 つの object にしたものです（[Command](./commands.md)）。

### Sequence

Sequence の Artifact は、その実行で通った子の Artifact を、子の名前をキーにして集めた object です。
各キーの値は、子の Artifact そのものです。

```json
{ "run_tests": { "ok": true, "exit_code": 0, "stdout": "", "stderr": "", "duration": 900 }, "publish": { "version": "1.0.0" } }
```

- 通らなかった子と、Artifact を持たない子は、キーに現れません。該当する子が無ければ、空の object です。
- ループで同じ子を何度も通った場合は、最後の Artifact が残ります。

### Fanout

Fanout の Artifact は、子の Artifact を、子の名前をキーにして集めた object です。
`each` を書いた子のキーの値は、0 から始まる要素の番号の文字列をキーにして、回ごとの Artifact を集めた object です（[並列](./fanout.md)）。

```json
{ "lint": { "ok": true, "exit_code": 0, "stdout": "", "stderr": "", "duration": 900 }, "review_one": { "0": { "approved": true }, "1": { "approved": false } } }
```

- Artifact を持たない子のキーは残り、値が `null` になります。
- `each` の配列が空で 1 回も動かなかった子のキーの値は、空の object `{}` です。

## Contract を書く

Contract は、`schemas` に名前を付けて宣言し、その名前で参照します。
Lua では、`r.schema.*` が返す値で参照します。

```yaml
schemas:
  step-text: string
  plan:
    type: object
    properties:
      title: string
      steps:
        type: array
        items: step-text
      risk:
        type: string
        enum:
          - low
          - high
    required:
      - title
      - steps
      - risk
```

```lua
local plan = r.schema.object{
  name = "plan",
  properties = {
    title = r.schema.string{},
    steps = r.schema.array{ items = r.schema.string{} },
    risk = r.schema.string{ enum = { "low", "high" } },
  },
  required = { "title", "steps", "risk" },
}
```

| 型 | 書き方 | 規則 |
| --- | --- | --- |
| `object` | `properties`（field 名をキーにした Contract）、`required`（field 名のリスト） | `required` の field は、同じ object の `properties` に無ければならない |
| `array` | `items`（要素の Contract） | YAML では、同じ `schemas` にある Contract の名前を書く |
| `string` | `enum`（任意） | `enum` は空にできない。`enum` を持たない string は、`string` とだけ書ける |
| `boolean`、`integer`、`number` | 追加の指定は無い | |

- `properties` の中の Contract は、同じ書き方で入れ子にできます。
- `items` と、Node の `artifact` と型付きの `input` が参照する Contract は、同じ `schemas` に無ければなりません。無い名前は `WFR001` です。
- Contract に書けるのは、上の field だけです。JSON Schema のほかの keyword は書けません。
- Lua で `name` を付けない Contract の扱いは、[Lua で書く](./lua.md) にあります。

## Artifact の Contract の規則

- Session と Command の `artifact` の Contract は、`object` です。ほかの型は `WFS004` です。
- 分岐の条件に使う field は、`properties` に宣言します。`required` でなくてかまいません。値が無いときの進み方は [進む先](./edges.md) にあります。
- Releash が Artifact に加える field は、Contract の直下に宣言できません。すべての Node の `worktree` と、Command の `ok`、`exit_code`、`stdout`、`stderr`、`duration` です。宣言すると `WFN002` です。
