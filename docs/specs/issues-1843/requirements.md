# Context

- `goal` は空だった。worktree のブランチが `feat/issues/1843` なので、入力文書を #1843 とした。
- 入力文書は [#1843「[07] workflow 定義と facet の解決を 1 か所にまとめる」](https://github.com/siro33950/releash/issues/1843) である。
- #1843 は、[マイルストーン #91](https://github.com/siro33950/releash/milestone/91) の方針 1 から 7 と方針 13 を実現する。
- #1843 は、#1841（[06]）の後に入れる。#1841 は main に入っている（ee260ab42）。
- リポジトリの定義を読むことと信用の確認、利用者の定義を `~/.releash` へ移すこと、補完ファイルを置く場所の変更は、#1686（[09]）が扱う。
- 実行を始める時点で facet の本文を固定することは、#1844（[08]）が扱う。
- マイルストーン #91 の方針 20 は、過去の記録との互換を持たないと定めている。
- この文書の「利用者の定義ディレクトリ」は、サーバが利用者の workflow 定義と facet を読むディレクトリを指す。既定は `~/Library/Application Support/releash/workflows` である。
- この文書の「builtin」は、Releash に同梱されていて、利用者がファイルを置かなくても使える workflow 定義と facet を指す。
- この文書の「出所」は、定義か facet のファイルが、利用者の定義ディレクトリのものか builtin のものかを指す。
- この文書の「隠れる」は、利用者の定義ディレクトリと builtin に同じ名前の定義か同じパスの facet があり、builtin のほうが使われないことを指す。
- この文書の「facet のパス」は、利用者の定義ディレクトリか builtin の直下を起点とする相対パスを指す。`facets/policies/coding.md` が例である。
- この文書の「一覧」と「詳細」は、設定の画面の、workflow 定義と facet の一覧と詳細を指す。
- この文書の「起動」は、利用者が workflow を名前で選んで実行を始めることを指す。
- この文書の「診断」は、利用者が `releash workflow diagnostics` か設定の画面で、workflow 定義と facet の Diagnostic を得ることを指す。「アプリの診断」は、そのうち `--dir` を付けないものと設定の画面のものである。
- この文書の「補完ファイル」は、サーバが利用者の定義ディレクトリの `.releash/` に作る、Lua の補完用のファイルを指す。

# Outcome

対象者は、workflow 定義を書く利用者と、builtin の workflow を選んで起動する利用者である。

現在は、どのファイルをその名前の定義として使うかが、一覧、詳細、起動、診断で違う。
一覧と詳細はファイル名を使い、起動は定義の `name` を使う。
利用者が builtin と同じ名前の定義を置くと、一覧と詳細には利用者の定義が出て、起動は重複として拒否される。
facet を探すフォルダは、定義の読み込みと Lua の補完で違うことがある。
設定の画面では、builtin の facet の本文と、隠れた定義を確認できない。

変更後は、利用者が一覧で選んだ workflow が、詳細で確認した定義と facet で起動する。
起動できないときは、設定の画面と `releash workflow diagnostics --dir` が、同じ原因と同じファイルを示す。
利用者は、builtin と同じ名前の workflow か、同じパスの facet を置いて、builtin を差し替えられる。
どのファイルが使われ、どの builtin が隠れたかを、一覧と診断で確認できる。

# Current Behavior

2026-12-22 に、main の b0a0ceb9f のコードと文書を読んで確認した。
Diagnostic の出力は、同じ日に、入っているアプリ（0.5.15）の `releash workflow diagnostics --dir <ディレクトリ>` で取った。
0.5.15 は 527db4fc6 のビルドである。
527db4fc6 から b0a0ceb9f までに、この節が挙げる file に入った変更は無い。
`git diff --stat 527db4fc6..b0a0ceb9f` を、この節が挙げる file と、`workflows`、`docs/guide`、`docs/glossary` の directory に絞って実行すると、出力は 0 件である。
一覧、詳細、起動の挙動は、コードを読んで確認した。アプリの画面を見ることと、workflow を起動することはしていない。

この節は、`server/src` の下の file を、次の名前で書く。ほかの file はリポジトリの直下からのパスで書く。

- `storage.rs`、`runtime_resolver.rs`、`builtin.rs`: `server/src` の下に、それぞれ 1 つだけある file。
- `summary_query.rs`、`diagnostics.rs`、`facet.rs`: 同じ名前の file のうち、`storage.rs` と同じ directory にあるもの。
- `lua/mod.rs`、`lua/options.rs`、`lua/stubs.rs`: `storage.rs` と同じ directory の、`lua/` にある file。
- 「定義を名前で読む file」: `storage.rs` と同じ directory の、名前が `definition_` で始まる file。1 つだけある。
- `wiring.rs`、`integration_test_support.rs`、`node_start.rs`: `server/src` の下に、それぞれ 1 つだけある file。
- `daemon.rs`: 同じ名前の file のうち、`generate_editor_support` を呼ぶもの。

## workflow の名前

- 一覧は、利用者の定義ディレクトリの直下にある `.yml` と `.lua` を、拡張子を除いたファイル名で並べる（`summary_query.rs` 27 行から 39 行、`storage.rs` 215 行から 232 行）。サブフォルダは読まない。
- 詳細と「外部エディタで開く」は、名前に `.yml` か `.lua` を付けたファイルを探す（定義を名前で読む file の 57 行から 63 行、`storage.rs` 279 行から 304 行）。
- 起動は、直下の `.yml` と `.lua` を読み、定義の `name` が選んだ名前と同じものを探す（`runtime_resolver.rs` 46 行から 84 行、比べる箇所は 62 行）。
- 他に候補が無い `foo.yml` に `name: bar` と書くと、一覧と詳細では `foo`、起動では `bar` になる。YAML の診断は、この不一致を報告しない。再現手順の手順 2 で確認した。
- Lua の診断は、`name` とファイル名の不一致を `WFS006` にする（`diagnostics.rs` 277 行から 293 行）。
- YAML の最上位は、`name`、`description`、`builtin`、`schemas`、`nodes` を受け付ける（`diagnostics.rs` 361 行）。ほかの項目は `WFS002`（`unknown workflow field`）になる（`diagnostics.rs` 1115 行から 1142 行）。
- Lua の `r.workflow{}` は、`name`、`description`、`main` を受け付ける（`lua/options.rs` 285 行から 292 行）。

## builtin と同じ名前、同じ出所の中の重複

- 一覧は、利用者の定義ディレクトリに同じ名前のファイルがあると、builtin の行を出さない（`summary_query.rs` 40 行から 56 行）。詳細は、利用者のファイルを先に探す（定義を名前で読む file の 57 行から 63 行）。
- 起動は、builtin も候補に入れる（`runtime_resolver.rs` 87 行から 106 行）。候補が 2 つ以上あると、`WFS006`（`workflow name '<name>' is duplicated`）で拒否する（同じ file の 114 行から 131 行）。利用者が `name: simple` の `simple.yml` を置くと、一覧と詳細には利用者の定義が出て、起動は拒否される。
- 利用者の定義ディレクトリに `foo.yml` と `foo.lua` があると、一覧は 1 行にまとめ、説明を `Duplicate workflow definition` にする（`summary_query.rs` 58 行から 70 行）。詳細と「外部エディタで開く」は `WFS006` で失敗する（`storage.rs` 291 行から 303 行）。
- `--dir` の診断は、builtin と同じ名前の定義も、同じディレクトリの `dup.yml` と `dup.lua` も報告しない。再現手順の手順 2 で確認した。
- アプリの診断は、利用者の定義ディレクトリに同じ名前のファイルがある builtin を、対象から外す（`diagnostics.rs` 1678 行から 1700 行）。外したことは報告しない。

## facet

- YAML は、Session の `facets` に facet の key を書く（`docs/glossary/WORKFLOW.md` 251 行から 272 行）。Lua は、`require("facets")` で得た値を `f.policy.coding` のように渡す（`lua/mod.rs` 602 行、650 行から 666 行）。
- facet を探す起点は、`<定義ディレクトリ>/facets` がディレクトリならそこ、無ければ定義ディレクトリである（`facet.rs` 13 行から 20 行）。アプリも `--dir` も、この起点を使う（`wiring.rs` 254 行から 257 行、`diagnostics.rs` 1416 行から 1417 行）。
- facet は、起点の下の、`policies` などの種類別のフォルダから、`<key>.md` で探す。無ければ builtin を使う（`facet.rs` 80 行から 99 行）。
- `<定義ディレクトリ>/facets` があると、定義ディレクトリ直下の `policies/` は読まれない。再現手順の手順 3 で確認した。
- facet の一覧は、起点の種類別のフォルダにある全ファイルと、builtin の全 facet を並べる（`facet.rs` 143 行から 161 行）。定義から参照されていないものも出る。
- 補完ファイルを作る処理は、`<定義ディレクトリ>/facets` を見ず、定義ディレクトリを起点にして facet を集める（`lua/stubs.rs` 139 行から 149 行、177 行）。`<定義ディレクトリ>/facets` があると、定義の読み込みと補完で、探すフォルダが違う。
- 補完ファイルを作る処理は、`.releash/facets.lua` と、builtin の facet の本文の写し（`.releash/facets/<種類>/<key>.md`）を作る（`lua/stubs.rs` 147 行から 149 行、198 行から 217 行）。この処理を呼ぶのは、サーバの起動時である（`daemon.rs` 468 行から 473 行）。

## 診断の対象

- アプリの診断は、利用者の定義ディレクトリの定義、builtin の定義、全 facet を対象にする（`diagnostics.rs` 1403 行から 1412 行）。
- `--dir` の診断は、指定したディレクトリの定義と、そこから参照する facet を対象にする（`diagnostics.rs` 1416 行から 1423 行）。builtin の workflow は対象に入れない（同じ file の 1678 行）。
- builtin の workflow には `WFI000`、builtin の facet には `FAC000` の info が出る（`diagnostics.rs` 1521 行から 1531 行、1807 行から 1816 行）。利用者のファイルが使われた facet には出ない。再現手順の手順 4 で確認した。

## builtin

- builtin の workflow は、`development`、`simple`、`bugfix`、`review`、`review-fix` の 5 本である。`builtin.rs` の 17 行から 43 行の表が、`workflows/` の直下の YAML を、ビルド時に取り込む。説明の文も、この表に書かれている。
- builtin の facet は、`builtin.rs` の 210 行からの表が、`workflows/facets/` の 62 個のファイルを、ビルド時に取り込む。
- builtin の workflow を足すには、ファイルに加えて、この表への追記が要る（`AGENTS.md` の「構成で押さえる点」）。
- builtin の定義の読み込みは、利用者の定義と同じ診断のあとに、もう一度検査を呼ぶ（`builtin.rs` 131 行から 146 行）。
- リポジトリは、5 本の Lua の定義を `workflows/lua/` に、YAML の定義を `workflows/` の直下に持つ。5 本の YAML は、どれも 1 行に `name` を持ち、facet を key で参照する。5 本の Lua は、どれも 2 行で `require('facets')` を使い、`r.workflow{}` に `name` を渡す。該当する行は次のとおりである。

  | workflow | YAML の key での参照 | Lua の `require('facets')` で得た値の参照 | Lua の `r.workflow{}` |
  | --- | --- | --- | --- |
  | `development` | `workflows/development.yml` 122 行 | `workflows/lua/development.lua` 20 行 | 83 行 |
  | `simple` | `workflows/simple.yml` 27 行、28 行 | `workflows/lua/simple.lua` 9 行 | 21 行 |
  | `bugfix` | `workflows/bugfix.yml` 38 行 | `workflows/lua/bugfix.lua` 9 行 | 33 行 |
  | `review` | `workflows/review.yml` 35 行 | `workflows/lua/review.lua` 9 行 | 30 行 |
  | `review-fix` | `workflows/review-fix.yml` 32 行 | `workflows/lua/review-fix.lua` 9 行 | 27 行 |

- `workflows/examples/full-cycle-development.yml` は、facet を key で参照する（260 行から 262 行）。

## 設定の画面と API

- 一覧は、builtin の行に `builtin` と表示する（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift` 40 行、55 行）。出所のファイルは表示しない。
- 「外部エディタで開く」は、builtin でない workflow と facet の詳細に出る（同じ file の 102 行から 103 行、144 行から 145 行）。
- workflow の詳細は、説明、Diagnostic、Node を表示する（同じ file の 108 行から 118 行）。facet の詳細は、key、種類、説明、Diagnostic、参照元を表示する（同じ file の 150 行から 171 行）。facet の本文は表示しない。
- API が返す一覧の項目は、workflow が名前、説明、`builtin`、実行中か、形式である（`proto/client.proto` 1306 行から 1313 行）。facet が key、種類、説明、`builtin` である（同じ file の 1266 行から 1271 行）。
- テスト用のビルドには、facet を保存する処理と削除する処理が残っている（`facet.rs` 114 行から 141 行、`integration_test_support.rs` 1077 行、1081 行）。

## 実行中の workflow

- 実行中の workflow は、最初の指示を作る Session を始める処理のたびに、定義が参照する facet の本文を、種類と key で取得する。同じ処理で始める Session は、取得した本文を共有する（`node_start.rs` 136 行から 145 行）。最初の指示を作る Session が無い処理では、本文を取得しない。
- 取得する本文は、利用者のファイルがあればその中身、無ければビルド時に取り込んだ builtin の本文である（`facet.rs` 80 行から 99 行、`builtin.rs` 581 行から 586 行）。
- 読む処理は `load_workflow_facet_contents` である。同じ名前の `facet.rs` のうち、この処理を定義するものの 15 行から 24 行にある。

## 文書

- `docs/glossary/WORKFLOW.md` は、YAML の最上位の `name` と `builtin` を説明する（39 行から 41 行）。Lua の例は `require("facets")` を使う（426 行）。`.releash/facets.lua` を補完用の生成物として挙げる（516 行）。
- `docs/guide/workflow/common.md` は、次を説明する。
  - 20 行から 23 行: ファイル名と `name` を一致させること。一致しない YAML は一覧に出ても起動できないこと
  - 26 行から 34 行: builtin と同じ名前の workflow を置くと、起動が `WFS006` で拒否されること
  - 189 行から 190 行: `.releash/facets.lua` と、builtin の facet の本文の写し
- `docs/guide/workflow/lua.md` の例は `require("facets")` を使う（17 行、88 行）。`docs/guide/workflow/yaml.md` は、`facets` に key を書くと説明する（170 行から 172 行）。

## 再現手順

1. 3 つの空のディレクトリ `a`、`b`、`c` を作る。

2. `a` に、次の 4 つを置く。`foo.yml`（`name: bar`）、`simple.yml`（`name: simple`）、`dup.yml`（`name: dup`）、`dup.lua`（`name = 'dup'`）である。3 つの YAML は、`name` のほかは次の中身である。

   ```yaml
   name: bar
   description: test
   nodes:
     main:
       sequence:
         children:
           - a:
               command: 'true'
   ```

   ```lua
   local r = require('releash')
   local a = r.command{ name = 'a', command = 'true' }
   local main = r.sequence{ children = { r.child{ node = a } } }
   return r.workflow{ name = 'dup', description = 'test', main = main }
   ```

   `releash workflow diagnostics --dir a` の出力は、次のとおりである。終了コードは 0 である。

   ```
   0 error, 0 info
   ```

3. `b` に、`facets/policies/own.md` と `policies/rootonly.md` を置く。`policy: own` を参照する `usefacet.yml` と、`policy: rootonly` を参照する `useroot.yml` を置く。2 つの YAML は、`name` と `policy` のほかは次の中身である。

   ```yaml
   name: usefacet
   description: test
   nodes:
     main:
       sequence:
         children:
           - s
     s:
       session:
         provider: codex
         facets:
           policy: own
   ```

   `releash workflow diagnostics --dir b` の出力は、次のとおりである。終了コードは 3 である。

   ```
   error FAC002 [workflow=useroot, node=s, field=policy, facet=policy/rootonly]: node 's' が存在しないファセット 'rootonly' (policy) を参照しています

   1 error, 0 info
   ```

4. `c` に、`policies/coding.md` と、`policy: coding` を参照する `usebuiltin.yml` を置く。`coding` は builtin の policy にもある。`releash workflow diagnostics --dir c` の出力は、次のとおりである。終了コードは 0 である。

   ```
   0 error, 0 info
   ```

## 確認していないこと

- 設定の画面で、一覧と詳細の表示を見ること。
- 手順 2 の `foo`、`bar`、`simple`、`dup` を起動して、結果を見ること。

# Scope / Non-goals

## Scope

- workflow の名前を、定義ファイルの名前で決めること。YAML の最上位と Lua の `r.workflow{}` から、`name` と `builtin` を無くすこと。
- 一覧、詳細、起動、アプリの診断、`--dir` の診断、「外部エディタで開く」が、同じ名前について同じファイルを使うこと。
- 利用者の定義ディレクトリの定義が、同じ名前の builtin を隠すこと。隠れた定義を、一覧と診断に示すこと。
- facet の参照を、facet のパスの 1 種類にすること。key での参照、種類別のフォルダからの探索、Lua の `require("facets")` を無くすこと。
- 補完ファイルを facet のパスの書き方に合わせ、`.releash/facets.lua` と builtin の facet の本文の写しを作らなくすること。
- builtin を、アプリに同梱したファイルから読むこと。builtin の追加を、ファイルの追加だけでできるようにすること。
- builtin の 5 本、`workflows/examples/` の例、文書の例を、新しい書き方に移すこと。
- 設定の画面で、定義と facet の出所とファイル、隠れた定義と facet、facet の本文を確認できるようにすること。
- テスト用のビルドに残る、facet を保存・削除する処理を無くすこと。
- `docs/glossary/WORKFLOW.md` と `docs/guide/workflow/` の書き換え。

## Non-goals

- リポジトリの `.releash/` を定義の出所に加えることと、その信用の確認。#1686 が扱う。
- 利用者の定義ディレクトリを `~/.releash` へ移すこと。#1686 が扱う。
- 補完ファイルを置く場所を変えること。#1686 が扱う。
- 実行を始める時点で、その実行が使う facet の本文を固定すること。#1844 が扱う。
- 利用者が自分で置いた workflow 定義と facet の書き換え。利用者が、利用者ガイドに従って行う。
- この変更の前に始めた実行を、今の版で続けられるようにすること。マイルストーン #91 の方針 20 が、過去の記録との互換を持たないと定めている。
- `docs/specs/` にある過去の spec の書き換え。過去の spec は、その時点の記録として残す。

# Requirements

- R-001: workflow の名前は、定義ファイルの、拡張子を除いたファイル名である。利用者の定義ディレクトリの直下にある `foo.yml` か `foo.lua` は、一覧に `foo` として出て、`foo` の名前で起動できる。
- R-002: 利用者の定義ディレクトリと builtin の、サブフォルダにある `.yml` と `.lua` は、一覧にも、起動の候補にも出ない。
- R-003: YAML の最上位に `name` か `builtin` を書いた定義と、Lua の `r.workflow{}` に `name` か `builtin` を渡した定義は、ほかの未知の項目を書いたときと同じ `WFS002` の Error の Diagnostic になる。Node と Contract の `name` は、今と同じく書ける。
- R-004: ファイル名が workflow 名の規則（先頭が ASCII 英数字、2 文字目以降が ASCII 英数字、`-`、`_`）に合わない定義は、`WFS006` の Error の Diagnostic になり、起動できない。
- R-005: 利用者の定義ディレクトリと builtin に同じ名前の定義があるとき、その名前の詳細、起動、「外部エディタで開く」は、利用者の定義ディレクトリのファイルを使う。利用者のファイルに誤りがあるときも、builtin の定義は使われず、その名前は利用者のファイルの誤りで起動できない。
- R-006: 一覧は、定義ごとに、出所とファイルを示す。隠れた builtin の定義も一覧に出て、利用者の定義ディレクトリの定義が優先されたことを示す。
- R-007: 利用者の定義ディレクトリか builtin の、同じ出所の直下に `foo.yml` と `foo.lua` の両方があるとき、2 つのファイルは、どちらも名前の重複の誤り（`WFS006`）になる。一覧は、`foo` が重複していることと 2 つのファイルを示す。アプリの診断は、2 つのファイルのそれぞれに Diagnostic を出す。`--dir` の診断は、重複が指定したディレクトリにあるときに、2 つのファイルのそれぞれに Diagnostic を出す。重複が、`foo` の名前で使われる出所にあるとき、`foo` の詳細は、重複していることと 2 つのファイルを示し、`foo` は起動できない。`foo` の名前で使われる出所は、利用者の定義ディレクトリの直下に `foo` のファイルがあれば利用者の定義ディレクトリ、無ければ builtin である（R-005）。重複が利用者の定義ディレクトリにあるとき、`foo` を「外部エディタで開く」操作は、どちらのファイルも開かずに、重複の誤りで失敗する。
- R-008: 同じ利用者の定義ディレクトリに対して、一覧、詳細、起動、アプリの診断、`releash workflow diagnostics --dir` は、それぞれが対象にする定義の同じ名前について、同じ出所の同じファイルを指す。誤りのある定義について、これらのうちその定義を対象にするものが示す Diagnostic の `code` と `message`、対象のファイルは一致する。
- R-009: 診断の結果は、対象にした定義と facet のそれぞれについて、出所とファイルを示す。隠れた builtin の定義と facet については、利用者の定義ディレクトリのどのファイルが優先されたかを示す。
- R-010: `releash workflow diagnostics --dir <ディレクトリ>` は、指定したディレクトリを利用者の定義ディレクトリとして扱う。対象は、今と同じく、指定したディレクトリの定義と、そこから参照する facet である。隠れていない builtin の workflow は、builtin の直下で重複しているもの（R-007）を含めて、対象に入れない。
- R-011: Session の `facets` の 3 つの欄には、facet のパスを書く。YAML と Lua で同じパスを書いた定義は、同じファイルを参照する。Lua では、`policy = "facets/policies/coding.md"` のように文字列で書く。
- R-012: facet のパスは、利用者の定義ディレクトリ、builtin の順に探され、先に見つかったファイルの本文が使われる。両方に同じパスのファイルがあれば、利用者の定義ディレクトリの本文が使われる。builtin の定義からの参照も、同じ順で探される。
- R-013: facet の種類は、参照を書いた `facets` の欄で決まる。ファイルを置いたフォルダの名前は、種類に関わらない。
- R-014: 利用者の定義ディレクトリにも builtin にもファイルが無いパスを参照した定義は、`FAC002` の Error の Diagnostic になる。パスは書いたとおりに探され、種類別のフォルダの名前と拡張子は補われない。`policy: coding` のような従来の key での参照は、直下に `coding` という名前のファイルが無ければ、`policies/coding.md` があっても `FAC002` になる。
- R-015: `./` か `../` で始まる指定、`..` を含む指定、絶対パスを `facets` に書いた定義は、`FAC001` の Error の Diagnostic になる。
- R-016: Lua で `require("facets")` を書いた定義は、存在しないものを `require` したときと同じ `WFS011` の Error の Diagnostic になる。
- R-017: facet の一覧は、隠れていない定義から参照されたファイルを、種類ごとに示す。各項目は、facet のパス、種類、出所を示す。どの定義からも参照されていないファイルは、一覧に出ない。隠れた builtin の facet は、一覧に出て、利用者の定義ディレクトリのファイルが優先されたことを示す。
- R-018: facet の詳細は、facet のパス、種類、出所、本文、参照元を示す。
- R-019: 利用者の定義ディレクトリのファイルが使われる workflow と facet の詳細には、「外部エディタで開く」が表示され、そのファイルが開く。
- R-020: builtin の workflow の詳細は、説明と Node を示す。builtin の facet の詳細は、本文を示す。どちらにも「外部エディタで開く」は表示されない。
- R-021: ビルドしたアプリは、アプリに同梱されたファイルから builtin を読む。リポジトリの `workflows/` が無い Mac でも、builtin の workflow は一覧に出て、起動できる。
- R-022: リポジトリの `workflows/` に、workflow 定義のファイルと、その定義が参照する facet のファイルを足してアプリをビルドすると、ほかの変更なしに、その workflow が builtin として一覧に出て、起動できる。開発者がリポジトリの `workflows/` の定義か facet を書き換えて `./nx run macos:dev` でアプリを起動すると、詳細と起動に、書き換えた後の内容が出る。リポジトリのテストが builtin の workflow を起動するとき、その実行は、リポジトリの `workflows/` の今の定義と facet の本文を、builtin として使う。テストが使う利用者の定義ディレクトリに、同じ名前の定義か同じパスの facet があるときは、テストの実行でも、利用者の定義ディレクトリのものが優先される（R-005、R-012）。リポジトリの `workflows/` の定義か facet に、builtin の workflow の診断で Error の Diagnostic が出る書き換えを持ち込むと、リポジトリの検証は失敗し、その workflow と Error の Diagnostic を示す。
- R-023: builtin の `development`、`simple`、`bugfix`、`review`、`review-fix` は、一覧に 1 回ずつ出る。5 本は、診断で Error の Diagnostic が 0 件である。
- R-024: リポジトリは、builtin の 5 本を、Lua の定義と YAML の定義の両方で持つ。どちらも、`name` と `builtin` を持たず、facet をパスで参照する。YAML の定義は、Lua の定義を変換した結果と同じである。2 つの食い違いを持ち込むと、リポジトリの検証は、2 つを比べる検査で失敗する。
- R-025: `workflows/examples/` の例と、`docs/guide/workflow/` の例は、`name` と `builtin` を持たず、facet をパスで参照する。
- R-026: サーバが起動時に作る補完ファイルは、`r.session{}` の `facets` のうち、facet を 1 つ書く欄を文字列として、facet を並べて書く `knowledge` を文字列の並びとして示す。`r.workflow{}` の項目に、`name` と `builtin` を示さない。
- R-027: `.releash/` が無い利用者の定義ディレクトリでサーバを起動しても、`.releash/facets.lua` と、builtin の facet の本文の写し（`.releash/facets/`）は作られない。
- R-028: Releash は、テスト用のビルドを含めて、facet を保存する操作と削除する操作を持たない。
- R-029: `docs/glossary/WORKFLOW.md` は、次を述べる。workflow の名前がファイル名であること。直下の `.yml` と `.lua` だけが定義であること。利用者の定義ディレクトリが builtin より優先されること。同じ出所の中の重複が誤りであること。facet をパスで参照すること、探す順、種類の決まり方。YAML の最上位と `r.workflow{}` の `name` と `builtin`、key での facet の参照、`require("facets")`、`.releash/facets.lua` の説明を持たない。
- R-030: `docs/guide/workflow/` は、既存の定義の書き換え方と、ファイルの配置の例を、YAML と Lua の両方で示す。例に従って書き換えた定義は、YAML でも Lua でも起動できる。

# Assumptions

なし

# Invariants

なし

# Risks

なし
