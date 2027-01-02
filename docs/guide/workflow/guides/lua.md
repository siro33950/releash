---
description: 定義を Lua で書くとき、関数で部品を作って別の定義から使うとき、Lua だけに出る誤りを直すときに読む。
---

# Lua で書く

Lua の定義は、YAML と同じ定義を作るだけです。
サーバは、作った定義に、YAML と同じ検査を 1 回だけ行います。
どちらで書いても、実行時の振る舞いは変わりません。
field の名前と、決まった候補から選ぶ値は、YAML と同じです（[定義の言語](../reference/workflow-language.md)）。

```lua
local r = require("releash")

local summary = r.schema.object{
  name = "summary",
  properties = { text = r.schema.string{} },
  required = { "text" },
}

local task = r.input("task")
local summarize = r.session{
  name = "summarize",
  provider = "claude",
  prompts = { user = { "prompts/summarize.md" } },
  input = { task },
  artifact = summary,
}

local result = r.input("result", summary)
local print_summary = r.command{
  name = "print_summary",
  run = [[printf "%s\n" "$TEXT"]],
  env = { TEXT = result.text },
  input = { result },
}

return r.workflow{
  description = "request を要約し、要約文を出力する",
  main = r.sequence{
    children = {
      r.child{ node = summarize, inputs = { task = r.request }, next = print_summary },
      r.child{ node = print_summary, inputs = { result = summarize }, next = r.exit },
    },
  },
}
```

この定義は、[最初の workflow](../getting-started.md) の YAML と同じ定義です。

## 評価

