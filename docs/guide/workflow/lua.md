# Lua リファレンス

この文書は、workflow を Lua で書く方法を説明します。各要素の意味は [Workflow の概念](./concepts.md)、置き場所・名前の規則・Diagnostic のコードは [共通リファレンス](./common.md) を参照してください。

Lua の定義は、読み込むときに YAML と同じ定義へ変換されます。例の下の「対応する YAML」は、同じ内容を YAML で書いた例へのリンクです。YAML の書き方は [YAML リファレンス](./yaml.md) を参照してください。

例はすべて、`releash workflow diagnostics --dir` で Diagnostic が 0 件になる定義から抜き出しています。

## 最小の定義

`request` を Session で要約し、その Artifact を Command で出力する定義です。

例: `summarize-request.lua`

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
  prompts = { user = { "facets/instructions/summarize.md" } },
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

対応する YAML: [最小の定義](./yaml.md#最小の定義)

この定義は、利用者の層の `facets/instructions/summarize.md` を参照します。

```markdown
# request を要約する

input の `task` の依頼を3行以内で要約する。
```

## 評価のしかた

- `.lua` は、定義を読み込むときに一度だけ評価されます。workflow の実行中に Lua は評価されません。
- ファイルは `r.workflow{}` の戻り値を返さなければなりません。返さないと `WFS010` になります。
- 使える標準ライブラリは `table`、`string`、`math` だけです。ファイルの読み書きなど外部との入出力はできません。
- 評価には上限があります。上限を超えると `WFS010` になります。

| 上限 | 値 |
| --- | --- |
| メモリ | 64MB |
| 命令数 | 50,000,000 |
| builder で作る値の数 | 100,000 |

- 構文の誤りは `WFS009` です。
- Lua の書き方の誤り（builder を呼ぶ形の誤り、`WFS009`、`WFS010`、`WFS011`）があると、評価はその誤りで止まり、Diagnostic は1件出ます。
- builder を呼ぶ形の誤りは、builder が値を作れない場合です。引数が table 1 つでない、`r.input` の名前が文字列でない、`r.workflow` の `main` が Node でない、`name` が文字列でない、`r.schema.object` に `properties` が無い、Node と input 以外の値に添字を付けた、がこれに当たります。
- builder は、引数の内容（未知の項目、必須の項目の省略、値の形、参照）を確かめません。評価が終わった定義の内容の誤りは、同じ内容の YAML と同じものが報告されます。ある誤りがその先の検査を止める場合も、YAML と同じです（[共通リファレンスの Diagnostic](./common.md#見る場所)）。
- Node を指す Diagnostic の位置は、その Node を作った builder を書いた行です。Node を指さない Diagnostic の位置は、`main` の Node を作った builder の行です。

## require

```lua
local r = require("releash")
```

| モジュール | 内容 |
| --- | --- |
| `releash` | builder。この文書では `r` と呼ぶ |
| それ以外 | 層のディレクトリ配下の Lua ファイル。`require("dev.test_and_fix")` は `dev/test_and_fix.lua` を読む |

- モジュールは、[層の並び](./common.md#層の並び) の順に探され、先に見つかった層のファイルが読まれます。`require` を書いた定義がどの層にあっても、同じ順で探されます。どの層にも見つからないと `WFS011` です。
- 層の直下の `.lua` は workflow 定義として読み込まれます。モジュールはサブディレクトリに置きます。名前が `.` で始まるフォルダの中の `.lua` は読めません。
- モジュールが互いに `require` し合うと、エラーになります。

## 値と名前

Lua では、builder が返す値を変数に入れ、その値で Node や Contract を参照します。

- Node の `name` は任意です。付けた名前は Diagnostic と UI に表示され、YAML の Node 名と同じ規則に従います。
- `name` を付けない Node には、`node`、`node-2` のような名前が付きます。
- `name` を付けない Contract には `schema-<番号>` の名前が付きます。Diagnostic のメッセージにはこの名前が出ます。
- `name` を付けない Contract のうち中身が同じものは、1つの Contract として読み込まれます。`name` を付けた Contract はまとめられません。
- `r.workflow{}` の `main` に渡した Node は、`name` を付けていても `main` という名前で読み込まれます。
- 同じ Node の値を、複数の Sequence や Fanout の `r.child` に渡せます。YAML で 1 回宣言した Node の名前を複数の親の `children` に書いた場合と同じ定義になります。同じ `children` に同じ Node を 2 回置くと `WFN003` になります。
- `main` から `r.child` を辿って届く Node だけが定義に含まれます。`children` を辿って自分に戻る Node があると `WFR001` になります。

## API 一覧

| API | 戻り値 |
| --- | --- |
| `r.workflow{ description, main }` | workflow |
| `r.session{ name?, provider, model?, permission?, prompts?, artifact?, input? }` | Node |
| `r.command{ name?, run, env?, artifact?, input? }` | Node |
| `r.sequence{ name?, children, input? }` | Node |
| `r.fanout{ name?, children, input? }` | Node |
| `r.child{ node, inputs?, lifetime?, each?, next?, loop_guard?, approval?, isolated? }` | エントリ |
| `r.input(name, contract?)` | input |
| `r.request` / `r.item` | 供給元 |
| `r.exit` | 行き先。Sequence を終える |
| `r.schema.object{ name?, properties, required? }` | Contract |
| `r.schema.array{ name?, items }` | Contract |
| `r.schema.string{ enum? }` | Contract |
| `r.schema.boolean()` / `r.schema.integer()` / `r.schema.number()` | Contract |

- builder は table を1つ受け取ります。`r.schema.string()` のように引数なしで呼ぶと `WFS002` です。
- 表にない引数を渡すと `WFS002`、必須の引数を省くと `WFS003`、引数の値の形が違うと `WFS004` です。
- 表にない API を呼ぶと `WFS010` です。
- 引数の名前と、決まった候補から選ぶ値は、YAML と同じです。`provider` は文字列 `"claude"` / `"codex"`、`approval` と `isolated` は `true` / `false` で書きます。

## r.workflow

```lua
return r.workflow{
  description = "計画を立て、手順の数を数える",
  main = r.sequence{
    children = {
      r.child{ node = make_plan, inputs = { task = r.request }, next = count_steps },
      r.child{ node = count_steps, inputs = { plan = make_plan }, next = r.exit },
    },
  },
}
```

対応する YAML: [トップレベル](./yaml.md#トップレベル)、[nodes](./yaml.md#nodes)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `description` | string | 必須 | 一覧に表示する説明 |
| `main` | Node | 必須 | 実行を始める Node。`main` という名前で読み込まれる |

- workflow の名前は、拡張子を除いたファイル名です。`name` や `builtin` を渡すと `WFS002` です。

## r.session

Sequence の子として Session を呼ぶときは、`r.child` の引数 `lifetime` に会話を引き継ぐ範囲を文字列で指定します。

- `"transient"`（省略時）は、呼び出すたびに新しい会話を始めます。
- `"scoped"` は、親の Sequence の同じ実行の中で会話を続けます。Sequence を実行し直すと、新しい会話を始めます。
- `"singleton"` は、同じ実行木の中で、親の Sequence を実行し直しても会話を続けます。

ほかの値を指定すると `WFS004` になります。
Fanout の `each` を指定した子から届く場合や、同じ Fanout の複数の子から届く場合に `"singleton"` を指定すると、`WFR001` になります。

会話を引き継ぐときも、Session は今回の呼び出しの作業場所で動きます。
`r.child` に `isolated = true` を書くと新しい専用 worktree を作り、それ以外は今回の親の worktree を使います。

次の例では、計画担当、実装担当、レビュー担当の順に進み、レビューから計画に戻ります。Sequence の辺で戻っても、各担当は自分の前回の会話を引き継ぎます。例を使うには、利用者の層の `facets/instructions/` に、各担当の指示を `plan.md`、`implement.md`、`review.md` として用意してください。

```lua
local r = require("releash")
local plan = r.session{
  name = "plan", provider = "claude",
  prompts = { user = { "facets/instructions/plan.md" } },
}
local implement = r.session{
  name = "implement", provider = "claude",
  prompts = { user = { "facets/instructions/implement.md" } },
}
local review = r.session{
  name = "review", provider = "claude",
  prompts = { user = { "facets/instructions/review.md" } },
}
local done = r.command{ name = "done", run = "true" }

return r.workflow{
  description = "計画、実装、レビューを繰り返す",
  main = r.sequence{
    children = {
      r.child{ node = plan, lifetime = "scoped", next = implement },
      r.child{ node = implement, lifetime = "scoped", next = review },
      r.child{
        node = review,
        lifetime = "scoped",
        loop_guard = { max_iterations = 3, on_exhausted = done },
        next = plan,
      },
      r.child{ node = done, next = r.exit },
    },
  },
}
```

```lua
local task = r.input("task")
local make_plan = r.session{
  name = "make_plan",
  provider = "claude",
  model = "sonnet",
  permission = "auto",
  prompts = {
    system = { "facets/policies/planner.md" },
    user = {
      "facets/knowledge/project-rules.md",
      "facets/instructions/make-plan.md",
    },
  },
  input = { task },
  artifact = plan,
}
```

対応する YAML: [session](./yaml.md#session)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `name` | string | 任意 | Node 名 |
| `provider` | string | 必須 | `"claude"` / `"codex"` |
| `model` | string | 任意 | provider CLI にそのまま渡すモデル名 |
| `permission` | string | 任意 | `"manual"` / `"auto"` / `"bypass"` / `"read-only"` |
| `prompts` | table | 任意 | `system`（本文を、最初の指示とは別に provider へ渡すファイルのパスのリスト。Claude では system prompt の末尾に足し、Codex では developer の役割のメッセージにする）、`user`（本文を最初の指示の本文にするファイルのパスのリスト） |
| `input` | input のリスト | 任意 | 受け取るパラメータ |
| `artifact` | Contract | 任意 | Artifact の Contract（object） |

- `prompts` のパスは、層の直下から見た相対パスの文字列です。同じパスのファイルは、[層の並び](./common.md#層の並び) の順に探されます。書き方と探し方は [共通リファレンスの Session に渡すファイル](./common.md#session-に渡すファイル) を参照してください。
- `prompts` は省略できます。`system` も `user` も無い Session には、input の値と提出コマンドの使い方だけが最初の指示として渡ります。
- `permission` の各値の意味と provider CLI の起動オプションは、[YAML リファレンスの session](./yaml.md#session) と同じです。

## r.command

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

対応する YAML: [command](./yaml.md#command)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `name` | string | 任意 | Node 名 |
| `run` | string | 必須 | worktree を作業ディレクトリにして shell で実行する文字列 |
| `env` | table | 任意 | `<環境変数名> = <input>` または `<環境変数名> = <input>.<field>...` |
| `input` | input のリスト | 任意 | 受け取るパラメータ |
| `artifact` | Contract | 任意 | stdout を読む Contract（object） |

- `env` の値には、同じ Node の `input` に入れた input だけを使えます。それ以外の値を渡すと、YAML の `env` に同じ値を書いたときと同じ Diagnostic になります。
- input の field も渡せます（`plan.summary`）。Contract を付けた input（`r.input("plan", plan)`）では、field が Contract にあるかを診断が確かめます。
- 環境変数名の規則と、input の値を `run` に渡す方法は、[YAML リファレンスの command](./yaml.md#command) と同じです。

## r.sequence

```lua
main = r.sequence{
  children = {
    r.child{
      node = run_tests,
      next = { check = run_tests.passed, pass = report, fail = fix },
    },
    r.child{
      node = fix,
      inputs = { result = run_tests },
      loop_guard = { max_iterations = 3, on_exhausted = report },
      next = run_tests,
    },
    r.child{ node = report, next = r.exit },
  },
},
```

対応する YAML: [sequence](./yaml.md#sequence)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `name` | string | 任意 | Node 名 |
| `children` | エントリのリスト | 必須 | `r.child{}` のリスト。空にできない |
| `input` | input のリスト | 任意 | 受け取るパラメータ |

- Sequence は、`children` の先頭のエントリから始まります。
- Sequence の Artifact は `<Sequence の値>.<子の名前>.<field>` で参照します。

## r.fanout

```lua
local path = r.input("path", file_path)
local review_one = r.session{
  name = "review_one",
  provider = "claude",
  prompts = { user = { "facets/instructions/review-file.md" } },
  input = { path },
  artifact = review,
}

local files = r.input("files", file_list)
local review_files = r.fanout{
  name = "review_files",
  children = {
    r.child{ node = review_one, each = files, inputs = { path = r.item } },
  },
  input = { files },
}
```

```lua
local checks = r.fanout{
  name = "checks",
  children = {
    r.child{ node = r.command{ name = "lint", run = "pnpm lint" } },
    r.child{ node = r.command{ name = "test", run = "pnpm test" } },
  },
}
```

対応する YAML: [fanout](./yaml.md#fanout)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `name` | string | 任意 | Node 名 |
| `children` | エントリのリスト | 必須 | 並列に動かす `r.child{}` のリスト。空にできない。最大 64 |
| `input` | input のリスト | 任意 | 受け取るパラメータ |

- 配列の要素ごとに子を動かすには、`r.child{}` に `each` を書きます。`each` には、Fanout 自身の input か、その field を渡します。それ以外の参照を渡すと `WFR001` です。
- `each` を書いた子は、その回の要素を、`inputs` に `r.item` で受け取ります。
- 要素を型付きの input で受ける場合は、配列の要素と input に同じ Contract の値を使います（`file_path`）。配列の要素と input の Contract は名前で比べられ、名前が違うと `WFR001` です。`name` を付けない Contract は、中身が同じなら1つの Contract になります。
- Artifact の参照は、`each` を書かない子なら `checks.lint.ok`、`each` を書いた子なら `review_files.review_one["0"].approved` です。

## r.child

`children` の要素は、すべて `r.child{}` で書きます。

```lua
children = {
  r.child{
    node = classify,
    next = {
      match = classify.verdict,
      cases = { SHIP = publish, HOLD = rework },
      default = rework,
    },
  },
  r.child{ node = publish, next = r.exit },
  r.child{ node = rework, next = r.exit },
},
```

対応する YAML: [children](./yaml.md#children)

| 引数 | 型 | 必須 | 説明 |
| --- | --- | --- | --- |
| `node` | Node | 必須 | 子にする Node。builder をその場で呼んでもよい |
| `inputs` | table | 任意 | `<パラメータ名> = <供給元>` |
| `lifetime` | string | 任意 | Sequence の子が Session の場合だけ。会話を引き継ぐ範囲。[r.session](#rsession) を参照 |
| `next` | Node / `r.exit` / table | Sequence の子では必須 | Sequence の子だけ。次に進む先。[next](#next) を参照 |
| `loop_guard` | table | 任意 | Sequence の子だけ。`{ max_iterations, on_exhausted }`。[next](#next) を参照 |
| `each` | input / `<input>.<field>...` | 任意 | Fanout の子だけ。要素ごとに子を動かす配列。[r.fanout](#rfanout) を参照 |
| `approval` | boolean | 任意 | [承認](#承認) を参照 |
| `isolated` | boolean | 任意 | [isolated](#isolated) を参照 |

`inputs` の供給元には次を渡せます。

| 供給元 | 値 |
| --- | --- |
| `r.request` | 起動時の依頼文 |
| Node の値 | 兄弟の Node の Artifact |
| `<Node>.<field>...` | その field |
| input の値 / `<input>.<field>...` | 親の Sequence / Fanout 自身の input |
| `r.item` / `r.item.<field>...` | `each` を書いた Fanout の子の、その回の要素 |

- 子が `input` で宣言したパラメータは、すべて `inputs` で配線します。配線の無いパラメータがあると `WFR002` です。
- 配線先は、子が `input` で宣言したパラメータでなければなりません（`WFR001`）。

## next

`r.child{}` の `next` に、次に進む先を書きます。Sequence の子には必ず書きます。条件には、その子の Node の値から辿った field を使います。

| 書き方 | 振る舞い |
| --- | --- |
| `next = node` | 常に `node` へ進む |
| `next = r.exit` | Sequence を終える |
| `next = { check, pass, fail }` | `check` が true なら `pass` へ進む。false か、値が無ければ `fail` へ進む |
| `next = { match, cases, default }` | `match` の値に対応する `cases` の行き先へ進む。どの値にも当たらないか、値が無ければ `default` へ進む |
| `loop_guard = { max_iterations, on_exhausted }` | この子を上限回数だけ始めていたら、代わりに `on_exhausted` へ進む |

例: 真偽で分岐する（[r.sequence](#rsequence) の `run_tests`）。

例: 列挙で分岐する（[r.child](#rchild) の `classify`）。

対応する YAML: [next](./yaml.md#next)

- 行き先（`next`、`pass`、`fail`、`cases` の値、`default`、`on_exhausted`）には、同じ `children` に置いた Node か `r.exit` を渡します。それ以外の Node を渡すと `WFR001` になります。
- 行き先の規則、field の型の条件、`default` の規則、`loop_guard` の規則は、[YAML リファレンスの next](./yaml.md#next) と同じです。

## 承認

```lua
local report = r.session{
  name = "report",
  provider = "claude",
  prompts = { user = { "facets/instructions/write-report.md" } },
}
local main = r.sequence{
  children = { r.child{ node = report, approval = true, next = r.exit } },
}
```

- `r.child` に `approval = true` を書くと、その呼び出しは完了条件を満たした後に承認を待ちます。省略時は `false` です。boolean 以外の値は `WFS004` です。
- Session、Command、Sequence、Fanout のどれを置く `r.child` にも指定できます。

次の Lua と YAML は、どちらも `leaf` の呼び出しに承認を求めます。

```lua
local r = require('releash')
return r.workflow{
  description = 'test',
  main = r.sequence{
    children = {
      r.child{ node = r.command{ name = 'leaf', run = 'true' }, approval = true, next = r.exit },
    },
  },
}
```

```yaml
description: test
nodes:
  main:
    sequence:
      children:
        - leaf:
            approval: true
            next: exit
  leaf:
    command:
      run: 'true'
```

## isolated

`r.child` に `isolated` を指定します。親が隔離されていれば、その親の専用 worktree が分岐元です。

| 値 | 振る舞い |
| --- | --- |
| 省略 / `false` | 親の worktree で動く |
| `true` | 親の worktree の HEAD から新しい branch と worktree を作って動く |

- boolean 以外の値は `WFS004` です。
- `r.child` に `isolated = true` を指定した場合だけ、その呼び出しの Artifact に `worktree` が入ります。例えば、兄弟の入力に `implement.worktree.branch` や `implement.worktree.path` を渡せます。隔離しない呼び出しの `worktree` を参照すると `WFR001` になります。

## r.schema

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

local step_count = r.schema.object{
  name = "step-count",
  properties = { count = r.schema.integer() },
  required = { "count" },
}
```

対応する YAML: [schemas](./yaml.md#schemas)

| API | 引数 |
| --- | --- |
| `r.schema.object{}` | `name`（任意）、`properties`（field 名 → Contract）、`required`（field 名のリスト、任意） |
| `r.schema.array{}` | `name`（任意）、`items`（要素の Contract） |
| `r.schema.string{}` | `enum`（任意、空にできない） |
| `r.schema.boolean()` / `integer()` / `number()` | なし |

- 同じ Contract を複数の場所で使う場合は、同じ値を使います。
- `name` を付けない Contract には `schema-<番号>` の名前が付きます。

## 関数で部品を作る

同じ設定から別々の Node を宣言するには、呼び出すたびに新しい Node を作って返す関数を使います。

例: `dev/test_and_fix.lua`

```lua
local r = require("releash")

local M = {}

function M.build(prefix, command)
  local run = r.command{ name = prefix .. "_run", run = command }
  local fix = r.session{
    name = prefix .. "_fix",
    provider = "codex",
    prompts = { user = { "facets/instructions/fix-tests.md" } },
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

例: `check-both.lua`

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

- 関数を呼ぶたびに別の Node ができます。同じ `name` を付けた Node は、互いに違う名前を持つ別の Node として読み込まれます。Diagnostic と UI で見分けるには、引数から名前を作ります。

## 誤りやすい点

### 引数なしの builder

`r.schema.string()` は誤りです。`r.schema.string{}` と書きます。

```text
error WFS002 summarize-request.lua:5:1 [workflow=summarize-request, user:summarize-request.lua]: builder expects exactly one table argument
```
