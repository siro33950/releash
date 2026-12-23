# 共通リファレンス

この文書は、YAML と Lua のどちらで書く場合にも共通する規則と一覧をまとめます。各要素の意味は [Workflow の概念](./concepts.md)、書き方は [YAML リファレンス](./yaml.md) と [Lua リファレンス](./lua.md) を参照してください。

## 置き場所

定義ファイルと facet は、次のディレクトリに置きます。

```text
~/Library/Application Support/releash/workflows/
├── <workflow 名>.yml
├── <workflow 名>.lua
├── <モジュールのフォルダ>/<モジュール名>.lua
└── facets/
    ├── policies/<ファイル名>.md
    ├── knowledge/<ファイル名>.md
    └── instructions/<ファイル名>.md
```

- workflows ディレクトリ直下の `.yml` と `.lua` だけが、workflow 定義として読み込まれます。サブディレクトリの `.yml` と `.lua` は、一覧にも起動の候補にも出ません。
- 拡張子を除いたファイル名が、workflow の名前になります。`review-diff.yml` は `review-diff` として一覧に出て、その名前で起動できます。
- `foo.yml` と `foo.lua` のように同じ名前の定義を並べて置くと、両方のファイルが `WFS006`（`workflow name 'foo' is duplicated`）になり、`foo` は起動できません。
- facet は、上の `facets/` 以外のフォルダにも置けます。定義には、workflows ディレクトリから見たパスを書きます。[facet ファイル](#facet-ファイル) を参照してください。
- Lua のモジュールはサブディレクトリに置きます。[Lua リファレンスの require](./lua.md#require) を参照してください。

### builtin と同じ名前

Releash には builtin の workflow と facet が組み込まれています。

- builtin は外部エディタで開けません。Settings の「Workflows」では、builtin の workflow の Node と、facet の本文を確認できます。
- workflows ディレクトリに次のファイルを置くと、builtin の代わりに使われます。
  - workflow: builtin と同じ名前の定義。`simple.yml` を置くと、`simple` の詳細と起動はそのファイルを使います。置いた定義に誤りがある場合も builtin には戻らず、`simple` は起動できません。
  - facet: builtin と同じパスのファイル。`facets/policies/coding.md` を置くと、builtin の workflow が参照する `facets/policies/coding.md` も、置いたファイルの本文になります。
- 代わりに使われなくなった builtin は、一覧と診断の結果に、優先されたファイルとともに示されます。

## 既存の定義の書き換え

`name` を持つ定義と、facet を key で参照する定義は、次のように書き換えると起動できます。

1. ファイル名を、起動に使う workflow 名に合わせます。定義の `name` とファイル名が違う場合は、ファイル名のほうを変えます。
2. 下の表に従って、定義を書き換えます。
3. `releash workflow diagnostics` を実行し、`error` が無いことを確認します。

| 形式 | 書き換える箇所 | 書き換えた後 |
| --- | --- | --- |
| YAML | 最上位の `name` と `builtin` | 行を消す |
| YAML | `policy: reviewing` のような key | `policy: facets/policies/reviewing.md` のようなパス。`knowledge` と `instruction` も同じ |
| Lua | `r.workflow{}` の `name` | 引数を消す |
| Lua | `local f = require("facets")` | 行を消す |
| Lua | `f.policy.reporting` のような値 | `"facets/policies/reporting.md"` のような文字列。`knowledge` は文字列のリスト |

Node と Contract の `name`（`r.session{ name = ... }` など）は、そのまま残します。

パスは、参照する facet のファイルがある場所で決まります。

| facet のファイル | 書くパス |
| --- | --- |
| workflows ディレクトリの `facets/policies/mine.md` | `facets/policies/mine.md` |
| workflows ディレクトリの `policies/mine.md` | `policies/mine.md`。ファイルを動かす必要はない |
| builtin の policy `reviewing` | `facets/policies/reviewing.md`。builtin の facet は `facets/policies/`、`facets/knowledge/`、`facets/instructions/` にある |

builtin の facet を差し替えるために `policies/coding.md` を置いていた場合は、`facets/policies/coding.md` へ移します。builtin とパスが違うファイルは、builtin の代わりに使われません。

### 書き換えた後の配置と定義

YAML の `review-diff` と Lua の `write-report` を、次のように置きます。

```text
~/Library/Application Support/releash/workflows/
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

- facet は Markdown のファイルです。定義の Session の `facets` に、workflows ディレクトリの直下から見た相対パスを書いて参照します。`facets/policies/coding.md` が例です。
- パスは workflows ディレクトリ、builtin の順に探され、先に見つかったファイルの本文が使われます。
- 種類（policy / knowledge / instruction）は、パスを書いた `facets` の欄で決まります。フォルダの名前は種類に関わりません。
- パスは書いたとおりに探されます。`coding` と書いても、フォルダの名前や `.md` は補われません。どちらにもファイルが無いパスを書くと `FAC002` です。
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
- サーバ起動中に `releash workflow diagnostics --dir <ディレクトリ>` で、置く前の定義を検査できます。引数と終了コードは [`releash workflow diagnostics`](../cli.md#releash-workflow-diagnostics) を参照してください。

例:

```text
workflow summarize-request user:summarize-request.yml
error WFR003 30:5 [workflow=summarize-request, node=print_summary, field=env, user:summarize-request.yml]: command node 'print_summary' env 'TEXT: result.body' is invalid: unknown field on the input parameter Contract

1 error, 0 info
```

先頭に、診断の対象にした定義と facet が1行ずつ並びます。`user:` は workflows ディレクトリ（`--dir` を付けた場合は指定したディレクトリ）のファイル、`builtin:` は builtin のファイルです。使われなくなった builtin は、`hidden by` の後に優先されたファイルを示します。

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
| `WFI` | `resolve` | builtin の workflow であることの表示（info） |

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
| `FAC002` | error | facet のパスのファイルが、workflows ディレクトリにも builtin にも無い |
| `FAC003` | error | facet 本文の `{{ }}` が参照の書き方になっていない |
| `WFI000` | info | builtin の workflow である |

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

Lua の定義を LuaLS で補完するためのファイルを、Releash が workflows ディレクトリに作ります。

| ファイル | 内容 |
| --- | --- |
| `.releash/releash.lua` | `require("releash")` の builder の型 |
| `.luarc.json` | LuaLS の設定。無い場合だけ作る |

- 作るのは、サーバの起動時だけです。
- facet のパスは補完されません。`facets` の欄は、文字列（`knowledge` は文字列のリスト）として示されます。
- これらは補完のためのファイルです。定義の読み込みと実行には使われません。
