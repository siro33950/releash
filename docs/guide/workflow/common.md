# 共通リファレンス

この文書は、YAML と Lua のどちらで書く場合にも共通する規則と一覧をまとめます。各要素の意味は [Workflow の概念](./concepts.md)、書き方は [YAML リファレンス](./yaml.md) と [Lua リファレンス](./lua.md) を参照してください。

## 置き場所

定義ファイルと、Session に渡すファイルは、次の 3 つの層に置けます。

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
- `foo.yml` と `foo.lua` のように同じ名前の定義を同じ層に並べて置くと、両方のファイルが `WFN003`（`workflow name 'foo' is duplicated`）になり、`foo` は起動できません。
- Session に渡すファイルは、上の `facets/` 以外のフォルダにも置けます。定義には、層の直下から見たパスを書きます。[Session に渡すファイル](#session-に渡すファイル) を参照してください。
- Lua のモジュールはサブディレクトリに置きます。[Lua リファレンスの require](./lua.md#require) を参照してください。
- 名前が `.` で始まるフォルダの中のファイルは、定義としてもモジュールとしても読み込まれません。
- `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動すると、`~/.releash/` の代わりに、指定したディレクトリが利用者の層になります。

### 層の並び

定義、Lua のモジュール、Session に渡すファイルは、対象の worktree の層の並びの順に探され、先に見つかった層のファイルが使われます。

| 対象 | 探す順 |
| --- | --- |
| 信用したリポジトリの worktree | リポジトリの層、利用者の層、builtin |
| それ以外 | 利用者の層、builtin |

- 先に探される層に次のファイルを置くと、後の層のファイルの代わりに使われます。
  - workflow: 同じ名前の定義。利用者の層に `simple.yml` を置くと、`simple` の詳細と起動は、builtin の `simple` の代わりにそのファイルを使います。置いた定義に誤りがある場合も後の層の定義には戻らず、`simple` は起動できません。
  - Session に渡すファイル: 同じパスのファイル。`facets/policies/coding.md` を置くと、builtin の workflow が参照する `facets/policies/coding.md` も、置いたファイルの本文になります。
- 代わりに使われなくなった定義とファイルは、一覧と診断の結果に、優先されたファイルとともに示されます。
- worktree ごとに `.releash/` の中身が違うと、起動、起動メニュー、診断は、対象の worktree の `.releash/` を使います。
- Settings の「Workflows」の「Worktree」で worktree を選ぶと、その worktree で使われる定義と `prompts` のファイルの一覧、詳細、診断が表示されます。「選択なし」では、利用者の層と builtin だけが表示されます。
- builtin は外部エディタで開けません。Settings の「Workflows」では、builtin の workflow の Node と、`prompts` のファイルの本文を確認できます。

### リポジトリの信用

リポジトリの `.releash/` の定義は、コマンドを利用者の権限で実行できます。そのため、Releash は、利用者が信用したリポジトリに限って `.releash/` を読みます。信用の単位はリポジトリで、そのリポジトリのすべての worktree に共通です。

- 信用するかをまだ決めていないリポジトリで、`.releash/` がある worktree を選ぶと、「このリポジトリの定義を信用しますか？」という確認が出ます。
  - 「信用する」を選ぶと、そのリポジトリのすべての worktree で、それぞれの `.releash/` の定義とファイルが使われます。
  - 「信用しない」を選ぶと、信用していないままになります。同じリポジトリで確認が出直すことはありません。
- 信用を後から変えるには、Settings の「Repositories」でリポジトリを選び、「このリポジトリの定義を信用する」を切り替えます。オフにすると、そのリポジトリのすべての worktree で `.releash/` が読まれなくなります。オフにする前に始めた実行は、開始時に読んだ定義とファイルの本文のまま進みます。
- 信用していないリポジトリの worktree では、利用者の層と builtin が使われます。その worktree に `.releash/` があると、診断は、`.releash/` を読んでいないことを `WFI001` で示します。
- 信用したリポジトリは、信用を取り消すまで信用したままです。`.releash/` のファイルを書き換えても、ブランチを切り替えても、確認は出直しません。
- Releash は、信用の記録をリポジトリの中に作りません。

### 以前の置き場所からの移行

以前の Releash は、利用者の定義と、Session に渡すファイルを `~/Library/Application Support/releash/workflows/` に置いていました。

- `~/.releash/` が無い状態でサーバを起動すると、以前の置き場所の中身が `~/.releash/` に移ります。移った定義、モジュール、Session に渡すファイルは、同じ名前と同じパスで使えます。
- 以前の置き場所の直下の `.releash/`（以前の Releash が補完用のファイルを作ったフォルダ）は、移らずに消えます。このフォルダの中のファイルを `prompts` のパスで参照している定義は、移行の後、同じパスのファイルがどの層にも無ければ、`WFR001` になります。
- `~/.releash/` が既にある場合、ファイルは移りません。サーバは `~/.releash/` を読み、以前の置き場所を読みません。以前の置き場所の定義とファイルを使い続けるには、要るファイルを `~/.releash/` へ自分で移してください。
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

`facets/policies/reviewing.md` と `facets/policies/reporting.md` は builtin にあるので、置かなくても参照できます。ほかの3つのファイルは、本文を書いて置きます。

例: `review-diff.yml`

```yaml
description: 差分をレビューする
nodes:
  main:
    sequence:
      children:
        - review:
            next: exit
  review:
    session:
      provider: claude
      prompts:
        system:
          - facets/policies/reviewing.md
        user:
          - facets/knowledge/project-rules.md
          - facets/instructions/review-diff.md
```

例: `write-report.lua`

```lua
local r = require("releash")

local report = r.session{
  name = "report",
  provider = "claude",
  prompts = {
    system = { "facets/policies/reporting.md" },
    user = {
      "facets/knowledge/project-rules.md",
      "facets/instructions/write-report.md",
    },
  },
}

return r.workflow{
  description = "作業の結果を報告にまとめる",
  main = r.sequence{
    children = {
      r.child{ node = report, next = r.exit },
    },
  },
}
```

## 名前の規則

| 名前 | 規則 |
| --- | --- |
| workflow 名（拡張子を除いたファイル名）、Node 名、input のパラメータ名、Contract 名、Contract の property 名 | 先頭が ASCII 英数字、2文字目以降が ASCII 英数字・`-`・`_` |
| 配線・`env`・`each`・分岐の条件の field path の各段 | 同上 |
| 環境変数名 | `[A-Za-z_][A-Za-z0-9_]*`。`RELEASH_` で始まる名前は使えない |

- 上の2行の規則に合わない名前は `WFN001` です。環境変数名の誤りは `WFS004` です。

次の語は Node 名に使えません（`WFN002`）。

```text
command session fanout sequence input artifact approval isolated
children inputs next loop_guard each exit request worktree
```

- `request` と `item` は input のパラメータ名に使えません（`WFN002`）。`request` は Contract 名にも使えません。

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

- Session と Command の Artifact の Contract は object にします（`WFS004`）。
- 分岐に使う field は、`properties` に宣言します。`required` でなくてもかまいません。
- Artifact の Contract の直下に、次の field は宣言できません（`WFN002`）。

| field | 対象 |
| --- | --- |
| `worktree` | すべての Node |
| `ok` / `exit_code` / `stdout` / `stderr` / `duration` | Command |

## Session に渡すファイル

- Session に渡すファイルは Markdown のファイルです。定義の Session の `prompts` に、層の直下から見た相対パスを書いて参照します。`facets/policies/coding.md` が例です。
- パスは [層の並び](#層の並び) の順に探され、先に見つかったファイルの本文が使われます。参照を書いた定義がどの層にあっても、同じ順で探されます。
- ファイルの扱いは、パスを書いた `prompts` の欄（`system` / `user`）で決まります。フォルダの名前は扱いに関わりません。
- パスは書いたとおりに探されます。`coding` と書いても、フォルダの名前や `.md` は補われません。どの層にもファイルが無いパスを書くと `WFR001` です。
- 空の文字列、`./` か `../` で始まる指定、`..` を含む指定、絶対パスは `WFS004` です。
- Settings の「Workflows」の「Prompts」の一覧には、定義から参照されているファイルだけが出ます。
- 本文は、書いたとおりの文字列として Session に渡ります。本文は、Session の input をパラメータ名で指します。
- 本文が渡る先と順番は [Workflow の概念の Session に渡すファイルと指示](./concepts.md#session-に渡すファイルと指示) を参照してください。

## Diagnostic

Diagnostic は定義の検査結果です。`error` の Diagnostic が一つでもある定義は起動できません。

### 見る場所

- Settings の「Workflows」の一覧で、error がある行にその件数が表示されます。一覧の下には、全体の error と info の件数が表示されます。詳細を開くと「診断」に1件ずつ並びます。
- サーバ起動中に `releash workflow diagnostics --worktree <worktree>` で、その worktree で使われる定義を検査できます。`--dir <ディレクトリ>` では、置く前の定義を検査できます。引数と終了コードは [`releash workflow diagnostics`](../cli.md#releash-workflow-diagnostics) を参照してください。

例:

```text
workflow summarize-request user:summarize-request.yml
error WFR001 30:5 [workflow=summarize-request, node=print_summary, field=command.env.TEXT, user:summarize-request.yml]: unresolved reference 'result.body'

1 error, 0 info
```

先頭に、診断の対象にした定義と `prompts` のファイルが1行ずつ並びます。`repository:` は対象の worktree の `.releash/` のファイル、`user:` は利用者の層（`--dir` を付けた場合は指定したディレクトリ）のファイル、`builtin:` は builtin のファイルです。使われなくなった定義とファイルは、`hidden by` の後に優先されたファイルを示します。

```text
workflow simple builtin:simple.yml hidden by user:simple.yml
builtin:facets/policies/coding.md hidden by user:facets/policies/coding.md
```

続く Diagnostic の各行は、severity、コード、位置、対象（workflow・Node・field・`prompts` のファイル・定義のファイル）、メッセージの順です。診断は最初の誤りで止まらず、見つけた誤りをまとめて報告します。Lua の定義が報告する定義の内容の誤りは、同じ内容の YAML と同じです。ただし、後の検査の前提を崩す誤りがあると、その先の検査は行いません。たとえば、ファイル名が名前の規則に合わないとき、同じ名前の定義が重複しているとき、未知の field、必須の field の欠落、値の形の誤りがあって定義を読み込めないとき、`main` の Node が無いとき、同じ名前の Node が複数あるとき、Node の数が上限を超えたときです。Contract の宣言の誤りと、Node の `artifact`・`input` に書いた Contract の指定の誤り（宣言していない名前、object でない `artifact`、予約された field など）は、合わせて最初に見つけた1件だけを報告します。配線、参照、名前の誤りは、見つけた分を報告します。そのため、誤りを直すと別の誤りが報告されることがあります。Lua の書き方の誤り（builder の引数の誤り、`WFS009`、`WFS010`、`WFS011`）があると評価がその誤りで止まるため、その場合の Diagnostic は1件です。

### コードの分類

| 頭文字 | 分類（stage） | 検査する内容 |
| --- | --- | --- |
| `WFS` | `parse_shape` | 型。構文、field の有無、値の形 |
| `WFR` | `resolve` | 参照の解決 |
| `WFN` | `name` | 名前の規則 |
| `WFI` | `resolve` | builtin の workflow や `prompts` のファイルであること、信用していないリポジトリの `.releash/` を読んでいないことの表示（info） |

同じ種類の誤りは、書いた構文によらず同じコードになります。

### コード一覧

severity は `error` と `info` の2つです。

#### parse_shape

| コード | severity | 意味 |
| --- | --- | --- |
| `WFS001` | error | YAML の構文誤り、または定義ファイルを読み込めない |
| `WFS002` | error | 未知の field（YAML の最上位と `r.workflow{}` に書いた `name` / `builtin`、Sequence / Fanout に書いた `artifact`、Lua の builder の未知の項目を含む） |
| `WFS003` | error | 必須の field が無い（`main` の Node、Command の `run`、Session の `provider`、Sequence の子の `next`、列挙の分岐の `default` など） |
| `WFS004` | error | 値の形の誤り（Node の種類を決める field がちょうど一つでない、boolean でない `approval` / `isolated`、`claude` / `codex` でない `provider`、空の `nodes` / `children` / `run`、1未満の `max_iterations`、参照でない `each`、object でない `artifact` の Contract、Contract の宣言の誤り、環境変数名の誤り、`prompts` のパスの書き方の誤り、Node 数や Fanout の children 数の上限超過など） |
| `WFS009` | error | Lua の構文誤り |
| `WFS010` | error | Lua の評価エラー（実行時エラー、上限超過、`r.workflow{}` を返さない、`r` に無い API の呼び出し） |
| `WFS011` | error | Lua の `require` を解決できない |

#### resolve

| コード | severity | 意味 |
| --- | --- | --- |
| `WFR001` | error | 解決できない参照（存在しない Node・Contract・field、その場所で使えない配線の供給元、宣言していない input への配線、`nodes` に無い行き先、別の Sequence / Fanout の子を指す行き先、その子の Artifact 以外を指す分岐の条件、分岐の条件の field や `cases` の値の型の不一致、`each` の指す値や要素の型の不一致、`main` から children と行き先を辿って到達できない Node、複数の Sequence / Fanout の子にした Node、子にした `main`、children を通じて自分自身を含む Sequence / Fanout、どの層にもファイルが無い `prompts` のパス） |
| `WFR002` | error | 子が宣言した input に配線が無い。どの Sequence / Fanout の子でもない行き先の Node が input を宣言した |
| `WFI000` | info | builtin の workflow である |
| `WFI001` | info | 対象の worktree のリポジトリを信用していないので、`.releash/` を読んでいない |
| `WFI002` | info | builtin の `prompts` のファイルである |

#### name

| コード | severity | 意味 |
| --- | --- | --- |
| `WFN001` | error | 識別子の規則に合わない名前（workflow 名ではファイル名、Node 名、input のパラメータ名、Contract 名、Contract の property 名、field path の各段） |
| `WFN002` | error | 予約語を使った名前（Node 名、input のパラメータ名、Contract 名、Artifact の Contract の直下の予約された field） |
| `WFN003` | error | 重複した名前（同じ層の同じ名前の `.yml` と `.lua`、同じ名前の Node、同じ Node の同じ名前の input、同じ Sequence / Fanout に複数回置いた Node） |

## Lua 補完ファイル

Lua の定義を LuaLS で補完するためのファイルを、Releash が利用者の層に作ります。

| ファイル | 内容 |
| --- | --- |
| `.types/releash.lua` | `require("releash")` の builder の型 |
| `.luarc.json` | LuaLS の設定。`.types/` を参照する |

- 作るのは、サーバの起動時だけです。
- `.luarc.json` は、無い場合と、Releash が作った内容のままの場合に書かれます。書き換えた `.luarc.json` は上書きされません。
- `prompts` のパスは補完されません。`system` と `user` は、文字列のリストとして示されます。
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
