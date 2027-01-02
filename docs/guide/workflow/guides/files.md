---
description: 定義と prompts のファイルをどこに置くか、同じ名前のファイルがあるときにどれが使われるか、リポジトリの定義を読ませるには何が要るかを知りたいときに読む。
---

# 置き場所と名前

## 層

定義と、Session に渡すファイルは、次の 3 つの層に置きます。

| 層 | 場所 | 使われる worktree |
| --- | --- | --- |
| リポジトリの層 | worktree の直下の `.releash/` | [信用したリポジトリ](#リポジトリの信用) の、その worktree |
| 利用者の層 | `~/.releash/`。`RELEASH_WORKFLOWS_DIR` を指定してサーバを起動した場合は、指定したディレクトリ | すべての worktree |
| builtin | Releash に同梱 | すべての worktree |

どの層も、中の構成は同じです。

```text
~/.releash/
├── <workflow 名>.yml
├── <workflow 名>.lua
├── <モジュールのフォルダ>/<モジュール名>.lua
└── <フォルダ>/<ファイル名>.md
```

- 層の直下の `.yml` と `.lua` だけが、workflow 定義です。
- サブディレクトリの `.yml` は、読みません。サブディレクトリの `.lua` は、`require` で読むモジュールです（[Lua で書く](./lua.md)）。
- 名前が `.` で始まるフォルダの中のファイルは、定義としてもモジュールとしても読みません。
- Session に渡すファイルは、どのフォルダにも置けます。フォルダの名前は、ファイルの扱いに関わりません。

## 層の並び

サーバは、定義、Lua のモジュール、Session に渡すファイルを、対象の worktree から決まる層の並びの順に探し、先に見つけた層のファイルを使います。

| 対象 | 探す順 |
| --- | --- |
| 信用したリポジトリの worktree | リポジトリの層、利用者の層、builtin |
| それ以外 | 利用者の層、builtin |

「それ以外」には、worktree を対象にしない場合と、信用していないリポジトリの worktree を対象にする場合が当たります。
一覧、詳細、起動、診断、起動メニューは、同じ worktree を対象にすると、同じ並びを使います。
worktree ごとに `.releash/` の中身が違う場合、サーバは対象の worktree の `.releash/` を使います。

先に探す層に同じ名前のファイルを置くと、後の層のファイルの代わりにそのファイルを使います。

- 利用者の層に `simple.yml` を置くと、`simple` の詳細と起動は、builtin の `simple.yml` の代わりにそのファイルを使います。
- 利用者の層に `prompts/policies/coding.md` を置くと、builtin の定義が参照する `prompts/policies/coding.md` も、置いたファイルの本文になります。
- 置いた定義に誤りがあっても、サーバは後の層の定義で代わりにしません。上の例の `simple` は、置いた定義を直すまで起動できません。
- 代わりに使われなくなった定義とファイルは、一覧と診断の結果に、使われるファイルとともに出ます（[Diagnostic](../reference/diagnostics.md)）。

Settings の「Workflows」の「Worktree」で worktree を選ぶと、その worktree で使われる定義と `prompts` のファイルの一覧、詳細、診断が出ます。
「選択なし」では、利用者の層と builtin だけが出ます。
builtin は外部エディタで開けません。
Settings の「Workflows」では、builtin の workflow の Node と、`prompts` のファイルの本文を確かめられます。

## workflow の名前

workflow の名前は、定義のファイルの拡張子を除いた名前です。
`review-diff.yml` は、`review-diff` として一覧に出て、その名前で起動できます。

- ファイル名の規則は、ほかの名前と同じです（[名前](../reference/workflow-language.md#名前)）。合わないファイル名の定義は `WFN001` です。
- 同じ層の直下に同じ名前の `.yml` と `.lua` を置くと、両方のファイルが `WFN003`（`workflow name 'foo' is duplicated`）になり、その名前の workflow は起動できません。

## Session に渡すファイル

Session の `prompts` には、Session に渡すファイルを、層の直下から見た相対パスで書きます（例: `prompts/review-diff.md`）。
ファイルの本文がどう渡るかは [Session](./sessions.md) にあります。

- サーバは、パスを層の並びの順に探し、最も近い層のファイルの本文を使います。パスを書いた定義がどの層にあっても、全部の層を同じ順で探します。そのため、リポジトリの層の定義は、利用者の層か builtin にだけあるファイルを使えます。
- サーバは、パスを書いたとおりに探します。フォルダの名前と拡張子は補いません。どの層にもファイルが無いパスは `WFR001` です。
- 空の文字列、`./` か `../` で始まるパス、`/` で区切った要素のどれかが `..` であるパス、絶対パスは `WFS004` です。
- ファイルの扱いは、パスを書いた欄（`system` か `user`）で決まります。ファイルを置いたフォルダの名前は、扱いに関わりません。
- Settings の「Workflows」の「Prompts」の一覧には、定義から参照されているファイルだけが出ます。
- 実行は、開始時に読んだ本文を最後まで使います。実行を始めた後にファイルを編集、改名、削除しても、その実行が Session に渡す本文は変わらず、その実行は失敗しません。編集後の本文は、編集の後に始めた実行が使います。

## リポジトリの信用

リポジトリの `.releash/` の定義は、コマンドを利用者の権限で実行できます。
そのため、サーバは、利用者が信用したリポジトリに限って `.releash/` を読みます。
信用の単位は、登録したリポジトリです。
信用したリポジトリでは、そのすべての worktree で、それぞれの `.releash/` を読みます。

- 信用するかをまだ決めていないリポジトリで、`.releash/` がある worktree を選ぶと、「このリポジトリの定義を信用しますか？」という確認が出ます。
  - 「信用する」を選ぶと、そのリポジトリのすべての worktree で、それぞれの `.releash/` の定義とファイルを使います。
  - 「信用しない」を選ぶと、信用していないままになります。同じリポジトリで確認が出直すことはありません。
- 信用を後から変えるには、Settings の「Repositories」でリポジトリを選び、「このリポジトリの定義を信用する」を切り替えます。オフにすると、そのリポジトリのすべての worktree で `.releash/` を読まなくなります。オフにする前に始めた実行は、開始時に読んだ定義とファイルの本文のまま進みます。
- サーバは、信用していないリポジトリの `.releash/` のファイルを、定義、モジュール、Session に渡すファイルのどれとしても読みません。まだ決めていないリポジトリも、信用していないリポジトリとして扱います。その worktree に `.releash/` があると、診断は、読んでいないことを `WFI001` で示します。
- 信用は、取り消すまで続きます。`.releash/` のファイルを書き換えても、ブランチを切り替えても、確認は出直しません。
- Releash は、信用の記録をリポジトリの中に作りません。

## 以前の置き場所からの移行

以前の Releash は、利用者の定義と Session に渡すファイルを、`~/Library/Application Support/releash/workflows/` に置いていました。

- `~/.releash/` が無い状態でサーバを起動すると、サーバは以前の置き場所の中身を `~/.releash/` に移します。移した定義、モジュール、Session に渡すファイルは、同じ名前と同じパスで使えます。
- 以前の置き場所の直下の `.releash/`（以前の Releash が補完用のファイルを作ったフォルダ）は、移さずに消します。このフォルダの中のファイルを `prompts` で参照している定義は、同じパスのファイルがどの層にも無ければ、移行の後に `WFR001` になります。
- `~/.releash/` が既にある場合、サーバはファイルを移さず、以前の置き場所を読みません。以前の置き場所の定義とファイルを使い続けるには、要るファイルを `~/.releash/` へ移してください。
- `RELEASH_WORKFLOWS_DIR` を指定してサーバを起動した場合、サーバはファイルを移しません。
- 移行は、シンボリックリンクのリンク先を書き換えません。以前の置き場所の中のファイルを絶対パスで指すリンクは、移行の後にリンク先を直してください。

## 置き方の例

YAML の `review-diff` と Lua の `write-report` を、次のように置きます。

```text
~/.releash/
├── review-diff.yml
├── write-report.lua
└── prompts/
    ├── project-rules.md
    ├── review-diff.md
    └── write-report.md
```

`prompts/policies/reviewing.md` と `prompts/policies/reporting.md` は builtin にあるので、置かなくても参照できます。
ほかの 3 つのファイルは、本文を書いて置きます。

`review-diff.yml`:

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
          - prompts/policies/reviewing.md
        user:
          - prompts/project-rules.md
          - prompts/review-diff.md
```

`write-report.lua`:

```lua
local r = require("releash")

local report = r.session{
  name = "report",
  provider = "claude",
  prompts = {
    system = { "prompts/policies/reporting.md" },
    user = {
      "prompts/project-rules.md",
      "prompts/write-report.md",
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
