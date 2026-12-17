# Context

- 入力文書は [#1917「[05] delegate を廃止する」](https://github.com/siro33950/releash/issues/1917) である。
- #1917 は、マイルストーン #91 の方針 21 を実現する。
- #1917 は、#1914（[01]）、#2173（[02]）、#1915（[03]）、#1916（[04]）の後に入れる。4 つとも main に入っている。#1916 の後に入った #2181 も main に入っている。
- この文書の「delegate」は、Session の定義に書く指定を指す。delegate を書いた Session が提出すると、Releash は別の Node（child）を実行し、その結果を同じ会話へ返す。YAML では `completion` の中に `delegate` と書く。Lua では Session の値に `delegate{...}` と書く。
- この文書の「往復」は、ある担当の提出を別の担当が確かめ、確かめた結果を受けて元の担当が直すことの繰り返しを指す。
- #1916 と #2181 により、利用者は、往復を Sequence の辺、`lifetime: singleton`、`loop_guard` で書ける。書き方は、`docs/guide/workflow/yaml.md` と `docs/guide/workflow/lua.md` の `lifetime` の節にある。
- この文書の「読み込めない実行の行」は、#1914 の R-002 と R-004 が定めた表示を指す。
- この文書の「定義の検査」は、workflow 定義のファイル 1 つを、facet のファイルを読まずに検査することを指す。facet の参照先があるかどうかと、facet の本文の検査は含まない。
- この文書の「Lua の補完ファイル」は、Releash が workflows ディレクトリに作る `.releash/releash.lua` を指す。
- マイルストーン #91 の方針 20 は、過去の記録との互換を持たないと定めている。
- マイルストーン #91 の「順序の理由」は、#1916 だけが入っている間に、利用者が自分の定義を書き換えるとしている。

# Outcome

対象者は、workflow 定義を書いて動かす利用者である。

現在は、往復の書き方が 2 つある。
delegate と、Sequence の辺に `lifetime: singleton` と `loop_guard` を組み合わせる書き方である。
delegate では、child の側の会話が、child を実行するたびに新しくなる。
確かめる担当は、前のやり取りを保てない。
定義の検査、画面、ガイドは、2 つの書き方の両方を扱っている。

変更後は、delegate が無い。
往復の書き方は、Sequence の辺に `lifetime: singleton` と `loop_guard` を組み合わせる 1 つになる。
delegate を書いた定義は、Error の Diagnostic になる。
リポジトリの例とガイドは、残る 1 つの書き方だけを載せる。

# Current Behavior

2026-12-17 に、main の 33868e3b1 のコードと文書を読んで確認した。
Diagnostic の出力は、同じ日に、入っているアプリ（0.5.13）の `releash workflow diagnostics --dir <ディレクトリ>` で取った。
0.5.13 は、33868e3b1 の 1 つ前のコミットである。
delegate を使う workflow を起動することはしていない。
delegate を書いた Session が動くときの挙動は、この節に書いていない。

## 定義の検査

- YAML で、`artifact` を持つ Session の `completion` に `delegate` を書いた定義は、Diagnostic 無しで読み込める。
- Lua で、`artifact` を持つ Session の値に `delegate{...}` と書いた定義は、Diagnostic 無しで読み込める。
- YAML で、`completion` に `require` と `delegate` 以外のキーを書くと、`WFS002` の Error になる。
- Lua で、Session の値に、存在しないメソッドを呼ぶと、`WFS010` の Error になる。
- Lua で、`r.session` の引数に `completion = { delegate = ... }` と書くと、`WFS002` の Error になる。
- Lua で、Artifact の Contract に boolean の field `delegate` を持つ Session の値の `delegate` を、辺の条件に書くと、`WFS010` の Error になる。
- Lua で、同じ Contract の boolean の field `child` を辺の条件に書いた定義は、Diagnostic 無しで読み込める。

## 表示

- 設定の workflow 定義の詳細の画面は、delegate を書いた Node に `delegate` の行を出す（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift` 225 行）。
- workflow 定義の詳細を返す API の応答は、Node の `completion` の中に `delegate` を持つ（`proto/client.proto` 761 行、772 行）。
- Lua の補完ファイルは、Session の値の `delegate` と `child`、`delegate{...}` の引数の型 `ReleashDelegateOptions` を持つ。0.5.13 が作った `~/Library/Application Support/releash/workflows/.releash/releash.lua` の 7 行、8 行、52 行で確認した。

## 例

- `workflows/examples/full-cycle-development.yml` の `implement_task` は、delegate で `verify_task` を呼ぶ（579 行から 614 行）。`implement_task` は、`items` のある Fanout `implement_all` の child である。条件は `child.complete`、child を実行する回数の上限は 3 である。
- 同じ例の `fix_all` は、`items` のある Fanout の child に Sequence `fix_and_verify` を置き、その中に実装担当と検証担当を並べている（1082 行から 1136 行）。
- `workflows/` の直下の builtin の 8 本は、delegate を使っていない。
- この例と、例が参照する facet の 46 個を 1 行の本文で置いたディレクトリを、CLI で診断すると、`0 error, 0 info` になる。
- この例を `workflows/facets` と一緒に置いて CLI で診断すると、Error が 36 件出る。30 件は `FAC002`（参照した facet が無い）、6 件は `WFR003`（facet の本文の参照）である。delegate に関する Diagnostic は無い。

## 文書

delegate を説明している文書は、次の 6 つである。

- `docs/glossary/WORKFLOW.md`
- `docs/glossary/DOMAIN.md`
- `docs/guide/workflow/concepts.md`
- `docs/guide/workflow/common.md`
- `docs/guide/workflow/yaml.md`
- `docs/guide/workflow/lua.md`

`docs/guide/workflow/common.md` の Diagnostic の code の表は、`WFT001`、`WFT006`、`WFC006`、`WFC011` の説明に、delegate の誤りを持つ（163 行、168 行、179 行、182 行）。

`docs/glossary/WORKFLOW.md` の「Session の delegate」の節は、利用者が Terminal を開いたときに会話の記録か作業場所が無い場合の規則も持つ（331 行から 334 行）。
この規則は、delegate を書かない Session にも当てはまり、同じ文書の 176 行が参照している。

## 再現手順

1. 次の YAML を `with-delegate.yml` として置き、同じディレクトリの `facets/policies/do-work.md` に 1 行の本文を置く。

   ```yaml
   name: with-delegate
   description: test
   schemas:
     result:
       type: object
       properties:
         done:
           type: boolean
       required:
       - done
     verdict:
       type: object
       properties:
         complete:
           type: boolean
       required:
       - complete
   nodes:
     main:
       sequence:
         children:
         - work
     work:
       session:
         provider: codex
         facets:
           policy: do-work
       artifact: result
       completion:
         delegate:
           child: check
           when: child.complete
           max_iterations: 3
     check:
       session:
         provider: codex
         facets:
           policy: do-work
       artifact: verdict
   ```

2. `releash workflow diagnostics --dir <ディレクトリ>` を実行する。

   ```
   0 error, 0 info
   ```

3. `completion` の中身を `require: approval` と `nosuch:` の 2 つのキーに変えて、同じコマンドを実行する。

   ```
   error WFS002 29:5 [workflow=with-unknown, node=work, field=completion]: completion map contains an unsupported key

   1 error, 0 info
   ```

4. 同じ 2 つの Session を Lua で書き、`work.delegate{ child = check, when = work.child.complete, max_iterations = 3 }` を足して、同じコマンドを実行する。

   ```
   0 error, 0 info
   ```

5. 手順 4 の `work.delegate{...}` を `work.nosuch{...}` に変えて、同じコマンドを実行する。

   ```
   error WFS010 lua-call.lua:15:1 [workflow=lua-call]: runtime error: [string "lua-call.lua"]:15: attempt to call a HostUserData<WorkflowLuaHost> value (field 'nosuch')
   stack traceback:
   	[C]: in field 'nosuch'
   	[string "lua-call.lua"]:15: in main chunk

   1 error, 0 info
   ```

6. 手順 4 の `work.delegate{...}` を消し、`r.session` の引数に `completion = { delegate = { ... } }` を足して、同じコマンドを実行する。

   ```
   error WFS002 lua-completion.lua:19:1 [workflow=lua-completion, field=completion]: completion map only accepts the key 'require'

   1 error, 0 info
   ```

7. 次の Lua を `lua-field.lua` として置き、同じディレクトリの `facets/policies/do-work.md` に 1 行の本文を置いて、同じコマンドを実行する。

   ```lua
   local r = require('releash')
   local f = require('facets')
   local result = r.schema.object{
     name = 'result',
     properties = { delegate = r.schema.boolean(), child = r.schema.boolean() },
     required = { 'delegate', 'child' },
   }
   local work = r.session{
     name = 'work',
     provider = r.provider.codex,
     facets = { policy = f.policy["do-work"] },
     artifact = result,
   }
   local yes = r.session{
     name = 'yes',
     provider = r.provider.codex,
     facets = { policy = f.policy["do-work"] },
   }
   local no = r.session{
     name = 'no',
     provider = r.provider.codex,
     facets = { policy = f.policy["do-work"] },
   }
   local main = r.sequence{ children = {
     r.child{ node = work, rules = { r.when{ on = work.delegate, on_true = yes, next = no } } },
     r.child{ node = yes, rules = {} },
     r.child{ node = no, rules = {} },
   } }
   return r.workflow{ name = 'lua-field', description = 'test', main = main }
   ```

   ```
   error WFS010 lua-field.lua:25:1 [workflow=lua-field]: runtime error: unsupported Lua value type 'function'
   stack traceback:
   	[C]: in field 'when'
   	[string "lua-field.lua"]:25: in main chunk

   1 error, 0 info
   ```

8. 手順 7 の `on = work.delegate` を `on = work.child` に変えて、同じコマンドを実行する。

   ```
   0 error, 0 info
   ```

## 確認していないこと

- delegate を使う workflow を起動し、child の実行と結果の返却を見ること。
- 事実 `delegate_result_injected` を含む実行木が、今の版でどう出るかを見ること。
- 今の版が知らない種類の事実を含む実行木が、読み込めない実行の行として出ることを見ること。

# Scope / Non-goals

## Scope

- YAML の `completion` の `delegate` と、Lua の Session の値の `delegate{...}` の廃止。
- workflow 定義の詳細の画面と API からの、delegate の項目の削除。
- Lua の補完ファイルからの、delegate の項目の削除。
- `workflows/examples/full-cycle-development.yml` の書き換え。
- `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` からの、delegate の説明の削除。
- リポジトリからの、workflow の delegate を指す記述の削除。

## Non-goals

- 利用者が自分で置いた workflow 定義の書き換え。利用者が行う。
- delegate を使って記録された過去の実行を、今の版で読めるようにすること。マイルストーン #91 の方針 20 による。
- delegate を使って始めた過去の実行のうち、事実 `delegate_result_injected` を含まないものの表示を定めること。
- `docs/specs/` にある過去の spec の書き換え。過去の spec は、その時点の記録として残す。
- `workflows/examples/full-cycle-development.yml` が参照する facet がリポジトリに無いことの解消。

# Requirements

- R-001: YAML で、Node の `completion` に `delegate` を書いた定義は、`completion` に未知のキーを書いた定義と同じ Error の Diagnostic（`WFS002`）になる。Session に書いたときも、Session 以外の Node に書いたときも同じである。
- R-002: Lua で、Session の値に `delegate{...}` と書いた定義は、Session の値に存在しないメソッドを呼んだ定義と同じ Error の Diagnostic（`WFS010`）になる。`r.session` の引数に `completion = { delegate = ... }` と書いた定義は、今と同じく、Error の Diagnostic（`WFS002`）になる。
- R-003: Lua で、Session の値の `delegate` と `child` は、ほかの名前と同じく、その Session の Artifact の field の参照になる。
- R-004: 設定の workflow 定義の詳細の画面と、workflow 定義の詳細を返す API の応答は、delegate の項目を持たない。
- R-005: Lua の補完ファイルは、delegate の項目を持たない。Session の値の `delegate` と `child`、`delegate{...}` の引数の型が対象である。
- R-006: `workflows/examples/full-cycle-development.yml` は、delegate を使わない。タスクごとの実装と検証は、今と同じく、`items` のある Fanout の下で、タスクごとに並んで動く。それぞれのタスクの中で、実装担当と検証担当は Sequence の辺で往復し、往復の回数は `loop_guard` で限る。実装担当は `lifetime: singleton` を持ち、検証の結果を、前のやり取りを保った同じ会話で受け取る。
- R-007: 書き換えた `workflows/examples/full-cycle-development.yml` は、定義の検査で Diagnostic が 0 件である。
- R-008: `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` の 4 つの文書は、delegate を説明しない。Diagnostic の code の表は、delegate の誤りの説明を持たない。
- R-009: `docs/glossary/WORKFLOW.md` は、利用者が Terminal を開いたときに会話の記録か作業場所が無い場合の規則を、今と同じ内容で持つ。
- R-010: リポジトリに、workflow の delegate を指す記述は残らない。`docs/specs/` にある過去の spec は、対象ではない。workflow の delegate と関係の無い、同じ綴りの語も、対象ではない。
- R-011: 事実 `delegate_result_injected` を含む過去の実行木は、読み込めない実行の行として出る。Node の表の行が出す理由は、今の版が知らない種類の事実があることと、事実の種類の名前 `delegate_result_injected` である。

# Assumptions

なし

# Invariants

- `lifetime: singleton` の Session が再び呼ばれたときに、今回の入力が届くこと。プロセスが居るときも、居ないときも届く。範囲は、#1916 の R-008 と #2181 の R-003 が定める結果である。理由は、#1917 が、delegate 以外も使う処理を残すと定めているためである。
- サーバが、`singleton` の Session に届けていない入力を、次に起動したときに届けること。範囲は、#1916 の R-020 が定める結果である。理由は、上と同じである。

# Risks

なし
