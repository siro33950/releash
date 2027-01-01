# Context

- 入力文書は [#2292「会話を引き継ぐ範囲を、Sequence の子の要素の lifetime で決める」](https://github.com/siro33950/releash/issues/2292) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2292` から、入力文書を #2292 と判断した。
- #2292 は、マイルストーン「08. Workflow 定義構文を原則に沿って組み直す」の 2 件目で、1 つの PR で行う。1 件目の [#2309](https://github.com/siro33950/releash/issues/2309) は main に入っている。
- 構文と実装を決める原則は、#2292 の「対応案」の冒頭にある。この文書の要求は、その原則を前提にする。
- workflow 定義構文の正本は `docs/glossary/WORKFLOW.md` で、利用者向けの説明は `docs/guide/workflow/` にある。正本の例は `workflows/examples/full-cycle-development.yml` である。
- この文書の「builtin の定義」は、`workflows/*.yml` と `workflows/lua/*.lua` を指す。
- この文書の「定義を書く人」は、workflow 定義を YAML か Lua で書く開発者を指す。
- この文書の「provider」は、Session が起動する Claude と Codex の CLI を指す。
- この文書の「要素」は、Sequence か Fanout の `children` の要素を指す。「Session の宣言」は、YAML の `session:` の中と、Lua の `r.session` の引数を指す。
- この文書の「呼び出し」は、進行が Session の Node を 1 回始めることを指す。「作業場所」は、その呼び出しの Session のプロセスが動く worktree を指す。
- この文書の「経路」は、`main` から `children` と行き先を辿って、ある要素に届く道筋を指す。
- Node、Session、Command、Sequence、Fanout、Artifact、Diagnostic、行き先、実行木、隔離 worktree などの語は、`docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` の定義に従う。

# Outcome

対象者は、workflow 定義を YAML か Lua で書く開発者である。

今は、次の問題がある。

- 会話を引き継ぐかどうかを Session の宣言に書くので、引き継ぐ範囲を、Session を呼ぶ場所ごとに決められない。
- `singleton` の Session は、親の Sequence を実行し直しても、実行木の最初の会話を引き継ぐ。会話を Sequence の 1 回の実行の中に限るには、`transient` にして会話を毎回捨てるしかない。
- 会話を引き継ぐ呼び出しは、前の呼び出しの作業場所で動く。`isolated: true` の Sequence を実行し直しても、その中の `singleton` の Session は、前の実行の worktree で動く。
- `each` を書いた子の下の `singleton` は、書いた語と違って、要素ごと、Fanout の実行ごとに会話を分ける。

変更後は、次の状態になる。

- 定義を書く人は、会話を引き継ぐ範囲を、Sequence の子の要素ごとに `lifetime` で決める。範囲は、呼び出しごと（`transient`）、その Sequence の 1 回の実行（`scoped`）、実行木全体（`singleton`）の 3 つである。
- 会話を引き継ぐ呼び出しは、会話を引き継がない呼び出しと同じ決め方の作業場所で動く。
- `singleton` と書いて実行木全体で 1 つの会話にならない定義は、Error の Diagnostic になる。
- builtin の定義、正本の例、`docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` は、変更後の書き方だけで書かれている。

# Current Behavior

2026-12-31 に、`feat/issues/2292` の 51595c2d5 のコードと文書を読んで確かめた。テストとビルドは実行していない。provider の CLI は起動していない。

## lifetime を書く場所と値

- `lifetime` は Session の宣言に書く。値は `transient` と `singleton` で、省略は `transient` と同じである（`server/src/domain/workflow/value_objects/definition.rs:464-531`、`server/src/adaptor/gateway/workflow/schema.rs:453-486`）。Lua は `r.session` の引数に、同じ文字列で書く（`server/src/adaptor/gateway/workflow/lua/options.rs:59-73`）。
- 候補に無い値は、`invalid session lifetime '<値>'; expected one of: transient, singleton` の誤りになる（`definition.rs:490-520`）。`server/src/adaptor/gateway/workflow/diagnostics_test.rs:330-345` は、この誤りが YAML と Lua の両方で `WFS004` になることを期待している。
- Sequence の子の要素に書ける field は `inputs`、`next`、`loop_guard` で、Fanout の子の要素に書ける field は `inputs`、`each` である。ほかの field は未知の field の誤りになる（`schema.rs:751-770`）。Lua の `r.child` の項目にも `lifetime` は無い（`lua/options.rs:101-110`）。
- 同じ Node を 2 つの Sequence か Fanout の子に置いた定義は、`shared child` の誤り（`WFR001`）になる（`server/src/domain/workflow/services/validation.rs:438-451`）。そのため、同じ Session を呼ぶ要素は、1 つの定義に 1 つしか書けない。
- どの Sequence と Fanout の子でもない Node は、複数の Sequence から行き先にできる（`validation.rs:108-110`、`validation.rs:537-559`、`docs/glossary/WORKFLOW.md:384`）。この Node が Sequence なら、その中の要素には、`main` から複数の経路で届く。

## 会話を引き継ぐ相手

- サーバは、Session の Node を始めるときに、会話を引き継ぐ相手を決める。Session の宣言が `singleton` なら、同じ定義の ID を持つ前の NodeExecution を新しい順に見て、Session を接続している最初のものを相手にする。親の Sequence の実行も、要素の置き場所も見ない（`server/src/domain/workflow/entities/workflow_execution/mod.rs:1744-1821`）。
- Sequence の子の開始も、Fanout の子の開始も、同じ決め方を通る（`mod.rs:1194-1202`、`mod.rs:1507-1515`）。Fanout の子に置いた `singleton` の Session も、`each` を書かなければ、Fanout を実行し直したときに前の会話を引き継ぐ。
- `each` を書いた子と、その下にある Node は、Fanout の実行ごと、要素ごとに、新しい定義の ID を持つ（`server/src/domain/workflow/value_objects/resolved_definition.rs:494-562`）。そのため、`each` を書いた子の下の `singleton` の Session は、要素ごと、Fanout の実行ごとに会話が分かれる。`docs/glossary/DOMAIN.md:123` も同じ内容を書いている。
- 利用者の再実行などで前の会話を捨てた NodeExecution があると、後の呼び出しは、それより前の会話を引き継がない（`mod.rs:1752-1754`、`mod.rs:1792-1794`）。

## 会話を引き継ぐ呼び出しの振る舞い

- サーバは、完了した Session の NodeExecution が接続している AgentSession のプロセスを止める。`lifetime` は見ないので、`singleton` の Session のプロセスも Node の完了時に止まる（`server/src/domain/workflow/entities/workflow_execution/mod.rs:1049-1090`）。
- 会話を引き継ぐ呼び出しが始まったときに、相手のプロセスが居らず、再開できる会話と作業場所が在れば、サーバは相手の Session を続けて使い、同じ会話でプロセスを起こす（`server/src/domain/workflow/entities/workflow_execution/progress.rs:834-875`）。
- 前の呼び出しのプロセスが居ないと確かめられないとき、サーバは、そのプロセスに今回の呼び出しの指示を届ける（`server/src/domain/workflow/entities/workflow_execution/progress.rs:798-832`）。プロセスが居るのは、前の呼び出しの完了の後に、利用者が Terminal を開いてプロセスを起こした場合である（`server/src/domain/workflow/value_objects/node_fact.rs:193-197`）。
- 会話を引き継いだ呼び出しの指示は、input の値と提出の手順だけで、`prompts` の `user` のファイルの本文を含まない（`server/src/domain/workflow/services/prompt_composition.rs:144-156`）。
- 会話の Terminal、Session が出す色、利用者が Session に付けた名前を持つのは、その会話を最後に使った呼び出しの行である（`docs/glossary/DOMAIN.md:125`）。サーバは、Session を最後に接続した NodeExecution を、その Session をいま使っている NodeExecution として持つ。会話を引き継いだ呼び出しがその NodeExecution になり、相手は、引き継がれた NodeExecution になる（`server/src/domain/workflow/entities/workflow_execution/session_connections.rs:152-182`）。

## 作業場所

- 会話を引き継ぐ呼び出しは、相手の作業場所を引き継ぎ、新しい worktree を作らない。`isolated: true` の Session は相手の隔離 worktree を、そうでない Session は相手の祖先が持っていた worktree を使う（`mod.rs:1797-1807`、`node_fact.rs:179-187`、`node_fact.rs:227-238`）。
- そのため、`isolated: true` の Sequence を実行し直しても、その中の `singleton` の Session は、前の実行のために作られた worktree で動く。`docs/glossary/WORKFLOW.md:443-444` と `docs/glossary/DOMAIN.md:173-174` も同じ内容を書いている。
- Session の起動と会話の再開は、どちらも、この決め方で決めた作業場所を使う（`server/src/domain/workflow/entities/workflow_execution/worktree.rs:22-35`）。
- 会話を再開する起動の引数は、Claude では `--resume <ID>`、Codex では `resume <ID>` である。作業場所を指定する引数は無い（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:213-274`）。
- 引き継いだ作業場所が失われていると、サーバはプロセスを起こさず、その呼び出しは進まない（`progress.rs:834-864`、`docs/glossary/DOMAIN.md:133`）。

## builtin の定義と文書

- builtin の YAML は、Session の宣言に `lifetime: singleton` を 10 か所書いている（`workflows/bugfix.yml` に 3、`development.yml` に 4、`review-fix.yml` に 2、`simple.yml` に 1）。builtin の Lua も、同じ 10 か所に書いている（`workflows/lua/` の `bugfix.lua` に 3、`development.lua` に 4、`review-fix.lua` に 2、`simple.lua` に 1）。`workflows/` を `grep` で `lifetime` を検索した。
- builtin の YAML 5 ファイルと正本の例を Ruby の `YAML.load_file` で読み、`lifetime` を書いた Session を子に持つ Node を `main` まで辿った。builtin の 10 個の Session は、どれも `main` の子である。builtin の定義と正本の例に、`main` を行き先にした辺は無い。builtin の YAML と正本の例を `grep` で、値が `main` の行を検索し、一致は 0 件だった。builtin の Lua を `grep` で `main` を検索し、一致は、`main` を作る行と `r.workflow` に渡す行だけだった。
- 正本の例は、`implement_task` の 1 か所に `lifetime: singleton` を書いている（`workflows/examples/full-cycle-development.yml:558`）。`implement_task` は、`isolated: true` の Sequence `implement_and_verify` の子で、`implement_and_verify` は Fanout `implement_all` の、`each` を書いた子である（`full-cycle-development.yml:518-554`）。
- `docs/glossary/WORKFLOW.md:214`、`WORKFLOW.md:443-444`、`WORKFLOW.md:487`、`docs/glossary/DOMAIN.md:32`、`DOMAIN.md:123`、`DOMAIN.md:133`、`DOMAIN.md:173-174`、`docs/guide/workflow/yaml.md:112-150`、`docs/guide/workflow/lua.md:112`、`lua.md:155-170` が、Session の宣言に書く `lifetime` と、会話を引き継ぐ呼び出しの作業場所を説明している。

# Scope / Non-goals

## Scope

- YAML と Lua の workflow 定義構文のうち、`lifetime` を書く場所と値。
- `lifetime` に関わる定義の検査と Diagnostic。
- Session の呼び出しが会話を引き継ぐ相手の決め方と、会話を引き継ぐ呼び出しの作業場所。
- builtin の定義と正本の例。
- `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/`。

## Non-goals

- すぐ上の親でない、途中の祖先の Sequence の 1 回の実行を、会話を引き継ぐ範囲にすること。#2292 が、範囲はすぐ上の親の Sequence か実行木全体のどちらかと決めた。
- 並列の枝から、同じ会話を共有すること。#2292 が、記憶が積まれる順が実行ごとに変わるので書けないと決めた。
- `each` の要素ごとの会話を、Fanout の回をまたいで続けること。#2292 が、要素を回をまたいで同定する手段が無いので書けないと決めた。
- Node の宣言と置き場所を分けること。[#2315](https://github.com/siro33950/releash/issues/2315) が扱う。
- Node 名の予約語を見直すこと。[#2316](https://github.com/siro33950/releash/issues/2316) が扱う。

# Requirements

## lifetime を書く場所と値

- R-001: 定義を書く人は、`lifetime` を、Sequence の子の要素の field として書く。値は `transient`、`scoped`、`singleton` のどれかで、省略は `transient` と同じである。Lua は、`r.child` の `lifetime` に、YAML と同じ文字列で書く。

## 会話を引き継ぐ範囲

- R-002: `lifetime: transient` の要素と、`lifetime` を省いた要素の Session は、呼ばれるたびに新しい会話で始まる。
- R-003: `lifetime: scoped` の要素の Session は、その要素を持つ Sequence の同じ実行の中で呼び直されると、前の呼び出しの会話を引き継ぐ。
- R-004: `lifetime: scoped` の要素を持つ Sequence が実行し直されると、その実行の中の最初の呼び出しは、新しい会話で始まる。行き先によって、その Sequence が自分の中でもう一度始まったときも、同じである。
- R-005: `lifetime: singleton` の要素の Session は、同じ実行木の中で呼び直されると、親の Sequence が実行し直された後でも、前の呼び出しの会話を引き継ぐ。
- R-006: `lifetime` を書く要素を持たない Session は、呼ばれるたびに新しい会話で始まる。Fanout の子の Session と、どの Sequence と Fanout の子でもない行き先の Session が、これに当たる。

## 会話を引き継ぐ呼び出しの振る舞い

- R-007: サーバは、`scoped` と `singleton` の要素の Session のプロセスを、Node の完了時に止める。会話を引き継ぐ呼び出しが始まったときにプロセスが居なければ、引き継ぐ会話でプロセスを起こす。
- R-008: 会話を引き継いだ呼び出しには、今回の input の値と提出の手順が届く。`prompts` の `user` のファイルの本文は届かない。
- R-009: 会話の Terminal、Session が出す色、利用者が Session に付けた名前を持つのは、`scoped` でも `singleton` でも、その会話を最後に使った呼び出しの行である。

## 作業場所

- R-010: 会話を引き継ぐ呼び出しは、会話を引き継がない呼び出しと同じ決め方の作業場所で動く。`isolated: true` の Session は、その呼び出しのために作られた新しい worktree で動く。`isolated: true` を書いていない Session は、その呼び出しの親の実行の worktree で動く。Claude の Session でも Codex の Session でも、同じである。
- R-011: `isolated: true` の Sequence が実行し直されると、その中で会話を引き継ぐ Session のうち、`isolated: true` を書いていないものは、前の会話を引き継いだまま、その実行のために作られた新しい worktree で動く。Claude の Session でも Codex の Session でも、同じである。
- R-012: 前の呼び出しの完了の後に利用者が Terminal を開いて、その会話のプロセスが居るときに、会話を引き継ぐ呼び出しが始まると、今回の指示は、次のプロセスに届く。作業場所が前の呼び出しと同じなら、今と同じく、居るプロセスに届く。作業場所が違うなら、居るプロセスは止まり、今回の作業場所で起きた、同じ会話のプロセスに届く。利用者が開いていた Terminal は、起き直したプロセスを出す。
- R-024: 前の呼び出しが使った worktree が失われていても、会話を引き継ぐ呼び出しは、その呼び出しの作業場所で、前の会話を引き継いで進む。

## 誤りの検出

- R-013: Session の宣言に `lifetime` を書いた定義は、未知の field の Diagnostic になる。
- R-014: Fanout の子の要素に `lifetime` を書いた定義は、未知の field の Diagnostic になる。
- R-015: Session でない Node（Command、Sequence、Fanout）を指す Sequence の子の要素に `lifetime` を書いた定義は、型の Diagnostic になる。書いた値が `transient` でも、同じである。
- R-016: `lifetime` に、`transient`、`scoped`、`singleton` のどれでもない値を書いた定義は、値の形が違う Diagnostic になる。
- R-017: `lifetime: singleton` の要素に届く経路の途中に、`each` を書いた子がある定義は、解決できない参照の Diagnostic になる。その要素を持つ Sequence 自身が `each` を書いた子である定義も、これに当たる。
- R-018: 同じ Session を `lifetime: singleton` で呼ぶ要素に届く経路のうち 2 つが、Fanout の異なる子で分かれる定義は、解決できない参照の Diagnostic になる。どの Sequence と Fanout の子でもない Sequence を、Fanout の異なる子の下から行き先にして、その中の 1 つの要素に 2 つの経路で届く定義も、これに当たる。
- R-019: R-017 と R-018 の判定は、定義の構造だけで決まる。片方の枝が分岐でその Session を呼ばない定義も、`each` の指す配列の要素が実行時に 1 つしかない定義も、誤りになる。
- R-020: `lifetime: scoped` の要素と `lifetime: transient` の要素は、経路の途中に `each` を書いた子があっても、経路が Fanout の異なる子で分かれても、R-017 と R-018 の誤りにならない。
- R-021: R-013 から R-018 の Diagnostic は、どれも Error で、Error のある定義は起動できない。YAML と Lua で同じ誤りは、同じ `code`、`stage`、`message` の Diagnostic になる。変更前の書き方を、変更後の書き方として読み替えることは無い。

## 定義と文書

- R-022: builtin の定義は、今 Session の宣言に `lifetime: singleton` を書いている 10 個の Session を呼ぶ `main` の子の要素に、`lifetime: scoped` を書く。正本の例は、`implement_task` を呼ぶ要素に `lifetime: scoped` を書く。builtin の定義と正本の例に、`releash workflow diagnostics` は Error を報告しない。
- R-023: `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` は、変更後の `lifetime` の書き方、会話を引き継ぐ範囲、会話を引き継ぐ呼び出しの作業場所だけを説明する。これらの文書の例は、`main` の子の Session の会話を実行木の最後まで続けるときに、builtin の定義と同じく `lifetime: scoped` を書く。

# Assumptions

- 利用者の層とリポジトリの層にある、Session の宣言に `lifetime` を書いた定義は、利用者が書き換えるまで Error になり、起動できない。#2292 が、旧形式と互換の別名を受け付けず、移行のための分岐や変換を足さないと決めた。
- 変更前に始めた WorkflowExecution のうち、Session の宣言に `lifetime: singleton` を書いた定義から始めたものは、変更後に読み込めない実行木になる。サーバは、開始のときに定義を保存し、`singleton` の宣言を、その定義に `lifetime: singleton` として残すからである（`server/src/adaptor/gateway/workflow/schema.rs:442-447`）。保存した定義を変更後の形に読み替える処理は足さない。完了した実行木も、会話を引き継いだ呼び出しの開始の事実を持つものは、読み込めない実行木になる。開始の事実が記録する作業場所の形が、前の呼び出しから引き継いだ作業場所から、その呼び出しのために作る専用の worktree に変わるからである。保存した事実を変更後の形に読み替える処理も足さない。`transient` の宣言は `lifetime` を保存しないので、単独 Session の実行木は、この対象にならない（`server/src/domain/workflow/value_objects/resolved_definition.rs:337-366`）。この開発の中で、人が、#2309 の Assumptions（`docs/specs/issues-2309/requirements.md:208`）と同じ扱いにすると決めた。
- builtin の定義の `main` の子に書く値は、`singleton` ではなく `scoped` にする。`main` は 1 回しか動かないので、`main` の子では、どちらの値でも会話は実行木の最後まで続く。#2292 の本文の例が、`main` の子の `conductor` に `scoped` を書いている。この開発の中で、人が、builtin、正本の例、文書の例で値をそろえると決めた。

# Invariants

- 会話を引き継ぐときの振る舞いのうち、プロセスを止める時機、指示の届け方、Terminal を持つ行は、今の `singleton` と同じにする。範囲は、`scoped` と `singleton` の要素の Session の呼び出しである。#2292 が決めた。例外は、R-012 が定める、作業場所が前の呼び出しと違うときに、居るプロセスを止めることである。この開発の中で、人が、#2292 の「前の呼び出しが使った worktree は使わない」を満たすために要ると決めた。
- 会話を引き継ぐ範囲は、すぐ上の親の Sequence の 1 回の実行（`scoped`）か、実行木全体（`singleton`）のどちらかにする。範囲は、会話を引き継ぐ `lifetime` の値の全部である。#2292 が、途中の祖先を範囲にする書き方、並列の枝で会話を共有する書き方、`each` の要素ごとの会話を回をまたいで続ける書き方を設けないと決めた。
- `lifetime` の誤りは、型、参照の解決、名前の規則の Diagnostic で報告し、`lifetime` に専用の検査と Diagnostic を設けない。範囲は、R-013 から R-018 の全部である。#2292 が決めた。

# Risks

- Claude と Codex が、会話を始めた場所と違う作業場所で会話を再開できることを、#2292 は、非対話の再開（`claude -p --resume`、`codex exec resume`）で確かめている。Releash が使う対話の起動での再開は、確かめていない。再開できないと、R-010 から R-012 と R-024 を満たせない。
- #2292 によると、Codex は、作業場所を `-C` で指定しないと、会話を始めた場所で動く。Releash が Codex に渡す起動の引数には、作業場所の指定が無い（`server/src/adaptor/gateway/provider_lifecycle/launch_spec.rs:213-274`）。対話の `codex resume` が、プロセスを起動した場所で動くかは、確かめていない。動かないと、Codex の Session で R-010 から R-012 と R-024 を満たせない。
- 会話を始めた場所が失われた後の再開は、非対話の再開でだけ確かめている。この開発のレビューで、会話を始めたディレクトリを消してから、別のディレクトリで再開した。Claude は `claude -p --resume` で、Codex は `codex exec -C <新しい場所> resume` で、会話を引き継いで新しい場所で動いた。手元の CLI は、claude 2.1.358 と codex-cli 0.180.0 である。この担当は、この再開を実行していない。対話の起動では、確かめていない。対話の `codex resume` は、疑似端末の中で起動すると、Codex が端末への問い合わせの応答を待ったまま進まず、確かめられなかった。対話の起動で再開できないと、R-024 を満たせない。
