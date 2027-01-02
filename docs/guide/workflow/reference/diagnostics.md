---
description: Diagnostic のコードの意味、診断の見方、直しても別の誤りが出る理由を知りたいときに読む。
---

# Diagnostic

Diagnostic は、サーバが定義を検査した結果です。
`error` の Diagnostic が 1 つでもある定義は、起動できません。
サーバは、定義の誤りを、型、参照の解決、名前の規則のどれかとして報告します。
同じ種類の誤りは、YAML と Lua のどちらで書いても、同じコードと文言になります。

## 見る場所

- Settings の「Workflows」の一覧では、error がある行にその件数が出ます。一覧の下には、全体の error と info の件数が出ます。詳細を開くと、「診断」に 1 件ずつ並びます。
- サーバの起動中に `releash workflow diagnostics --worktree <worktree>` を実行すると、その worktree で使われる定義を検査できます。`--dir <ディレクトリ>` を付けると、置く前の定義を検査できます。引数と終了コードは [`releash workflow diagnostics`](../../cli.md#releash-workflow-diagnostics) にあります。

```text
workflow simple user:simple.yml
workflow simple builtin:simple.yml hidden by user:simple.yml
prompt system user:prompts/policies/coding.md
builtin:prompts/policies/coding.md hidden by user:prompts/policies/coding.md

0 error, 0 info
```

先頭の行は、診断の対象にした定義（`workflow`）と `prompts` のファイル（`prompt` と、書いた欄 `system` か `user`）です。
`repository:` は対象の worktree の `.releash/` のファイル、`user:` は利用者の層のファイル、`builtin:` は builtin のファイルです。
`--dir` を付けた場合、`user:` は指定したディレクトリのファイルです。
近い層のファイルに隠れた定義とファイルは、`hidden by` の後に、使われるファイルを示します（[置き場所と名前](../guides/files.md)）。
上の例では、指定したディレクトリの `simple.yml` と `prompts/policies/coding.md` が、builtin の同じ名前のファイルを隠しています。

誤りがあると、1 件の Diagnostic ごとに、severity、コード、位置、対象（workflow、Node、field、`prompts` のファイル、定義のファイル）、文言の順に 1 行が並びます。

```text
workflow summarize-request user:summarize-request.yml
error WFR001 27:9 [workflow=summarize-request, node=print_summary, field=command.env.TEXT, user:summarize-request.yml]: unresolved reference 'result.body'

1 error, 0 info
```

## 直しても別の誤りが出る理由

サーバは、見つけた誤りをまとめて報告します。
ただし、次の誤りは、その先の検査の前提を崩すので、サーバはその誤りだけを報告します。

- ファイル名が名前の規則に合わない。
- 同じ層に同じ名前の定義がある。
- 未知の field、必須の field の欠落、値の形の誤りがあり、定義を読み込めない。
- `main` の Node が無い。
- 同じ名前の Node が複数ある。
- Node の数が上限を超えた。

Contract の宣言の誤りと、Node の `artifact` と `input` に書いた Contract の指定の誤りは、合わせて最初の 1 件だけを報告します。
配線、参照、名前の誤りは、見つけた分を報告します。
そのため、誤りを直すと、それまで報告されなかった誤りが出ることがあります。

Lua の定義では、Lua の書き方の誤りがあると評価がそこで止まり、Diagnostic は 1 件です（[Lua で書く](../guides/lua.md)）。

## 位置

YAML の定義では、位置は誤りのある行と列です。
Lua の定義では、Node を指す Diagnostic の位置は、その Node を作った builder を書いた行です。
Node を指さない Diagnostic の位置は、`main` の Node を作った builder の行です。

## コード

コードの頭文字が分類を表します。

| 頭文字 | 分類（stage） | 検査する内容 |
| --- | --- | --- |
| `WFS` | `parse_shape` | 型。構文、field の有無、値の形 |
| `WFR` | `resolve` | 参照の解決 |
| `WFN` | `name` | 名前の規則 |
| `WFI` | `resolve` | 誤りではない知らせ |

| コード | severity | 意味 |
| --- | --- | --- |
| `WFS001` | error | YAML の構文の誤り。定義のファイルを読み込めない |
| `WFS002` | error | その場所に書けない field を書いた |
| `WFS003` | error | 必須の field が無い |
| `WFS004` | error | field の値の形か範囲が違う |
| `WFS009` | error | Lua の構文の誤り |
| `WFS010` | error | Lua の評価の誤り。実行時の誤り、上限の超過、`r.workflow{}` を返さない定義、`r` に無い API の呼び出し |
| `WFS011` | error | Lua の `require` で読むファイルが、どの層にも無い |
| `WFR001` | error | 参照が、その場所で使える Node、値、Contract、ファイルを指さない。または、指す先の型がその場所に合わない |
| `WFR002` | error | 子が宣言した input に、`inputs` の配線が無い |
| `WFN001` | error | 名前が識別子の規則に合わない |
| `WFN002` | error | 名前に、その場所で使えない語を使った |
| `WFN003` | error | 同じ場所に同じ名前がある |
| `WFI000` | info | builtin の workflow 定義である |
| `WFI001` | info | 対象の worktree のリポジトリを信用していないので、`.releash/` を読んでいない |
| `WFI002` | info | builtin の `prompts` のファイルである |

どの規則がどのコードになるかは、その規則を書いたページにあります。
