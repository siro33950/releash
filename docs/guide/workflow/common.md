# 共通リファレンス

この文書は、YAML と Lua のどちらで書く場合にも共通する規則と一覧をまとめます。各要素の意味は [Workflow の概念](./concepts.md)、書き方は [YAML リファレンス](./yaml.md) と [Lua リファレンス](./lua.md) を参照してください。

## 置き場所

定義ファイルと facet は、次の 3 つの層に置けます。

| 層 | 場所 | 使われる worktree |
| --- | --- | --- |
| リポジトリの層 | worktree の直下の `.releash/` | [信用したリポジトリ](#リポジトリの信用) の、その worktree |
| 利用者の層 | `~/.releash/` | すべての worktree |
| builtin | Releash に同梱 | すべての worktree |

どの層も、ディレクトリの中の構成は同じです。

```text
~/.releash/
├── <workflow 名>.yml
├── <workflow 名>.lua
├── <モジュールのフォルダ>/<モジュール名>.lua
└── facets/
    ├── policies/<ファイル名>.md
    ├── knowledge/<ファイル名>.md
    └── instructions/<ファイル名>.md
```

- 層の直下の `.yml` と `.lua` だけが、workflow 定義として読み込まれます。サブディレクトリの `.yml` と `.lua` は、一覧にも起動の候補にも出ません。
- 拡張子を除いたファイル名が、workflow の名前になります。`review-diff.yml` は `review-diff` として一覧に出て、その名前で起動できます。
- `foo.yml` と `foo.lua` のように同じ名前の定義を同じ層に並べて置くと、両方のファイルが `WFS006`（`workflow name 'foo' is duplicated`）になり、`foo` は起動できません。
- facet は、上の `facets/` 以外のフォルダにも置けます。定義には、層の直下から見たパスを書きます。[facet ファイル](#facet-ファイル) を参照してください。
- Lua のモジュールはサブディレクトリに置きます。[Lua リファレンスの require](./lua.md#require) を参照してください。
- 名前が `.` で始まるフォルダの中のファイルは、定義としてもモジュールとしても読み込まれません。
- `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動すると、`~/.releash/` の代わりに、指定したディレクトリが利用者の層になります。

### 層の並び

定義、Lua のモジュール、facet は、対象の worktree の層の並びの順に探され、先に見つかった層のファイルが使われます。

| 対象 | 探す順 |
| --- | --- |
| 信用したリポジトリの worktree | リポジトリの層、利用者の層、builtin |
| それ以外 | 利用者の層、builtin |

- 先に探される層に次のファイルを置くと、後の層のファイルの代わりに使われます。
  - workflow: 同じ名前の定義。利用者の層に `simple.yml` を置くと、`simple` の詳細と起動は、builtin の `simple` の代わりにそのファイルを使います。置いた定義に誤りがある場合も後の層の定義には戻らず、`simple` は起動できません。
  - facet: 同じパスのファイル。`facets/policies/coding.md` を置くと、builtin の workflow が参照する `facets/policies/coding.md` も、置いたファイルの本文になります。
- 代わりに使われなくなった定義と facet は、一覧と診断の結果に、優先されたファイルとともに示されます。
- worktree ごとに `.releash/` の中身が違うと、起動、起動メニュー、診断は、対象の worktree の `.releash/` を使います。
- Settings の「Workflows」の「Worktree」で worktree を選ぶと、その worktree で使われる定義と facet の一覧、詳細、診断が表示されます。「選択なし」では、利用者の層と builtin だけが表示されます。
- builtin は外部エディタで開けません。Settings の「Workflows」では、builtin の workflow の Node と、facet の本文を確認できます。

### リポジトリの信用

リポジトリの `.releash/` の定義は、コマンドを利用者の権限で実行できます。そのため、Releash は、利用者が信用したリポジトリに限って `.releash/` を読みます。信用の単位はリポジトリで、そのリポジトリのすべての worktree に共通です。

- 信用するかをまだ決めていないリポジトリで、`.releash/` がある worktree を選ぶと、「このリポジトリの定義を信用しますか？」という確認が出ます。
  - 「信用する」を選ぶと、そのリポジトリのすべての worktree で、それぞれの `.releash/` の定義と facet が使われます。
  - 「信用しない」を選ぶと、信用していないままになります。同じリポジトリで確認が出直すことはありません。
- 信用を後から変えるには、Settings の「Repositories」でリポジトリを選び、「このリポジトリの定義を信用する」を切り替えます。オフにすると、そのリポジトリのすべての worktree で `.releash/` が読まれなくなります。オフにする前に始めた実行は、開始時に読んだ定義と facet のまま進みます。
- 信用していないリポジトリの worktree では、利用者の層と builtin が使われます。その worktree に `.releash/` があると、診断は、`.releash/` を読んでいないことを `WFI001` で示します。
- 信用したリポジトリは、信用を取り消すまで信用したままです。`.releash/` のファイルを書き換えても、ブランチを切り替えても、確認は出直しません。
- Releash は、信用の記録をリポジトリの中に作りません。

### 以前の置き場所からの移行

以前の Releash は、利用者の定義と facet を `~/Library/Application Support/releash/workflows/` に置いていました。

- `~/.releash/` が無い状態でサーバを起動すると、以前の置き場所の中身が `~/.releash/` に移ります。移った定義、モジュール、facet は、同じ名前と同じパスで使えます。
- 以前の置き場所の直下の `.releash/`（以前の Releash が補完用のファイルを作ったフォルダ）は、移らずに消えます。このフォルダの中のファイルを facet のパスで参照していた定義は、移行の後、同じパスのファイルがどの層にも無ければ、`FAC002` になります。
- `~/.releash/` が既にある場合、ファイルは移りません。サーバは `~/.releash/` を読み、以前の置き場所を読みません。以前の置き場所の定義と facet を使い続けるには、要るファイルを `~/.releash/` へ自分で移してください。
- `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動した場合、ファイルは移りません。
- 移行は、シンボリックリンクのリンク先を書き換えません。以前の置き場所の中のファイルを絶対パスで指すリンクは、移行の後にリンク先を直してください。

### 配置と定義の例

YAML の `review-diff` と Lua の `write-report` を、次のように置きます。

```text
~/.releash/
├── review-diff.yml
├── write-report.lua
└── facets/
    ├── knowledge/project-rules.md
    └── instructions/
        ├── review-diff.md
        └── write-report.md
```

`facets/policies/reviewing.md` と `facets/policies/reporting.md` は builtin にあるので、置かなくても参照できます。ほかの3つの facet は、本文を書いて置きます。

例: `review-diff.yml`

```yaml
description: 差分をレビューする
nodes:
  main:
    sequence:
      children:
        - review
  review:
    session:
      provider: claude
      facets:
        policy: facets/policies/reviewing.md
        knowledge:
          - facets/knowledge/project-rules.md
        instruction: facets/instructions/review-diff.md
```

例: `write-report.lua`

```lua
local r = require("releash")

local report = r.session{
  name = "report",
  provider = r.provider.claude,
  facets = {
    policy = "facets/policies/reporting.md",
    knowledge = { "facets/knowledge/project-rules.md" },
    instruction = "facets/instructions/write-report.md",
  },
}

return r.workflow{
  description = "作業の結果を報告にまとめる",
  main = r.sequence{
    children = {
      r.child{ node = report },
    },
  },
}
```

## 名前の規則

| 名前 | 規則 |
| --- | --- |
| workflow 名（拡張子を除いたファイル名）、Node 名、Contract 名 | 先頭が ASCII 英数字、2文字目以降が ASCII 英数字・`-`・`_` |
| 配線・`env`・`{{ }}`・`items` の field path の各段 | 同上 |
| 分岐の条件の field path の各段 | 文字種の制限なし。ただし `.` は段の区切りなので、`.` を含む field は参照できない |
| 環境変数名 | `[A-Za-z_][A-Za-z0-9_]*`。`RELEASH_` で始まる名前は使えない |

次の語は Node 名に使えません（`WFR004`）。

```text
command session fanout sequence input artifact completion env worktree
inputs rules items entry children
```

- `request` と `items` は input のパラメータ名に使えません（`WFR008`）。`request` は Contract 名にも使えません。
- `#` を含む名前は、名前を付けていない Node に Releash が付ける名前（`<親の名前>#<番号>`）です。配線や field path の中では使えません。

## 上限

| 対象 | 上限 |
| --- | --- |
| 一つの定義の Node の数 | 256 |
| 一つの Fanout の children | 64 |
| Command の `stdout` / `stderr` field | 100KB（超えた分は切り詰める） |

Lua の評価の上限は [Lua リファレンスの評価のしかた](./lua.md#評価のしかた) を参照してください。

## Contract の規則

| 型 | 規則 |
| --- | --- |
| object | `required` の field は `properties` に無ければならない |
| array | 要素の型を一つ持つ |
| string | 列挙値を持つ場合は、空にできない |
| boolean / integer / number | 追加の指定は無い |

- Session と Command の Artifact の Contract は object にします（`WFT004`）。
- 分岐に使う field は、直上の object の `required` に含めます。途中の object は `required` でなくてもかまいません。
- Artifact の Contract の直下に、次の field は宣言できません（`WFT005`）。

| field | 対象 |
| --- | --- |
| `worktree` | すべての Node |
| `ok` / `exit_code` / `stdout` / `stderr` / `duration` | Command |

## facet ファイル

- facet は Markdown のファイルです。定義の Session の `facets` に、層の直下から見た相対パスを書いて参照します。`facets/policies/coding.md` が例です。
- パスは [層の並び](#層の並び) の順に探され、先に見つかったファイルの本文が使われます。参照を書いた定義がどの層にあっても、同じ順で探されます。
- 種類（policy / knowledge / instruction）は、パスを書いた `facets` の欄で決まります。フォルダの名前は種類に関わりません。
- パスは書いたとおりに探されます。`coding` と書いても、フォルダの名前や `.md` は補われません。どの層にもファイルが無いパスを書くと `FAC002` です。
- 空の文字列、`./` か `../` で始まる指定、`..` を含む指定、絶対パスは `FAC001` です。
- Settings の「Workflows」の facet の一覧には、定義から参照されている facet だけが出ます。
- 本文の `{{ パラメータ名 }}` / `{{ パラメータ名.field }}` は、その facet を参照する Session の input の値に置き換わります。
  - `{{ }}` の中身が参照の書き方になっていないと `FAC003` です。
  - Session が宣言していないパラメータや、Contract から辿れない field を参照すると `WFR003` です。同じ facet を複数の Session が参照する場合は、Session ごとに検査されます。
- 指示になる順番は [Workflow の概念の facet と指示](./concepts.md#facet-と指示) を参照してください。

## Diagnostic

Diagnostic は定義の検査結果です。`error` の Diagnostic が一つでもある定義は起動できません。

### 見る場所

- Settings の「Workflows」の一覧で、error がある行にその件数が表示されます。一覧の下には、全体の error と info の件数が表示されます。詳細を開くと「診断」に1件ずつ並びます。
- サーバ起動中に `releash workflow diagnostics --worktree <worktree>` で、その worktree で使われる定義を検査できます。`--dir <ディレクトリ>` では、置く前の定義を検査できます。引数と終了コードは [`releash workflow diagnostics`](../cli.md#releash-workflow-diagnostics) を参照してください。

例:

```text
workflow summarize-request user:summarize-request.yml
error WFR003 30:5 [workflow=summarize-request, node=print_summary, field=env, user:summarize-request.yml]: command node 'print_summary' env 'TEXT: result.body' is invalid: unknown field on the input parameter Contract

1 error, 0 info
```

先頭に、診断の対象にした定義と facet が1行ずつ並びます。`repository:` は対象の worktree の `.releash/` のファイル、`user:` は利用者の層（`--dir` を付けた場合は指定したディレクトリ）のファイル、`builtin:` は builtin のファイルです。使われなくなった定義と facet は、`hidden by` の後に優先されたファイルを示します。

```text
workflow simple builtin:simple.yml hidden by user:simple.yml
builtin:facets/policies/coding.md hidden by user:facets/policies/coding.md
```

続く Diagnostic の各行は、severity、コード、位置、対象（workflow・Node・field・facet・ファイル）、メッセージの順です。診断は最初の誤りで止まらず、見つけた誤りをまとめて報告します。Lua の定義が報告する定義の内容の誤りは、同じ内容の YAML と同じです。ただし、後の検査の前提を崩す誤りがあると、その先の検査は行いません。たとえば、ファイル名が名前の規則に合わないとき、同じ名前の定義が重複しているとき、未知の field や名前に使えない文字があって定義を読み込めないとき、`main` の Node が無いとき、Node の数が上限を超えたときです。Contract の宣言の誤りと、Node の `artifact`・`input` に書いた Contract の指定の誤り（宣言していない名前、object でない `artifact`、予約された field など）は、合わせて最初に見つけた1件だけを報告します。Fanout の要素と子の input の型の不一致（`WFT003`）のような配線の型の誤りは、見つけた分を報告します。そのため、誤りを直すと別の誤りが報告されることがあります。Lua の書き方の誤り（`WFS002`、`WFS009`、`WFS010`、`WFS011`）があると評価がその誤りで止まるため、その場合の Diagnostic は1件です。

### コードの分類

| 頭文字 | 分類（stage） | 検査する内容 |
| --- | --- | --- |
| `WFS` | `parse_shape` | 構文と形、workflow の名前 |
| `WFR` / `FAC` | `resolve` | 名前と参照 |
| `WFT` | `typecheck` | 型 |
| `WFC` | `control_flow` | 進行・分岐・children の制約 |
| `WFI` | `resolve` | builtin の workflow であること、信用していないリポジトリの `.releash/` を読んでいないことの表示（info） |

### コード一覧

severity は `error` と `info` の2つです。

#### parse_shape

| コード | severity | 意味 |
| --- | --- | --- |
| `WFS001` | error | YAML の構文誤り、または定義ファイルを読み込めない |
| `WFS002` | error | 未知の field（YAML の最上位と `r.workflow{}` に書いた `name` / `builtin` を含む）、値の形の誤り（mapping / list、`completion`、`permission`、`env`、条件、Contract の宣言）、Lua の builder の引数の誤り |
| `WFS003` | error | Node の種類を決める field がちょうど一つでない、一つの rule に `when` / `switch` / `loop_guard` を複数書いた |
| `WFS006` | error | 名前の誤り（文字種、重複。workflow 名ではファイル名の文字種と、同じ名前の `.yml` と `.lua`）、`nodes` が空、`command` が空、Node 数や Fanout の children 数の上限超過 |
| `WFS007` | error | Node の直下に `rules` / `inputs` を書いた |
| `WFS008` | error | children のエントリの形の誤り、`children` が空、Sequence / Fanout に `artifact` を書いた、`inputs` の形の誤り |
| `WFS009` | error | Lua の構文誤り |
| `WFS010` | error | Lua の評価エラー（実行時エラー、上限超過、`r.workflow{}` を返さない） |
| `WFS011` | error | Lua の `require` を解決できない（`require("facets")` を含む） |

#### resolve

| コード | severity | 意味 |
| --- | --- | --- |
| `WFR001` | error | 存在しない Node を参照した（children、遷移先、`entry`）。`entry` がその Sequence の子でない場合を含む |
| `WFR002` | error | 存在しない、または不正な Contract を参照した |
| `WFR003` | error | 参照の誤り（`{{ }}`、`env`、`items`、辿れない field） |
| `WFR004` | error | 予約語や予約された名前を使った（Node 名、`RELEASH_` で始まる環境変数名） |
| `WFR006` | error | `main` が無い |
| `WFR007` | error | 配線の誤り（供給元が無い・範囲外・Artifact を持たない、配線先が宣言された input でない） |
| `WFR008` | error | 配線の供給元が兄弟の Node と親のパラメータの両方に一致して曖昧、または `request` / `items` をパラメータ名にした |
| `WFR900` | error | Session に facet の参照が無い |
| `FAC000` | info | builtin の facet である |
| `FAC001` | error | facet のパスの書き方の誤り（空、`./` か `../` で始まる、`..` を含む、絶対パス） |
| `FAC002` | error | facet のパスのファイルが、どの層にも無い |
| `FAC003` | error | facet 本文の `{{ }}` が参照の書き方になっていない |
| `WFI000` | info | builtin の workflow である |
| `WFI001` | info | 対象の worktree のリポジトリを信用していないので、`.releash/` を読んでいない |

#### typecheck

| コード | severity | 意味 |
| --- | --- | --- |
| `WFT001` | error | 真偽の条件が、`required` の boolean field を参照していない |
| `WFT002` | error | 列挙の条件が `required` の string の列挙 field を参照していない、または `cases` の値が列挙値に無い |
| `WFT003` | error | Fanout で展開する要素の型が、子の input の Contract と一致しない |
| `WFT004` | error | `artifact` の Contract が object でない |
| `WFT005` | error | Artifact の Contract に予約された field を宣言した |
| `WFT006` | error | Artifact を持たない Node の field で分岐した |

#### control_flow

| コード | severity | 意味 |
| --- | --- | --- |
| `WFC001` | error | `main` から到達できない Node がある |
| `WFC002` | error | 一つの `rules` に `when` / `switch` や `loop_guard` を複数書いた、`when` / `switch` と単独の `next` を併記した |
| `WFC003` | error | `next` の誤り（すべての値を書いた `switch` に `next` がある、一部だけの `switch` に `next` が無い、catch-all の `next` が複数ある） |
| `WFC004` | error | `switch` に `cases` が無い |
| `WFC005` | error | ループに `loop_guard` が無い、`max_iterations` が1未満 |
| `WFC006` | error | 同じ Node を複数の Sequence / Fanout の子にした、`main` を子にした、別の Sequence の子へ外から遷移した |
| `WFC007` | error | 同じ Sequence / Fanout に同じ Node を複数回置いた、Fanout のエントリに `rules` を書いた |
| `WFC008` | error | Sequence / Fanout が children を通じて自分自身を含む |

## Lua 補完ファイル

Lua の定義を LuaLS で補完するためのファイルを、Releash が利用者の層に作ります。

| ファイル | 内容 |
| --- | --- |
| `.types/releash.lua` | `require("releash")` の builder の型 |
| `.luarc.json` | LuaLS の設定。`.types/` を参照する |

- 作るのは、サーバの起動時だけです。
- `.luarc.json` は、無い場合と、Releash が作った内容のままの場合に書かれます。書き換えた `.luarc.json` は上書きされません。
- facet のパスは補完されません。`facets` の欄は、文字列（`knowledge` は文字列のリスト）として示されます。
- これらは補完のためのファイルです。定義の読み込みと実行には使われません。

### リポジトリの `.releash/` で補完を使う

Releash は、リポジトリの中に補完用のファイルを作りません。リポジトリの `.releash/` の Lua を補完するには、エディタで開くフォルダの直下に `.luarc.json` を置き、利用者の層の `.types/` を参照します。

```json
{
  "runtime.version": "Lua 5.4",
  "workspace.library": ["~/.releash/.types"]
}
```

- LuaLS は、`workspace.library` の相対パスを、エディタで開いたフォルダを起点に解決します。リポジトリからは、`~` で始まるパスか絶対パスで `.types/` を指します。
- `~` で始まるパスで補完が効かない場合は、絶対パスを書いてください。
- `RELEASH_WORKFLOWS_DIR` を指定している場合は、指定したディレクトリの `.types/` を書いてください。
