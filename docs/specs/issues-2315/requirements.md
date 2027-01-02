# Context

- 入力文書は [#2315「Node の宣言と置き場所を分け、承認と隔離を置き場所に書く」](https://github.com/siro33950/releash/issues/2315) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2315` から、入力文書を #2315 と判断した。
- #2315 は、マイルストーン「08. Workflow 定義構文を原則に沿って組み直す」の 3 件目で、1 つの PR で行う。1 件目の [#2309](https://github.com/siro33950/releash/issues/2309) と 2 件目の [#2292](https://github.com/siro33950/releash/issues/2292) は main に入っている。
- 構文と実装を決める原則は、#2315 の「対応案」の冒頭にある。この文書の要求は、その原則を前提にする。
- `lifetime` の値と、値ごとの会話を引き継ぐ範囲は、#2292 が決めた。この文書は、その決定を、同じ Session を複数の親に置いた定義に当てる。
- workflow 定義構文の正本は `docs/glossary/WORKFLOW.md` で、利用者向けの説明は `docs/guide/workflow/` にある。正本の例は `workflows/examples/full-cycle-development.yml` である。
- この文書の「builtin の定義」は、`workflows/*.yml` と `workflows/lua/*.lua` を指す。
- この文書の「定義を書く人」は、workflow 定義を YAML か Lua で書く開発者を指す。
- この文書の「Node の宣言」は、YAML の `nodes` の直下に Node 名をキーにして書く 1 項目と、Lua の `r.command`、`r.session`、`r.fanout`、`r.sequence` の引数を指す。
- この文書の「要素」は、Sequence か Fanout の `children` の要素を指す。Lua では `r.child` の引数である。
- この文書の「置き場所」は、ある Node の名前を書いた要素を指す。「親」は、その要素を `children` に持つ Sequence か Fanout を指す。
- この文書の「呼び出し」は、進行が、ある置き場所の Node を 1 回始めることを指す。
- この文書の「届く」は、`main` から `children` を辿って、その Node に行き着くことを指す。Node が Fanout の子の「下にある」は、その子から `children` を辿って、その Node に行き着くことを指す。
- この文書の「行き先」は、`next`、`pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted` に書く名前を指す。
- Node、Session、Command、Sequence、Fanout、Artifact、Contract、Diagnostic、実行木、隔離 worktree などの語は、`docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` の定義に従う。

# Outcome

対象者は、workflow 定義を YAML か Lua で書く開発者である。

今は、次の問題がある。

- 1 つの Node は、1 つの Sequence か Fanout の `children` にしか書けない。同じ部品を何か所かで使うには、Node を宣言し直す。Lua では、関数で Node を作り直す。
- `approval` と `isolated` を Node の宣言に書くので、承認を待つかと隔離するかを、置き場所ごとに決められない。
- 行き先には、同じ Sequence の子のほかに、どの Sequence と Fanout の子でもない Node を書ける。この Node は、要素を持たないので配線を書けず、完了すると Sequence を終えるという、子と違う扱いを受ける。
- `main` から届かない Node の宣言は、誤りになる。

変更後は、次の状態になる。

- 定義を書く人は、Node を `nodes` に 1 回宣言し、その名前を、複数の Sequence と Fanout の `children` に書く。
- 同じ Node の Artifact は、親ごとに別になる。
- 行き先に書けるのは、同じ `children` に名前がある Node と `exit` だけになる。
- 定義を書く人は、`approval` と `isolated` を、置き場所ごとに、要素の field として書く。
- `main` から届かない Node の宣言は、誤りにならず、実行されないだけになる。
- builtin の定義、正本の例、`docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` は、変更後の書き方だけで書かれている。

# Current Behavior

2027-01-02 に、`feat/issues/2315` の ace291e71 のコードと文書を読んで確かめた。テスト、ビルド、`releash workflow diagnostics` は実行していない。

## Node を置ける場所

- 同じ Node を 2 つの Sequence か Fanout の `children` に書いた定義は、`shared child '<名前>'` の誤り（`WFR001`）になる。同じ `children` に 2 回書いた定義は、`duplicate child '<名前>'` の誤り（`WFN003`）になる（`server/src/domain/workflow/services/validation.rs:440-454`、`docs/glossary/WORKFLOW.md:178`）。
- `main` を子に書いた定義は、`unresolved reference 'main'` の誤り（`WFR001`）になる（`validation.rs:455-458`）。
- 子に自分自身を書いた定義は、`child '<名前>' contains itself` の誤り（`WFR001`）になる（`validation.rs:432-439`）。
- `children` を 2 段以上辿って自分に戻る循環を、直接見る検査は無い。`validate_all`（`validation.rs:156-313`）を読んで確かめた。そういう循環の中の Node は、2 つの親を持つか、`main` から届かないので、上の `shared child` の誤りか、次の届かない Node の誤りになる。
- `main` から `children` と行き先を辿って届かない Node は、`node '<名前>' unreachable from main` の誤り（`WFR001`）になる（`validation.rs:288-310`、`WORKFLOW.md:404`）。

## 行き先

- 行き先には、同じ Sequence の子の Node、どの Sequence と Fanout の子でもない Node、`exit` を書ける。`nodes` に無い名前と、別の Sequence か Fanout の子の Node は、`WFR001` になる（`validation.rs:734-740`、`WORKFLOW.md:392`）。
- 進行は、Sequence の子が完了すると、その子の `next` で行き先を決める。決めた行き先がその Sequence の子で、その子の `loop_guard` が上限に達していれば、その子の代わりに `on_exhausted` を行き先にする（`server/src/domain/workflow/entities/workflow_execution/scope.rs:146-162`、`server/src/domain/workflow/value_objects/resolved_definition.rs:1000-1026`、`WORKFLOW.md:401`）。
- 進行は、こうして決めた行き先の Node を、その Sequence の実行の下で始める。始めるときに、その Node がその Sequence の子かどうかは見ない（`server/src/domain/workflow/entities/workflow_execution/mod.rs:1973-1995`）。そのため、どの Sequence と Fanout の子でもない Node を行き先にすると、その Node は、その Sequence の中で動く。
- Sequence の子でない Node が完了すると、進行は、その Sequence を終える（`resolved_definition.rs:994-1008`、`mod.rs:1996-1998`）。
- どの Sequence と Fanout の子でもない行き先の Node が `input` を宣言すると、配線の無い input の誤り（`WFR002`）になる（`validation.rs:291-300`、`WORKFLOW.md:393`）。
- 行き先が、その Sequence 自身か、その Sequence を含む Sequence のときも、進行は、行き先の Sequence を、今の Sequence の実行の下で始める。上と同じ処理を通るからである（`mod.rs:1973-1995`）。行き先の Sequence は、今の Sequence の中で、もう一度始まる（`WORKFLOW.md:394`）。
- builtin の YAML 5 ファイルと正本の例を Ruby の `YAML.load_file` で読み、行き先と `children` を集計した。同じ `children` に名前が無い Node を指す行き先は 0 件で、`main` のほかに、どの Sequence と Fanout の子でもない Node は 0 件だった。

## 承認と隔離

- `approval` と `isolated` は、Node の宣言に、kind block の外の field として書く。全 4 種の Node に書け、省略は `false` と同じである（`WORKFLOW.md:103-110`、`WORKFLOW.md:349-358`、`WORKFLOW.md:447-458`、`server/src/adaptor/gateway/workflow/schema.rs:673`、`server/src/domain/workflow/value_objects/definition.rs:862-864`）。
- Sequence の子の要素に書ける field は `inputs`、`next`、`loop_guard`、`lifetime` で、Fanout の子の要素に書ける field は `inputs`、`each` である。ほかの field は、未知の field の誤りになる（`schema.rs:713-734`）。
- Lua は、`approval` と `isolated` を、Node を作る builder の引数に書く。`r.child` の引数には無い（`server/src/adaptor/gateway/workflow/lua/options.rs:47-110`）。LuaLS の補完用の型定義は、この引数の表から作る（`server/src/adaptor/gateway/workflow/lua/stubs.rs:37`、`stubs.rs:104`）。
- 隔離した Node の Artifact は、予約キー `worktree`（`branch` と `path`）を持つ。サーバは、Node が出した Artifact に `worktree` を足し、Artifact を出さない Node では、`worktree` だけを持つ object を作る（`server/src/domain/workflow/value_objects/worktree_origin.rs:16-31`）。そのため、`artifact` を宣言しない Session は、`isolated: true` のときだけ Artifact を持つ（`WORKFLOW.md:145`、`WORKFLOW.md:456`）。
- 参照の検査は、Node の宣言の `isolated` が `true` のときだけ、その Node の Artifact の `worktree` を解決する（`server/src/domain/workflow/services/reference.rs:78-85`、`reference.rs:171-200`）。
- サーバは、呼び出しが新しい worktree で動くかと、承認を待つかを、Node の定義が持つ値から決める（`server/src/domain/workflow/entities/workflow_execution/mod.rs:1773`、`mod.rs:1286-1289`）。
- 設定画面の Workflows の定義の詳細は、Node の行を開くと、`approval` か `isolated` が `true` のときに、その行を出す。子は「子Node」として名前だけを出す（`clients/macos/Sources/Settings/WorkflowsSettingsView.swift:258-272`）。定義の詳細を返す API は、Node の定義に `approval` と `isolated` を持ち、子の要素には名前だけを持つ（`proto/releash/client/v1/client.proto:810-825`、`client.proto:878-880`）。
- CLI に、定義の中身を出すコマンドは無い（`clients/cli/src/workflow.rs:4-34`）。

## 動かす子が 0 件の Fanout

- 動かす子が 0 件の Fanout が、Session も Command も始まらないまま 1,000 回続けて完了した後に、もう 1 つ完了しようとすると、進行は失敗する。`approval: true` の Fanout は数えない（`mod.rs:646`、`mod.rs:1282-1299`、`WORKFLOW.md:402`）。

## 会話を引き継ぐ相手

- サーバは、Session の呼び出しを始めるときに、同じ定義の前の呼び出しを新しい順に見て、会話を引き継ぐ相手を決める。`scoped` は同じ親の同じ実行の中の呼び出しだけを、`singleton` は親を問わずに見る。相手の呼び出しの `lifetime` は見ない（`mod.rs:1823-1855`）。
- 1 つの Node を子に持つ Sequence は 1 つだけなので、1 つの Session の `lifetime` は 1 つに決まる（`server/src/domain/workflow/value_objects/resolved_definition.rs:295-317`）。
- `singleton` の検査は、`singleton` の要素を持つ Sequence ごとに、その Sequence が、`each` を書いた子の下にあるか、同じ Fanout の異なる 2 つの子の下にあるかを見る。別々の Sequence にある 2 つの要素の組は見ない（`validation.rs:582-634`）。

## 名前で引く Artifact

- `releash workflow output get <実行の ID> --node <Node 名>` は、その名前を持つ定義の呼び出しが出した Artifact のうち、提出が最も新しいものを返す（`clients/cli/src/output.rs:31-37`、`server/src/domain/workflow/services/artifact_query.rs:63-94`、`artifact_query.rs:212-224`）。

## Lua の変換

- `docs/guide/workflow/lua.md:105` と `lua.md:498-500` は、同じ Node の値を 1 つの `r.child` にしか置けないと書き、同じ部品を何か所かで使うときは、Node を作って返す関数を書くよう案内している。
- Lua の変換は、Node の値ごとに宣言の名前を 1 つ付ける（`server/src/adaptor/gateway/workflow/lua/document.rs:261-284`）。そのため、同じ Node の値を 2 つの親の `r.child` に書くと、宣言は 1 つになり、2 つの `children` がその名前を持つ。この定義は、YAML の検査で `shared child` の誤りになる。#2315 は、手元の診断で `WFR001` になることを確かめたと書いている。この担当は、診断を実行していない。
- Lua の変換は、参照の経路（`<親>.<子>.<field>`）の子の名前を、宣言の名前に直す。直すための表には、子を最初に置いた親の下にしか、子が登録されない（`document.rs:234-245`、`document.rs:472-503`）。2 番目以降の親を経由する参照には、Lua の `name` がそのまま出る。
- Lua の変換は、`main` から辿った Node だけを宣言に出す（`document.rs:136-147`）。

## builtin の定義と文書

- builtin の YAML は、Node の宣言に `approval: true` を 11 か所書いている（`workflows/simple.yml` に 2、`bugfix.yml` に 3、`development.yml` に 3、`review-fix.yml` に 3）。11 個の Node は、どれも `main` の子である。`isolated` は書いていない。`main` の宣言に `approval` と `isolated` を書いた定義は無い。Ruby の集計で確かめた。
- builtin の Lua は、Node を作る builder の引数に `approval` を書いている（`workflows/lua/checks.lua:23`、`checks.lua:26`、`bugfix.lua:17`、`development.lua:64`、`review-fix.lua:13`）。
- 正本の例は、Node の宣言に `approval: true` を 2 か所、`isolated: true` を 2 か所書いている（`workflows/examples/full-cycle-development.yml:454`、`:1151`、`:555`、`:1095`）。`approval: true` の Node は Sequence の子で、`isolated: true` の Node は Fanout の子である。
- 変更前の置き場所、行き先、承認と隔離を説明している文書は、`docs/glossary/WORKFLOW.md:103-110`、`:145`、`:178`、`:290`、`:324`、`:347-358`、`:392-394`、`:402-404`、`:447-458`、`:475`、`:494-497`、`:507`、`:552`、`docs/glossary/DOMAIN.md:17`、`:23`、`:32`、`:183-185`、`docs/guide/workflow/concepts.md:124`、`docs/guide/workflow/common.md:247`、`:256-257`、`docs/guide/workflow/yaml.md:103-104`、`:349`、`:404-408`、`:410-479`、`docs/guide/workflow/lua.md:105`、`:112-115`、`:128`、`:233-234`、`:262-263`、`:296-297`、`:341-342`、`:410-465`、`:498-500` である。`grep` で `approval`、`isolated`、「どの Sequence」、「到達」を検索して確かめた。

# Scope / Non-goals

## Scope

- YAML と Lua の workflow 定義構文のうち、Node の名前を書ける `children` の数、行き先に書ける名前、`approval` と `isolated` を書く場所。
- これらに関わる定義の検査と Diagnostic。含む関係の循環、`main` から届かない宣言、`singleton` の要素の検査を含む。
- 同じ Node を複数の親に置いた定義の実行。Artifact、承認、隔離、会話の引き継ぎを含む。
- 設定画面の Workflows の定義の詳細と、定義の詳細を返す API の、`approval` と `isolated`。
- Lua の変換と、LuaLS の補完用の型定義。
- builtin の定義と正本の例。
- `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/`。

## Non-goals

- Node 名の予約語を見直すこと。[#2316](https://github.com/siro33950/releash/issues/2316) が扱う。
- 動かす子が 0 件の Fanout の上限を無くすこと。#2315 が、`loop_guard` の無いループを止めるために残すと決めた。
- `main` に承認と隔離を書く手段を設けること。#2315 が、`main` は要素を持たないので書けないと決めた。
- 変更前の書き方の定義と、変更前に始めた実行木が保存した定義を、変更後の形に読み替えること。#2315 が、移行のための分岐や変換を足さないと決めた。
- 1 つの定義が始める呼び出しの数に上限を設けること。同じ Fanout を複数の Fanout の子に置くと、呼び出しの数は宣言の数を超える。変更前も、`each` を書いた子が動く回数に上限は無い。#2315 は、定義の誤りを型、参照の解決、名前の規則で検出すると決め、呼び出しの数の検査を挙げていない。

# Requirements

## Node の置き場所

- R-001: 定義を書く人は、`nodes` に 1 回宣言した Node の名前を、複数の Sequence と Fanout の `children` に書ける。置き場所が複数あることは、Diagnostic にならない。
- R-002: 複数の親に置いた Node は、進行がそれぞれの置き場所に進むたびに、その置き場所の要素に書いた field（`inputs`、`next`、`loop_guard`、`each`、`lifetime`、`approval`、`isolated`）に従って動く。
- R-003: 同じ Node を 2 つの親に置くと、その Node の Artifact は親ごとに別になる。Sequence と Fanout の Artifact は、今と同じく子の名前をキーにして、自分の実行の中でその子が出した Artifact だけを持つ。参照 `<親>.<子>.<field>...` は、その親の下の呼び出しが出した Artifact を指す。
- R-004: 1 つの `children` に同じ名前を 2 回書いた定義は、今と同じく、名前の重複の Diagnostic（`WFN003`）になる。
- R-005: `releash workflow output get` に、複数の親に置いた Node の名前を渡すと、置き場所によらず、その名前の呼び出しが出した Artifact のうち、提出が最も新しいものを返す。`each` を書いた子の呼び出しと、その子の下にある Node の呼び出しは、今と同じく、item ごとの名前（`<Node の名前>#<item の位置>`）で引く。この呼び出しが出した Artifact は、Node の名前を渡した結果に入らない。

## 行き先

- R-006: 行き先に書けるのは、その要素と同じ `children` に名前がある Node と、`exit` である。
- R-007: 行き先に、同じ `children` に名前が無い Node の名前を書いた定義は、解決できない参照の Diagnostic（`WFR001`）になる。`nodes` に宣言があって、どの Sequence と Fanout の子でもない Node の名前、その Sequence 自身の名前、その Sequence を含む Sequence の名前が、これに当たる。

## 含む関係の循環

- R-008: `children` を辿って自分に戻る Node がある定義は、解決できない参照の Diagnostic（`WFR001`）になる。辿る段の数によらない。子に自分自身を書いた定義、`main` から届く Node の `children` に `main` を書いた定義、`main` から届かない Node だけで作る循環が、これに当たる。
- R-009: `main` を子に書くことだけを理由にした Diagnostic は無い。`main` から届かない Node の `children` に `main` を書き、循環にならない定義は、R-008 の誤りにならない。

## main から届かない宣言

- R-010: `main` から届かない Node を宣言した YAML の定義は、届かないことを理由にした Diagnostic を出さない。届かない Node は、実行されない。
- R-011: 届かない Node の宣言は、届く Node の宣言と同じ検査を受ける。型の誤り、名前の規則の誤り、解決できない参照は、届く Node の宣言に書いたときと同じ Diagnostic になる。`nodes` に無い子の名前、`prompts` のどの層にもファイルが無いパス、R-008 の循環が、解決できない参照に当たる。
- R-012: Lua の定義は、今と同じく、`main` から `r.child` を辿って行き着く Node だけを定義に含める。行き着かない Node の値は、定義に現れない。
- R-031: `main` から届かない Session の宣言が指定する provider を起動できないとき、利用者は、その定義を起動できない。失敗は、届く Session の宣言が同じ provider を指定したときと同じである。

## 承認と隔離

- R-013: 定義を書く人は、`approval` と `isolated` を、Sequence と Fanout の子の要素の field として書く。値は `true` か `false` で、省略は `false` と同じである。Lua は、`r.child` の引数に、YAML と同じ名前と値で書く。
- R-014: `approval: true` を書いた要素の呼び出しは、本来の完了条件を満たした後に、人の承認を待つ。同じ Node の、`approval: true` を書いていない要素の呼び出しは、本来の完了条件を満たした時点で完了する。Session、Command、Sequence、Fanout のどれを置いた要素でも、同じである。
- R-015: `isolated: true` を書いた要素の呼び出しは、その呼び出しのために作られた新しい worktree で動く。新しい worktree は、今と同じく、親の実行の worktree から分かれる。`isolated: true` を書いていない要素の呼び出しは、同じ Node でも、親の実行の worktree で動く。親が、`isolated: true` を書いた要素に置いた Sequence か Fanout なら、親の実行の worktree は、その親の呼び出しのために作られた worktree である。
- R-016: 予約キー `worktree` は、`isolated: true` を書いた要素の呼び出しの Artifact にだけ入る。参照 `<親>.<子>.worktree.branch` と `<親>.<子>.worktree.path` は、その親の、その子の要素に `isolated: true` を書いてあるときに解決でき、書いていないときは、解決できない参照の Diagnostic（`WFR001`）になる。`artifact` を宣言しない Session は、`isolated: true` を書いた要素の呼び出しでだけ、Artifact を持つ。
- R-017: Node の宣言に `approval` か `isolated` を書いた定義は、未知の field の Diagnostic（`WFS002`）になる。`main` の宣言に書いた定義と、Lua で Node を作る builder の引数に書いた定義も、同じである。
- R-018: 要素の `approval` か `isolated` に、boolean でない値を書いた定義は、今の Node の宣言のときと同じく、値の形が違う Diagnostic（`WFS004`）になる。

## 会話を引き継ぐ範囲

- R-019: 同じ Session を複数の Sequence に置いた定義では、呼び出しが会話を引き継ぐ範囲は、その呼び出しの要素の `lifetime` で決まる。`scoped` の呼び出しは、その要素を持つ Sequence の同じ実行の中の、前の呼び出しの会話を引き継ぐ。`singleton` の呼び出しは、置き場所によらず、同じ実行木の中で同じ Session を `singleton` で呼んだ、前の呼び出しの会話を引き継ぐ。`transient` か `scoped` の要素の呼び出しの会話は、`singleton` の呼び出しに引き継がれない。
- R-020: 同じ Session を `lifetime: singleton` で呼ぶ 2 つの要素が、同じ Fanout の異なる子の下にある定義は、解決できない参照の Diagnostic（`WFR001`）になる。2 つの要素が別々の Sequence にある定義を含む。
- R-021: `lifetime: singleton` の要素を持つ Sequence を複数の親に置いた定義では、置き場所のどれか 1 つが、`each` を書いた子の下にあるか、同じ Fanout の異なる 2 つの子の下にあれば、今と同じ解決できない参照の Diagnostic（`WFR001`）になる。判定は、今と同じく、定義の構造だけで決まる。

## 動かす子が 0 件の Fanout

- R-022: 動かす子が 0 件の Fanout が、Session も Command も始まらないまま 1,000 回続けて完了した後に、もう 1 つ完了しようとすると、今と同じく、進行は失敗する。`loop_guard` の無いループで、この完了が続く定義が当たる。この回数に数えないのは、`approval: true` を書いた要素に置いた Fanout の完了である。

## Diagnostic の扱い

- R-023: R-004、R-007、R-008、R-016 から R-018、R-020、R-021 の Diagnostic は、どれも Error で、Error のある定義は起動できない。YAML と Lua で同じ誤りは、同じ `code`、`stage`、`message` の Diagnostic になる。

## Lua

- R-024: Lua で、同じ Node の値を、複数の Sequence と Fanout の `r.child` に書いた定義は、同じ内容の YAML と同じ定義になる。宣言は 1 つで、それぞれの `children` が、その宣言の名前を持つ。
- R-025: Lua で、名前がぶつかって宣言の名前が付け直された Node を 2 つの親に書いても、どちらの親を経由する参照（`<親>.<子>.<field>...`）も、その Node の、その親の下の呼び出しが出した Artifact を指す。どちらの参照も、解決できない参照の Diagnostic にならない。
- R-026: LuaLS の補完用の型定義は、`r.child` の引数に `approval` と `isolated` を示し、Node を作る builder の引数には示さない。

## 設定画面と API

- R-027: 設定画面の Workflows の定義の詳細は、Sequence か Fanout の Node の行を開くと、子ごとに、その要素の `approval` と `isolated` が `true` であることを示す。`false` の値は、今と同じく示さない。Node の行は、`approval` と `isolated` を、その Node の値として出さない。
- R-028: 定義の詳細を返す API は、子の要素ごとに `approval` と `isolated` の値を返し、Node の定義には、この 2 つを返さない。

## 定義と文書

- R-029: builtin の定義と正本の例は、今 Node の宣言に書いている `approval: true` と `isolated: true` を、その Node を置いた要素に書く。builtin の定義と正本の例に、`releash workflow diagnostics` は Error を報告しない。
- R-030: `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` は、変更後の置き場所、行き先、含む関係の循環、届かない宣言、承認と隔離の書き方だけを説明する。Lua のガイドは、同じ Node の値を複数の `r.child` に書けることを説明する。

# Assumptions

- 利用者の層とリポジトリの層にある、変更前の書き方の定義は、利用者が書き換えるまで Error になり、起動できない。Node の宣言に `approval` か `isolated` を書いた定義と、同じ `children` に名前が無い Node を行き先にした定義が当たる。#2315 が、旧形式と互換の別名を受け付けず、移行のための分岐や変換を足さないと決めた。
- 変更前に workflow 定義から始めた WorkflowExecution が、変更後に読み込めることは求めない。サーバは、開始のときに、Node の定義ごとの `approval` と `isolated` を含む定義を保存する（`server/src/adaptor/gateway/workflow/fact_codec.rs:656-671`）。保存した定義を変更後の形に読み替える処理は足さない。#2309 と #2292 の Assumptions と同じ扱いである。

# Invariants

- `approval` と `isolated` の値と意味は、今と同じにする。範囲は、要素に書くすべての `approval` と `isolated` である。#2315 が決めた。
- 隔離した呼び出しの Artifact の予約キー `worktree` を残す。範囲は、`isolated: true` を書いたすべての要素の呼び出しである。#2315 が決めた。
- 動かす子が 0 件の Fanout の上限を残す。範囲は、R-022 の全部である。#2315 が、`loop_guard` の無いループを止めるために要ると決めた。
- `lifetime` の値と、値ごとの会話を引き継ぐ範囲を変えない。範囲は、`transient`、`scoped`、`singleton` の全部である。#2292 が決めた。`singleton` の要素を並列の枝に置けないことも、#2292 が決めた。
- 定義の誤りは、型、参照の解決、名前の規則の Diagnostic で報告し、構文ごとの専用の検査と Diagnostic を設けない。範囲は、R-023 に挙げた Diagnostic の全部である。#2315 が決めた。

# Risks

なし