- サーバは、`.lua` を、定義を読み込むときに 1 回だけ評価します。workflow の実行中に Lua は評価しません。
- ファイルは、`r.workflow{}` の戻り値を返します。返さないと `WFS010` です。
- 使える標準ライブラリは、`table`、`string`、`math` だけです。ファイルの読み書きなど、外との入出力はできません。
- 評価のメモリ、命令数、builder で作る値の数には上限があります（[上限](../reference/workflow-language.md#上限)）。超えると `WFS010` です。

## API

| API | 戻り値 |
| --- | --- |
| `r.workflow{ description, main }` | workflow |
| `r.session{ name?, provider, model?, permission?, prompts?, artifact?, input? }` | Node |
| `r.command{ name?, run, env?, artifact?, input? }` | Node |
| `r.sequence{ name?, children, input? }` | Node |
| `r.fanout{ name?, children, input? }` | Node |
| `r.child{ node, inputs?, lifetime?, each?, next?, loop_guard?, approval?, isolated? }` | 子の要素 |
| `r.input(name, contract?)` | input |
| `r.request`、`r.item` | 供給元 |
| `r.exit` | 行き先。Sequence を終える |
| `r.schema.object{ name?, properties, required? }` | Contract |
| `r.schema.array{ name?, items }` | Contract |
| `r.schema.string{ enum? }` | Contract |
| `r.schema.boolean()`、`r.schema.integer()`、`r.schema.number()` | Contract |

- builder の値は、参照にだけ使います。決まった候補から選ぶ値は、YAML と同じ文字列で書きます（`provider = "claude"`、`lifetime = "scoped"`）。`approval` と `isolated` は `true` か `false` です。
- `children` の要素は、すべて `r.child{}` で書きます。
- `r.workflow{}` に `name` や `builtin` を渡すと `WFS002` です。workflow の名前はファイル名です。

## 値と名前

Lua では、builder が返す値を変数に入れ、その値で Node と Contract を参照します。
Node、input、`r.request`、`r.item` を、配線の供給元に渡します。
Node と、Contract を付けた input は、`node.field` や `input.field` のように `.` で辿れます。
辿り方の規則は、YAML の field path と同じです（[値の受け渡し](./wiring.md#field-path)）。

- Node の同一性は、builder が返した値で決まります。`name` は名前の表示です。付けた名前は Diagnostic と画面に出て、YAML の Node 名と同じ規則に従います。
- 複数の Node に同じ `name` を付けても、重複の誤りになりません。それぞれが、互いに違う名前を持つ別の Node として読み込まれます。
- `name` を付けない Node には、`node`、`node-2` のような名前が付きます。
- `r.workflow{}` の `main` に渡した Node は、`name` を付けていても `main` という名前で読み込まれます。
- `name` を付けない Contract には、`schema-<番号>` の名前が付きます。Diagnostic の文言には、この名前が出ます。
- `name` を付けない Contract のうち、中身が同じものは、1 つの Contract として読み込まれます。`name` を付けた Contract はまとめません。
- 定義には、`main` から `r.child` を辿って届く Node だけが入ります。

## require

```lua
local r = require("releash")
local test_and_fix = require("dev.test_and_fix")
```

| モジュール | 内容 |
| --- | --- |
| `releash` | builder。このページでは `r` と呼ぶ |
| それ以外 | 層のディレクトリの下の Lua のファイル。`require("dev.test_and_fix")` は `dev/test_and_fix.lua`、`require("checks")` は層の直下の `checks.lua` |

- サーバは、モジュールを層の並びの順に探し、最も近い層のファイルを読みます（[置き場所と名前](./files.md)）。`require` を書いた定義がどの層にあっても、同じ順で探します。どの層にも無いと `WFS011` です。
- 層の直下の `.lua` は workflow 定義として読むので、モジュールはサブディレクトリに置きます。
- モジュールが互いに `require` し合うと、誤りになります。
- `require` で読んだモジュールを合わせた結果は、1 つの定義です。

## 関数で部品を作る

同じ形の Node を、別々の Node として複数置くには、呼ぶたびに新しい Node を作って返す関数を使います。
同じ Node を複数の場所に置く場合は、関数を使わず、同じ値を複数の `r.child` に渡します（[子の置き方](./children.md)）。

`dev/test_and_fix.lua`:

```lua
local r = require("releash")

local M = {}

function M.build(prefix, command)
  local run = r.command{ name = prefix .. "_run", run = command }
  local fix = r.session{
    name = prefix .. "_fix",
    provider = "codex",
    prompts = { user = { "prompts/fix-tests.md" } },
  }
  local done = r.command{ name = prefix .. "_done", run = "true" }
  return r.sequence{
    name = prefix,
    children = {
      r.child{
        node = run,
        next = { check = run.ok, pass = done, fail = fix },
      },
      r.child{
        node = fix,
        loop_guard = { max_iterations = 3, on_exhausted = done },
        next = run,
      },
      r.child{ node = done, next = r.exit },
    },
  }
end

return M
```

`check-both.lua`:

```lua
local r = require("releash")
local test_and_fix = require("dev.test_and_fix")

local rust = test_and_fix.build("rust", "cargo test")
local web = test_and_fix.build("web", "pnpm test")

return r.workflow{
  description = "Rust と frontend をそれぞれ検査して直す",
  main = r.sequence{
    children = {
      r.child{ node = rust, next = web },
      r.child{ node = web, next = r.exit },
    },
  },
}
```

関数を呼ぶたびに、別の Node ができます。
Diagnostic と画面で見分けるため、この例では引数 `prefix` から名前を作っています。

## Lua だけに出る誤り

Lua の定義だけに出る誤りは、Lua の書き方の誤りです。
定義の内容について、Lua だけが行う検査はありません。

| 誤り | コード |
| --- | --- |
| Lua の構文の誤り | `WFS009` |
| 評価の誤り。実行時の誤り、上限の超過、`r.workflow{}` を返さない、`r` に無い API の呼び出し | `WFS010` |
| `require` で読むモジュールが、どの層にも無い | `WFS011` |
| builder が値を作れない呼び方 | YAML の同じ種類の誤りと同じ `WFS002`、`WFS003`、`WFS004` |

builder が値を作れない呼び方は、次のとおりです。

- `r.schema.*` 以外の builder の引数が、table 1 つではない。`r.command("true")` は誤りで、`r.command{ run = "true" }` と書きます。
- `r.schema.boolean`、`r.schema.integer`、`r.schema.number` に引数を渡した。`r.schema.boolean()` と書きます。
- `r.input` の名前が文字列ではない。
- `r.workflow` の `main` が Node ではない。
- `name` が文字列ではない。
- `r.schema.object` に `properties` が無い。
- Node と input 以外の値に、添字を付けた。

```text
error WFS002 a.lua:3:1 [workflow=a, user:a.lua]: builder expects exactly one table argument
error WFS004 b.lua:3:1 [workflow=b, field=boolean, user:b.lua]: field 'boolean' must be called without arguments
```

Lua の書き方の誤りがあると、評価はその誤りで止まり、Diagnostic は 1 件です。
builder は、引数の中身（未知の項目、必須の項目の省略、値の形、参照）を確かめず、そのまま定義にします。
評価を終えた定義の内容の誤りは、同じ内容の YAML の定義と同じものが出ます。
Diagnostic の位置は、[Diagnostic](../reference/diagnostics.md#位置) にあります。

## 補完のファイル

Releash は、Lua の定義を LuaLS で補完するためのファイルを、利用者の層に作ります。

| ファイル | 内容 |
| --- | --- |
| `.types/releash.lua` | `require("releash")` の builder の型 |
| `.luarc.json` | LuaLS の設定。`.types/` を参照する |

- サーバは、起動したときだけ、これらを作ります。
- `.luarc.json` は、無い場合と、Releash が作った内容のままの場合に書きます。書き換えた `.luarc.json` は上書きしません。
- `prompts` のパスは補完しません。`system` と `user` は、文字列のリストとして示します。
- これらは補完のためのファイルです。サーバは、定義の読み込みと実行に使いません。

Releash は、リポジトリの中に補完のファイルを作りません。
リポジトリの `.releash/` の Lua を補完するには、エディタで開くフォルダの直下に `.luarc.json` を置き、利用者の層の `.types/` を参照します。

```json
{
  "runtime.version": "Lua 5.4",
  "workspace.library": ["~/.releash/.types"]
}
```

- LuaLS は、`workspace.library` の相対パスを、エディタで開いたフォルダを起点に解決します。リポジトリからは、`~` で始まるパスか絶対パスで `.types/` を指します。
- `~` で始まるパスで補完が効かない場合は、絶対パスを書いてください。
- `RELEASH_WORKFLOWS_DIR` を指定している場合は、指定したディレクトリの `.types/` を書いてください。
