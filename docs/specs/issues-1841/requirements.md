# Context

- `goal` は空だった。worktree のブランチが `feat/issues/1841` なので、入力文書を #1841 とした。
- 入力文書は [#1841「[06] 検査を domain に集め、Lua の検査と補完を YAML の定義に揃える」](https://github.com/siro33950/releash/issues/1841) である。
- #1841 は、[マイルストーン #91](https://github.com/siro33950/releash/milestone/91) の方針 8、方針 9 と、方針 10 のうち辞書を自動で作る部分を実現する。
- #1841 は、#1914（[01]）、#2173（[02]）、#1915（[03]）、#1916（[04]）、#1917（[05]）の後に入れる。5 つとも main に入っている。
- `docs/glossary/WORKFLOW.md` の「Diagnostic」の節は、YAML と Lua の同じ定義上の誤りに、同じ `code`、`stage`、`message` の Diagnostic を使うと定めている。
- マイルストーン #91 の方針 9 は、Lua を、YAML と同じ定義を生成するだけの機能と定めている。判断は YAML の定義の規則に乗る。
- この文書の「診断」は、利用者が `releash workflow diagnostics` か設定の画面で、workflow 定義の Diagnostic を得ることを指す。
- この文書の「Lua の書き方の誤り」は、Lua の構文の誤り、Lua の評価の誤り、builder の引数の誤り（未知の項目、必須の項目の省略、値の形の違い）を指す。builder は、`r.session{}` や `r.fanout{}` のように、Lua で定義の部品を作る呼び出しである。
- この文書の「定義の内容の誤り」は、YAML で書いても Lua で書いても起こり得る誤りを指す。参照先が無い、Contract が合わない、到達できない Node がある、などである。
- この文書の「同じ内容の YAML の定義」は、ある Lua の定義が builder で書いた Node、Contract、配線、辺を、そのまま YAML で書いた定義を指す。
- この文書の「補完ファイル」は、Releash が workflows ディレクトリに作る `.releash/releash.lua` を指す。#1841 の「補完用の辞書」と同じものである。
- この文書の「builtin」は、Releash に組み込まれていて、利用者がファイルを置かなくても選べる workflow を指す。
- #1841 は、builtin の差し替えを含む。差し替え後の 5 本の用途と参考元は、#1841 の「builtin（旧 #1753）」の表にある。#1841 は、5 本それぞれの Node の構成、人の承認を置く位置、facet の文面を定めていない。参考元の URL は、2026-12-18 に取得できた。この文書は、参考元の中身を要求に写していない。
- #1841 は、Lua の `name` とファイル名の不一致を扱わない。`name` の項目は #1843（[07]）が廃止する。
- 補完ファイルを置く場所の変更は #1686（[09]）が扱う。`.releash/facets.lua` の廃止は #1843（[07]）が扱う。

# Outcome

対象者は、workflow 定義を書く利用者と、builtin の workflow を選んで起動する利用者である。

現在は、同じ内容の定義でも、YAML と Lua で診断の結果が違う。
YAML で Diagnostic が出ない定義が、Lua では Error になる。
同じ誤りに、YAML と Lua で違う code が付く。
Lua は、誤りを 1 件だけ報告することがある。
補完ファイルが示す項目は、Lua の読み込みが受け付ける項目と一致しない。
補完ファイルは、診断が Error にする `artifact` を `r.fanout{}` に示し、Lua の読み込みが受け付ける `artifact` を `r.sequence{}` に示さない。
builtin の 8 本は YAML で書かれていて、汎用の workflow が無い。

変更後は、Lua の定義の診断の結果が、同じ内容の YAML の定義と同じになる。
Lua の定義だけに出る Diagnostic は、Lua の書き方の誤りと、`name` とファイル名の不一致に限られる。
補完ファイルが builder ごとに示す内容は、Lua の読み込みが受け付けるものと一致する。
builtin は、汎用の 1 本と用途別の 4 本になる。

# Current Behavior

2026-12-18 に、main の 456c5d701 のコードと文書を読んで確認した。
Diagnostic の出力は、同じ日に、入っているアプリ（0.5.13）の `releash workflow diagnostics --dir <ディレクトリ>` で取った。
0.5.13 は bc4074cdd のビルドである。
bc4074cdd から 456c5d701 までに、この節が名前で挙げる file に入った変更は、delegate の削除（#1917）だけである。
`git log --oneline bc4074cdd..456c5d701` を、`lua/` のディレクトリ、`diagnostics.rs`、`routing.rs`、`validation.rs`、`builtin.rs` に絞って実行すると、出るのは cf4d062cd（#1917）の 1 件である。
同じ範囲の `git diff --shortstat` は、6 file、10 行の追加、399 行の削除である。
builtin の workflow を起動することと、アプリの画面を見ることはしていない。

この節は、`server/src` の下の file を、次の名前で書く。

- `lua/mod.rs`: workflow 定義の Lua を読み込む file。同じ名前の file のうち、`workflow/lua/` にあるほうである。
- `lua/stubs.rs`: 補完ファイルを作る file。
- `diagnostics.rs`: workflow 定義の Diagnostic を組み立てる file。同じ名前の file のうち、`workflow/` の直下にあるほうである。
- `builtin.rs`: builtin の workflow と facet を登録する file。
- `routing.rs`、`validation.rs`: `server/src/domain/workflow/services/` にある、定義の検査の file。

## YAML と Lua で結果が違う定義

定義と出力は「再現手順」に置く。

| 定義 | YAML | Lua |
| --- | --- | --- |
| どの Sequence の子でもない Node へ遷移する | Diagnostic 無し | `WFR001`（`rule target must be a sibling child`） |
| Contract を付けていない input の field を、子の `inputs` に渡す | Diagnostic 無し | `WFR003`（`input does not declare a contract`） |
| 中身が同じ Contract を、Fanout の `items` の要素と子の input に使う | Diagnostic 無し。1 つの Contract を名前で 2 か所から参照する | `WFT003`。名前を付けない Contract を 2 回作ると、`schema-1` と `schema-5` という別の Contract になる |
| 存在しない facet を参照する | `FAC002` | `WFR900`（`facet 'nosuch' does not exist`） |
| `name` がファイル名と違う | Diagnostic 無し | `WFS006` |

- YAML の診断は、遷移先について 2 つを検査する。1 つは、遷移先の Node が定義にあることである（`routing.rs` 321 行から 327 行）。もう 1 つは、遷移先が、同じ Sequence の子か、どの Sequence と Fanout の子でもない Node であることである（`routing.rs` 203 行から 224 行）。
- どの Sequence と Fanout の子でもない Node へ遷移する定義は、YAML では、どちらの検査も通る。
- 別の Sequence の子へ遷移する定義と、Fanout の子へ遷移する定義は、YAML では `WFC006` の Error になる。到達できなくなった Node の `WFC001` も出る。再現手順の手順 10 と手順 13 で確認した。
- Lua は、遷移先が同じ Sequence の子であることを検査する（`lua/mod.rs` 1964 行から 1970 行）。どの Sequence の子でもない Node へ遷移する定義も、別の Sequence の子へ遷移する定義も、Lua では `WFR001` の 1 件になる。
- Lua は、名前を付けない Contract に、作った順の番号で `schema-<番号>` の名前を付ける（`lua/mod.rs` 1720 行から 1723 行）。Fanout の `items` の要素と子の input は、Contract の名前で比べられる（`validation.rs` 761 行）。
- Lua の `WFR900` は、Lua が facet の参照を評価した時点で出る（`lua/mod.rs` 679 行から 684 行）。YAML の `FAC002` は、`diagnostics.rs` の 1989 行から 2003 行が出す。
- Lua の `name` とファイル名の不一致は、`diagnostics.rs` の 259 行から 275 行が出す。`docs/guide/workflow/common.md` の 21 行は、一致しない YAML が一覧に出ても起動できないと述べている。

## Lua が報告する誤りの数

- Lua の定義の読み込みが失敗すると、Diagnostic は、失敗の原因になった 1 件だけが出る（`diagnostics.rs` 219 行から 236 行）。Lua の書き方の誤りと、上の表の `WFR001`、`WFR003`、`WFR900` が当たる。2 つの builder に未知の項目を 1 つずつ渡した定義で、`WFS002` が 1 件だけ出た。
- Lua の定義の読み込みが成功すると、YAML と同じ検査が走り、見つかった誤りの全件が、Lua の行と一緒に出る（`diagnostics.rs` 238 行から 258 行）。`command` が空の Command を 2 つ持つ定義で、`WFS006` が 2 件、それぞれの行を指して出た。
- `name` とファイル名の不一致の `WFS006` は、読み込みが成功したときに、上の全件へ足される（`diagnostics.rs` 259 行から 275 行）。
- 読み込みが成功したあとの Diagnostic の位置は、その Diagnostic が指す Node を作る builder を書いた行である。Node を指さない Diagnostic の位置は、`main` の Node を作る builder を書いた行である（`diagnostics.rs` 239 行から 246 行）。
- 例外が 1 つある。`artifact` についての `WFS008` の位置は、その Node の builder の中で `artifact` を書いた箇所である（`diagnostics.rs` 247 行から 256 行、`lua/field_span.rs` 27 行から 53 行）。再現手順の手順 9 の出力で、`WFS008` の位置が `e-lua.lua:8:77` になっている。

## Lua の Node の名前

- Lua で 2 つの Node に同じ `name` を付けた定義は、`WFS006`（`node name 'same' is duplicated`）になる。Lua の定義の読み込みが、この時点で失敗する（`lua/mod.rs` 1678 行から 1688 行）。

## Fanout と Sequence の `artifact`

- YAML で Fanout に `artifact` を書くと、`WFT004` になる。message は「node 'fan' の artifact 'out' は Object Contract である必要があります」である。参照した Contract は Object である。
- YAML で Sequence に `artifact` を書くと、`WFS008` になる。message は「sequence node 'seq' cannot declare an artifact: the engine merges child Artifacts」である。
- `WFT004` の stage は `typecheck`、`WFS008` の stage は `parse_shape` である。再現手順の手順 11 の出力で確認した。
- Lua の `r.fanout{}` と `r.sequence{}` は、どちらも `artifact` を受け付ける。診断の結果は、YAML と同じ `WFT004` と `WFS008` である。
- `docs/glossary/WORKFLOW.md` の Lua API の表は、`r.fanout{}` にも `r.sequence{}` にも `artifact` を持たない（458 行、459 行）。

## 補完ファイル

- 補完ファイル（`.releash/releash.lua`）の中身は、`lua/stubs.rs` に書かれた決まった文面である（63 行から）。作るたびに同じ中身になる。
- Releash が作った facet の一覧が入るのは、別のファイル `.releash/facets.lua` である。一覧の文面を作る箇所は `lua/stubs.rs` の 236 行から 265 行、ファイルへ書く箇所は同じ file の 220 行から 221 行である。
- Lua の読み込みは、builder ごとに受け付ける項目の一覧を、補完ファイルの文面とは別に持つ。未知の項目を拒否する箇所は 13 ある（`lua/mod.rs` 742、812、879、938、1026、1061、1132、1243、1267、1308、1342、1357、1388 行）。
- 補完ファイルのテストは、`server/tests/internal/` の、名前が `workflow_lua_stubs.rs` で終わる file にある。補完ファイルを作る処理の名前を、`grep -rn` で `server` と `clients` の `.rs` と `.swift` から検索すると、テストで当たるのはこの file だけである。
- このテストは、作った補完ファイルを、テストの中に書いた行と比べる。比べているのは、`worktree` の項目、辺の条件の builder、`completion` の項目、`permission` の値、facet の一覧である。比べる箇所は、この file の 11 行から 36 行、54 行から 61 行、72 行から 75 行、106 行から 135 行、175 行から 184 行である。この file のテストを全部読んだ。Lua の読み込みが受け付ける項目の一覧を読んで比べるテストは、この file に無い。
- 2 つは、`r.sequence{}` の `artifact` で食い違っている。Lua の読み込みは受け付け、補完ファイルは持たない。0.5.13 が作った `~/Library/Application Support/releash/workflows/.releash/releash.lua` の 72 行から 78 行で確認した。
- 補完ファイルは、`r.fanout{}` に `artifact` を持つ（同じファイルの 67 行）。
- Releash が補完ファイルを作るのは、サーバの起動時だけである。補完ファイルを作る処理は `generate_editor_support` である（`lua/stubs.rs` 214 行）。この名前を `grep -rn` で `server/src` と `clients` から検索すると、テスト用の再公開を除いて、呼び出しは 1 か所である。サーバの起動時に部品を組み立てる `daemon.rs` の 471 行である。`server/src` に同じ名前の file は複数あり、この名前を含むのは 1 つである。アプリから起動しても、CLI から起動しても、サーバはこの処理を通る。

## builtin

- builtin の workflow は、次の 8 本である（`builtin.rs` 31 行から 72 行）。どれも `workflows/` の直下の YAML である。
  - `01_author-spec`
  - `02_implement-existing-spec`
  - `03_full-review`
  - `04_review-fix-policy`
  - `04_review-fix-policy-manual`
  - `05_review-fix`
  - `06_handle-pr-review`
  - `06_handle-pr-review-manual`
- リポジトリに、builtin の Lua の定義は無い。`ls workflows` の出力は、上の 8 本の `.yml`、`examples`、`facets` である。`find workflows -name '*.lua'` の出力は 0 件である。
- builtin の facet は、`builtin.rs` の 237 行からの一覧が登録する。本文は `workflows/facets/` にあり、`find workflows/facets -name '*.md'` の出力は 50 件である。Session への指示が 39 個、knowledge が 5 個、policy が 6 個である。

## 文書

- `docs/glossary/WORKFLOW.md` の「Lua」の節は、Lua の child の `inputs` が、Contract を持たない input の field を `WFR003` で拒否すると述べている（505 行）。
- `docs/guide/workflow/common.md` は、YAML と Lua の違いを次の行で説明している。
  - 22 行: `name` とファイル名が一致しない Lua は `WFS006`
  - 86 行: 存在しない facet は、YAML では `FAC002`、Lua では `WFR900`
  - 110 行: YAML は誤りをすべて報告し、Lua は最初の誤りだけを報告する
  - 133 行: `WFS006` は、Lua の `name` とファイル名の不一致と、`main` に付けた名前を含む
  - 144 行: `WFR001` は、Lua では同じ Sequence の子でない遷移先を含む
  - 151 行: `WFR900` は、Lua では存在しない facet の参照を含む
  - 179 行: `WFC007` は、Lua で同じ Node の値を複数の `r.child{}` に置いた場合を含む
- `docs/guide/workflow/lua.md` は、Lua だけの Error を次の行で説明している。
  - 79 行: 評価は最初の誤りで止まり、Diagnostic は 1 件ずつ出る
  - 156 行: `name` がファイル名と違うと `WFS006`
  - 231 行: 存在しない facet を参照すると `WFR900`
  - 391 行: Contract を付けていない input の field を渡すと `WFR003`
  - 442 行: 遷移先は同じ Sequence の子でなければならない（`WFR001`）
  - 591 行: Node の名前が重なると `WFS006`
- `docs/guide/workflow/common.md` の 193 行は、補完ファイルを作る時機を「アプリの起動時と、Settings の『Automation』で facet を保存・削除したとき」と述べている。
- `docs/` のうち `docs/specs/` を除く文書に、builtin の 8 本の名前は出てこない。次のコマンドの出力は 0 件である。

  ```sh
  grep -rlE "author-spec|implement-existing-spec|full-review|review-fix-policy|05_review-fix|handle-pr-review" docs --include='*.md' | grep -v '^docs/specs/'
  ```

## 再現手順

1. 空のディレクトリを作り、`facets/policies/do-work.md` に 1 行の本文を置く。以下の定義を、同じディレクトリに置く。

2. どの Sequence の子でもない Node へ遷移する定義を、YAML（`a-yaml.yml`）と Lua（`a2-lua.lua`）で置く。

   ```yaml
   name: a-yaml
   description: test
   nodes:
     main:
       sequence:
         children:
           - first:
               command: 'true'
               rules:
                 - next: other
     other:
       command: 'true'
   ```

   ```lua
   local r = require('releash')
   local other = r.command{ name = 'other', command = 'true' }
   local first = r.command{ name = 'first', command = 'true' }
   local main = r.sequence{ children = {
     r.child{ node = first, rules = { r.next(other) } },
   } }
   return r.workflow{ name = 'a2-lua', description = 'test', main = main }
   ```

3. 別の Sequence の子へ遷移する定義を、Lua（`a-lua.lua`）で置く。

   ```lua
   local r = require('releash')
   local inner_a = r.command{ name = 'inner_a', command = 'true' }
   local inner_b = r.command{ name = 'inner_b', command = 'true' }
   local group = r.sequence{ name = 'group', children = {
     r.child{ node = inner_a, rules = {} },
     r.child{ node = inner_b, rules = {} },
   } }
   local first = r.command{ name = 'first', command = 'true' }
   local main = r.sequence{ children = {
     r.child{ node = first, rules = { r.next(inner_b) } },
     r.child{ node = group },
   } }
   return r.workflow{ name = 'a-lua', description = 'test', main = main }
   ```

4. Contract を付けていない input の field を子に渡す定義を、YAML（`b-yaml.yml`）と Lua（`b-lua.lua`）で置く。

   ```yaml
   name: b-yaml
   description: test
   nodes:
     main:
       sequence:
         children:
           - group:
               inputs:
                 ctx: request
     group:
       input:
         - ctx
       sequence:
         children:
           - use:
               command: 'true'
               input:
                 - x
               inputs:
                 x: ctx.field
   ```

   ```lua
   local r = require('releash')
   local ctx = r.input('ctx')
   local x = r.input('x')
   local use = r.command{ name = 'use', command = 'true', input = { x } }
   local group = r.sequence{ name = 'group', input = { ctx }, children = {
     r.child{ node = use, inputs = { x = ctx.field } },
   } }
   local main = r.sequence{ children = {
     r.child{ node = group, inputs = { ctx = r.request } },
   } }
   return r.workflow{ name = 'b-lua', description = 'test', main = main }
   ```

5. 中身が同じ Contract を、Fanout の `items` の要素と子の input に使う定義を、YAML（`c-yaml.yml`）と Lua（`c-lua.lua`）で置く。

   ```yaml
   name: c-yaml
   description: test
   schemas:
     item:
       type: object
       properties:
         path: string
       required:
         - path
     plan_out:
       type: object
       properties:
         files:
           type: array
           items: item
       required:
         - files
   nodes:
     main:
       sequence:
         children:
           - plan
           - fan
     plan:
       session:
         provider: codex
         facets:
           policy: do-work
       artifact: plan_out
     fan:
       fanout:
         items: plan.files
         children:
           - work:
               command: 'true'
               input:
                 - file: item
               inputs:
                 file: items
   ```

   ```lua
   local r = require('releash')
   local f = require('facets')
   local function item()
     return r.schema.object{ properties = { path = r.schema.string{} }, required = { 'path' } }
   end
   local plan = r.session{
     name = 'plan',
     provider = r.provider.codex,
     facets = { policy = f.policy['do-work'] },
     artifact = r.schema.object{
       name = 'plan_out',
       properties = { files = r.schema.array{ items = item() } },
       required = { 'files' },
     },
   }
   local file = r.input('file', item())
   local work = r.command{ name = 'work', command = 'true', input = { file } }
   local fan = r.fanout{ name = 'fan', items = plan.files, children = {
     r.child{ node = work, inputs = { file = r.items } },
   } }
   local main = r.sequence{ children = { r.child{ node = plan }, r.child{ node = fan } } }
   return r.workflow{ name = 'c-lua', description = 'test', main = main }
   ```

6. 存在しない facet を参照する定義を、YAML（`d-yaml.yml`）と Lua（`d-lua.lua`）で置く。

   ```yaml
   name: d-yaml
   description: test
   nodes:
     main:
       sequence:
         children:
           - work:
               session:
                 provider: codex
                 facets:
                   policy: nosuch
   ```

   ```lua
   local r = require('releash')
   local f = require('facets')
   local work = r.session{ name = 'work', provider = r.provider.codex, facets = { policy = f.policy.nosuch } }
   local main = r.sequence{ children = { r.child{ node = work } } }
   return r.workflow{ name = 'd-lua', description = 'test', main = main }
   ```

7. Fanout と Sequence に `artifact` を書いた定義を、YAML（`e-yaml.yml`）と Lua（`e-lua.lua`）で置く。

   ```yaml
   name: e-yaml
   description: test
   schemas:
     out:
       type: object
       properties:
         done:
           type: boolean
       required:
         - done
   nodes:
     main:
       sequence:
         children:
           - fan
           - seq
     fan:
       fanout:
         children:
           - one:
               command: 'true'
       artifact: out
     seq:
       sequence:
         children:
           - two:
               command: 'true'
       artifact: out
   ```

   ```lua
   local r = require('releash')
   local function out()
     return r.schema.object{ properties = { done = r.schema.boolean() }, required = { 'done' } }
   end
   local one = r.command{ name = 'one', command = 'true' }
   local two = r.command{ name = 'two', command = 'true' }
   local fan = r.fanout{ name = 'fan', children = { r.child{ node = one } }, artifact = out() }
   local seq = r.sequence{ name = 'seq', children = { r.child{ node = two } }, artifact = out() }
   local main = r.sequence{ children = { r.child{ node = fan }, r.child{ node = seq } } }
   return r.workflow{ name = 'e-lua', description = 'test', main = main }
   ```

8. 次の 4 つの Lua の定義を置く。上から、`f-lua.lua`（2 つの builder に未知の項目）、`g-lua.lua`（同じ `name`）、`h-lua.lua`（空の `command` が 2 つ）、`i-lua.lua`（`name` がファイル名と違う）である。

   ```lua
   local r = require('releash')
   local a = r.command{ name = 'a', command = 'true', nosuch1 = 1 }
   local b = r.command{ name = 'b', command = 'true', nosuch2 = 1 }
   local main = r.sequence{ children = { r.child{ node = a }, r.child{ node = b } } }
   return r.workflow{ name = 'f-lua', description = 'test', main = main }
   ```

   ```lua
   local r = require('releash')
   local a = r.command{ name = 'same', command = 'true' }
   local b = r.command{ name = 'same', command = 'true' }
   local main = r.sequence{ children = { r.child{ node = a }, r.child{ node = b } } }
   return r.workflow{ name = 'g-lua', description = 'test', main = main }
   ```

   ```lua
   local r = require('releash')
   local a = r.command{ name = 'a', command = '' }
   local b = r.command{ name = 'b', command = '' }
   local main = r.sequence{ children = { r.child{ node = a }, r.child{ node = b } } }
   return r.workflow{ name = 'h-lua', description = 'test', main = main }
   ```

   ```lua
   local r = require('releash')
   local a = r.command{ name = 'a', command = 'true' }
   local main = r.sequence{ children = { r.child{ node = a } } }
   return r.workflow{ name = 'other-name', description = 'test', main = main }
   ```

   `name` がファイル名と違う YAML（`i-yaml.yml`）も置く。

   ```yaml
   name: other-yaml-name
   description: test
   nodes:
     main:
       sequence:
         children:
           - a:
               command: 'true'
   ```

9. `releash workflow diagnostics --dir <ディレクトリ>` を実行する。`a-yaml`、`b-yaml`、`c-yaml`、`i-yaml`、`other-yaml-name` の行は出ない。

   ```
   error WFR001 a-lua.lua:10:1 [workflow=a-lua]: rule target must be a sibling child
   error WFR001 a2-lua.lua:5:1 [workflow=a2-lua]: rule target must be a sibling child
   error WFR003 b-lua.lua:6:1 [workflow=b-lua]: input does not declare a contract
   error WFT003 c-lua.lua:18:1 [workflow=c-lua, node=fan, field=fanout.items]: fanout node 'fan' items do not match child 'work' input: items element Contract 'schema-1' does not match parameter 'file' Contract 'schema-5'
   error WFR900 d-lua.lua:3:1 [workflow=d-lua]: facet 'nosuch' does not exist
   error FAC002 [workflow=d-yaml, node=work, field=policy, facet=policy/nosuch]: node 'work' が存在しないファセット 'nosuch' (policy) を参照しています
   error WFT004 e-lua.lua:7:1 [workflow=e-lua, node=fan, field=artifact]: node 'fan' の artifact 'schema-1' は Object Contract である必要があります
   error WFS008 e-lua.lua:8:77 [workflow=e-lua, node=seq, field=artifact]: sequence node 'seq' cannot declare an artifact: the engine merges child Artifacts
   error WFT004 22:5 [workflow=e-yaml, node=fan, field=artifact]: node 'fan' の artifact 'out' は Object Contract である必要があります
   error WFS008 28:5 [workflow=e-yaml, node=seq, field=artifact]: sequence node 'seq' cannot declare an artifact: the engine merges child Artifacts
   error WFS002 f-lua.lua:2:1 [workflow=f-lua]: unknown field 'nosuch1'
   error WFS006 g-lua.lua:3:1 [workflow=g-lua]: node name 'same' is duplicated
   error WFS006 h-lua.lua:2:1 [workflow=h-lua, node=a, field=command]: command node 'a' の command は空にできません
   error WFS006 h-lua.lua:3:1 [workflow=h-lua, node=b, field=command]: command node 'b' の command は空にできません
   error WFS006 i-lua.lua:3:1 [workflow=i-lua, field=name]: Lua workflow name 'other-name' must match file name 'i-lua'
   ```

10. 手順 2 の `a-yaml.yml` の中身を、手順 3 の Lua と同じ内容の次の YAML に置き換えて、同じコマンドを実行する。`a-yaml` の行は、次の 3 件になる。

    ```yaml
    name: a-yaml
    description: test
    nodes:
      main:
        sequence:
          children:
            - first:
                command: 'true'
                rules:
                  - next: inner_b
            - group:
                sequence:
                  children:
                    - inner_a:
                        command: 'true'
                        rules: []
                    - inner_b:
                        command: 'true'
                        rules: []
    ```

    ```
    error WFC006 4:3 [workflow=a-yaml, node=group, field=children]: node 'group' child 'inner_b' violates child reference constraints: a child of composite 'group' cannot be a transition target from 'first'
    error WFC001 4:3 [workflow=a-yaml, node=group, field=nodes]: node 'group' is unreachable from the workflow entrypoint
    error WFC001 4:3 [workflow=a-yaml, node=inner_b, field=nodes]: node 'inner_b' is unreachable from the workflow entrypoint
    ```

11. `releash workflow diagnostics --dir <ディレクトリ> --json` を実行し、`WFT004` と `WFS008` の項目から `code`、`stage`、workflow、Node を取り出す。

    ```
    {"code":"WFT004","stage":"typecheck","workflow":"e-lua","node":"fan"}
    {"code":"WFS008","stage":"parse_shape","workflow":"e-lua","node":"seq"}
    {"code":"WFT004","stage":"typecheck","workflow":"e-yaml","node":"fan"}
    {"code":"WFS008","stage":"parse_shape","workflow":"e-yaml","node":"seq"}
    ```

12. 別の Sequence の子へ遷移し、遷移元の `command` が空である YAML（`j-yaml.yml`）を置いて、`releash workflow diagnostics --dir <ディレクトリ>` を実行する。`j-yaml` の行は、次の 4 件である。

    ```yaml
    name: j-yaml
    description: test
    nodes:
      main:
        sequence:
          children:
            - first:
                command: ''
                rules:
                  - next: inner_b
            - group:
                sequence:
                  children:
                    - inner_a:
                        command: 'true'
                        rules: []
                    - inner_b:
                        command: 'true'
                        rules: []
    ```

    ```
    error WFC006 4:3 [workflow=j-yaml, node=group, field=children]: node 'group' child 'inner_b' violates child reference constraints: a child of composite 'group' cannot be a transition target from 'first'
    error WFC001 4:3 [workflow=j-yaml, node=group, field=nodes]: node 'group' is unreachable from the workflow entrypoint
    error WFC001 4:3 [workflow=j-yaml, node=inner_b, field=nodes]: node 'inner_b' is unreachable from the workflow entrypoint
    error WFS006 4:3 [workflow=j-yaml, node=first, field=command]: command node 'first' の command は空にできません
    ```

13. Fanout の子へ遷移する YAML（`k-yaml.yml`）を置いて、同じコマンドを実行する。`k-yaml` の行は、次の 2 件である。

    ```yaml
    name: k-yaml
    description: test
    nodes:
      main:
        sequence:
          children:
            - first:
                command: 'true'
                rules:
                  - next: one
            - fan:
                fanout:
                  children:
                    - one:
                        command: 'true'
    ```

    ```
    error WFC006 4:3 [workflow=k-yaml, node=fan, field=children]: node 'fan' child 'one' violates child reference constraints: a child of composite 'fan' cannot be a transition target from 'first'
    error WFC001 4:3 [workflow=k-yaml, node=fan, field=nodes]: node 'fan' is unreachable from the workflow entrypoint
    ```

## 確認していないこと

- builtin の 8 本を起動して、工程が動くのを見ること。
- 設定の画面で、builtin の一覧と Diagnostic の表示を見ること。

# Scope / Non-goals

## Scope

- Lua の定義の診断の結果を、同じ内容の YAML の定義と同じにすること。
- Fanout に `artifact` を書いた定義の Diagnostic を、Sequence に書いた定義と同じ code、同じ stage にすること。
- 補完ファイルが示す内容を、Lua の読み込みが受け付けるものと一致させること。
- Lua の `r.sequence{}` の `artifact` を、`r.fanout{}` と同じ扱いにすること。#1841 が項目から外すと明記しているのは `r.fanout{}` だけである。人は 2026-12-18 に、#1841 の目的を完全に達成する側を選ぶと決めた。`r.sequence{}` に `artifact` を残すと、補完に出た項目を書くと Error になる食い違いが残る。
- builtin の 8 本を、`development`、`simple`、`bugfix`、`review`、`review-fix` の 5 本に差し替えること。5 本が使う builtin の facet の追加を含む。
- `docs/glossary/WORKFLOW.md` の「Lua」の節と、`docs/guide/workflow/` の書き換え。

## Non-goals

- Lua の `name` とファイル名の不一致の扱いを変えること。#1843 が `name` の項目を廃止する。
- Lua だけにある検査を、YAML へ広げること。#1841 は、広げずに削除すると定めている。
- 補完ファイルを置く場所を変えること。#1686 が扱う。
- `.releash/facets.lua` を作る動きを変えること。#1843 が廃止する。
- 利用者が自分で置いた workflow 定義の書き換え。利用者が行う。
- builtin の 8 本で始めた過去の実行を、今の版で続けられるようにすること。マイルストーン #91 の方針 20 が、過去の記録との互換を持たないと定めている。
- `docs/specs/` にある過去の spec の書き換え。過去の spec は、その時点の記録として残す。

# Requirements

- R-001: Lua の定義を診断したときに出る、定義の内容の誤りの Diagnostic は、同じ内容の YAML の定義を診断したときに出る Diagnostic と、件数、`code`、`stage`、`message` が同じである。
- R-002: Lua の定義だけに出る Diagnostic は、Lua の書き方の誤りと、`name` とファイル名の不一致に限られる。同じ内容の YAML の定義で Diagnostic が出ず、Lua の書き方の誤りも `name` の不一致も無い Lua の定義は、Diagnostic が出ない。次の 3 つの定義を含む。
  - どの Sequence の子でもない Node へ遷移する定義
  - Contract を付けていない input の field を参照する定義
  - 中身が同じ、名前を付けない Contract を 2 回作り、Fanout の `items` の要素と子の input に使う定義
- R-003: Lua で、存在しない facet を参照した定義は、同じ参照を YAML で書いた定義と同じ `FAC002` の Diagnostic になる。
- R-004: Lua で、名前を付けない Contract を複数作ったとき、中身が同じものは 1 つの Contract として読み込まれる。
- R-005: Lua で、複数の Node に同じ `name` を付けた定義は、名前の重複の Diagnostic にならない。それぞれの Node は、互いに違う名前を持つ別の Node として読み込まれる。
- R-006: Lua の定義に、定義の内容の誤りが複数あるとき、診断は全件を報告する。Node を指す Diagnostic の位置は、その Node を作る builder を書いた Lua の行を指す。Node を指さない Diagnostic の位置は、`main` の Node を作る builder を書いた Lua の行を指す。
- R-007: YAML で、Fanout に `artifact` を書いた定義は、Sequence に `artifact` を書いた定義と同じ `code`（`WFS008`）、同じ `stage`（`parse_shape`）の Diagnostic になる。`message` は、Fanout が Artifact を宣言できないことを述べる。
- R-008: Lua で、`r.fanout{}` か `r.sequence{}` に `artifact` を渡した定義は、builder に未知の項目を渡した定義と同じ `WFS002` の Diagnostic になる。
- R-009: 補完ファイルが builder ごとに示す、項目の名前、項目を省略できるかどうか、値の形は、Lua の読み込みがその builder で受け付けるものと一致する。Lua の読み込みが受け付けるものを変えた版の Releash は、変えた後の内容を示す補完ファイルを作る。
- R-010: 補完ファイルが示す内容と、Lua の読み込みが受け付けるものの食い違いを持ち込む変更は、リポジトリの検証で検出される。
- R-011: builtin として選べる workflow は、`development`、`simple`、`bugfix`、`review`、`review-fix` の 5 本である。今の 8 本は、builtin に無い。
- R-012: `development` は、依頼の内容を分析し、調査、設計、実装、検証、レビューのうち、その依頼に要る工程を選んで実行する。
- R-013: `simple` は、小規模な変更を実装し、結果を検証する。
- R-014: `bugfix` は、不具合を再現して原因を調べ、修正の前に失敗する回帰テストを作り、修正し、その回帰テストが成功することで修正を検証する。
- R-015: `review` は、コードを変更しない。複数の観点のレビューを並べて実行し、指摘を 1 つにまとめる。
- R-016: `review-fix` は、既存のレビューの指摘を確認し、指摘ごとの対応方針を決め、修正し、再び検証する。
- R-017: builtin の 5 本は、診断で Error の Diagnostic が 0 件である。
- R-018: リポジトリは、builtin の 5 本を、Lua の定義と YAML の定義の両方で持つ。YAML の定義は、Lua の定義を変換した結果と同じである。2 つの食い違いを持ち込む変更は、リポジトリの検証で検出される。
- R-019: `docs/glossary/WORKFLOW.md` の「Lua」の節は、Lua が YAML と同じ定義を生成することを述べる。Lua の定義だけに出る Diagnostic として、Lua の書き方の誤りと、`name` とファイル名の不一致を説明する。定義の内容について Lua だけが行う検査（Contract を付けていない input の field の拒否など）の説明を持たない。
- R-020: `docs/guide/workflow/` の文書は、YAML と Lua で Diagnostic が違うという説明を、`name` とファイル名の不一致を除いて持たない。Lua が報告する誤りの数の説明は、R-006 に合う。
- R-021: `docs/guide/workflow/common.md` は、補完ファイルを作る時機を、サーバの起動時だけと述べる。
- R-022: Lua の定義は、同じ内容の YAML の定義と同じ定義として読み込まれる。起動したとき、2 つの定義は、同じ Node を、同じ順で、同じ input の配線で実行する。
- R-023: Lua の builder に未知の項目を渡した定義は、今と同じく、`WFS002` の Error の Diagnostic が出る。

# Assumptions

なし

# Invariants

- Fanout の `items` の要素と、子の input は、Contract の名前で比べる。範囲は、`WFT003` を出す検査である。理由は、#1841 が、Contract を名前で比べる規則を変えないと定めているためである。
- YAML の定義の診断の結果は、Fanout に `artifact` を書いた定義を除いて、今と同じである。範囲は、`code`、`stage`、`message` である。理由は、#1841 が、Lua だけにある検査を YAML へ広げないと定めているためである。
- Lua の `name` がファイル名と違う定義は、今と同じ `WFS006` の Diagnostic になる。理由は、#1841 がこの検査を扱わず、#1843 が `name` の項目を廃止するためである。
- Lua の書き方の誤りは、今と同じ `code` の Diagnostic になる。範囲は、`WFS002`（builder の引数の誤り）、`WFS009`（構文）、`WFS010`（評価）、`WFS011`（`require`）である。理由は、#1841 が、Lua の側に残す誤りをこれらに限ると定めているためである。

# Risks

なし。
