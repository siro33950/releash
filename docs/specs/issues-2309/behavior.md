## B-001: Sequence は先頭の子から始まる

GIVEN children に `a`、`b` の順で子を書いた Sequence がある
WHEN その Sequence が始まる
THEN 最初に `a` が動く

## B-002: next に書いた Node へ進む

GIVEN Sequence の子 `a` の `next` に、同じ Sequence の子 `c` を書いてある
AND children の並びでは、`a` の次が `b` である
WHEN `a` が完了する
THEN `c` が動く
AND `b` は動かない

## B-003: next の exit で Sequence を終える

GIVEN Sequence の子 `a` の `next` に `exit` を書いてある
AND children の並びでは、`a` の後ろに `b` がある
WHEN `a` が完了する
THEN `b` は動かない
AND その Sequence の Node は完了する

## B-004: 分岐と loop_guard の行き先の exit

GIVEN Sequence の子の `pass`、`fail`、`cases` の値、`default`、`loop_guard` の `on_exhausted` のどれかに `exit` を書いてある
WHEN 進行がその行き先を選ぶ
THEN Sequence は終わり、その Sequence の Node は完了する

## B-005: Lua の r.exit

GIVEN Lua の定義で、`r.child` の `next` に `r.exit` を渡してある
WHEN その子が完了する
THEN YAML で `next: exit` と書いた定義と同じく、Sequence は終わる

## B-006: boolean の分岐で true なら pass へ進む

GIVEN Sequence の子 `tested` の `next` に `{ check: tested.clean, pass: reporter, fail: conductor }` を書いてある
WHEN `tested` が `clean` が true の Artifact を出して完了する
THEN `reporter` が動く

## B-007: boolean の分岐で false か値が無ければ fail へ進む

GIVEN B-006 と同じ定義がある
WHEN `tested` が、`clean` が false の Artifact を出すか、`clean` の値を持たずに完了する
THEN `conductor` が動く

## B-008: enum の分岐で値に合う case へ進む

GIVEN Sequence の子 `conductor` の `next` に `{ match: conductor.decision, cases: { stub: stub, done: test }, default: reporter }` を書いてある
WHEN `conductor` が `decision` が `done` の Artifact を出して完了する
THEN `test` が動く

## B-009: enum の分岐でどの case にも当たらなければ default へ進む

GIVEN B-008 と同じ定義がある
WHEN `conductor` が、`decision` がどの case にも無い値の Artifact を出すか、`decision` の値を持たずに完了する
THEN `reporter` が動く

## B-010: loop_guard の上限で on_exhausted へ進む

GIVEN Sequence の子 `conductor` に `loop_guard: { max_iterations: 2, on_exhausted: reporter }` を書いてある
AND `conductor` は、その Sequence の中ですでに 2 回始まっている
WHEN 進行が `conductor` を行き先に選ぶ
THEN `conductor` は動かず、`reporter` が動く

## B-062: どの Sequence と Fanout の子でもない Node へ進む

GIVEN Sequence の子 `a` の `next` に、どの Sequence と Fanout の子でもない Node `cleanup` を書いてある
AND children の並びでは、`a` の後ろに `b` がある
WHEN `a` が完了する
THEN `cleanup` が、その Sequence の中で動く
AND `cleanup` が完了すると、`b` は動かず、その Sequence の Node は完了する

## B-063: どの Sequence と Fanout の子でもない行き先は誤りにならない

GIVEN B-062 と同じ定義がある
WHEN サーバがその定義を診断する
THEN 行き先 `cleanup` についても、Node `cleanup` についても、Error の Diagnostic は無い

## B-066: Sequence 自身を行き先にした定義は誤りにならない

GIVEN `main` が Sequence で、その子 `a` の `next` が、`a.done` が true なら `exit`、false なら `main` へ進む分岐である
WHEN サーバがその定義を診断する
THEN 行き先 `main` について、Error の Diagnostic は無い

## B-067: Sequence 自身を行き先にすると、その中で同じ Sequence がもう一度始まる

GIVEN B-066 と同じ定義の実行で、`a` が `done` を false にして完了する
WHEN 進行が `main` へ進む
THEN 今の `main` の中で、新しい `main` が始まり、その先頭の子 `a` が動く
AND 新しい `main` の中の `a` が `done` を true にして完了すると、新しい `main` が完了し、続けて外側の `main` が完了する

## B-068: each を書いた 2 つの子が、同じ行き先の Node を共有する

GIVEN Fanout の子 `review` と `test` が、どちらも `each` を書いた Sequence である
AND `review` の子と `test` の子が、どちらも、どの Sequence と Fanout の子でもない Node `cleanup` を行き先にしている
WHEN その Fanout が、`review` の要素 1 つ、`test` の要素 1 つで始まる
THEN `review` の要素の実行と、`test` の要素の実行が、どちらも始まる
AND それぞれの実行が `cleanup` へ進むと、`cleanup` は、進んだ Sequence の中で 1 回ずつ動く

## B-064: loop_guard の無いループと、辺で届かない子は誤りにならない

GIVEN 辺がループを作り、どの子にも `loop_guard` を書いていない Sequence か、先頭の子から `next` と `on_exhausted` を辿って届かない子を持つ Sequence の定義がある
WHEN サーバがその定義を診断する
THEN その Sequence について、Error の Diagnostic は無い

## B-069: Session も Command も動かないループは 1,000 回で止まる

GIVEN Sequence の子は、Command の `list`、Fanout の `review_files` の順で、`review_files` の子はどれも `each` を書いている
AND `review_files` の `next` は `review_files` で、`loop_guard` は無い
WHEN `list` が成功して終わり、`each` の指す配列がどれも空になる
THEN `review_files` は、動かす子が無いので、始まるたびにそのまま完了し、もう一度始まる
AND `review_files` が 1,000 回完了した後に、次の `review_files` が完了しようとすると、進行は失敗する
AND その進行が始めた `review_files` の Node と完了は保存されず、`list` の Node は失敗になる
AND daemon は動き続ける

## B-070: loop_guard で終わるループは上限に当たらない

GIVEN B-069 と同じ Sequence で、`review_files` に `loop_guard` を書き、`max_iterations` を 3、`on_exhausted` を `exit` にしている
WHEN `list` が成功して終わり、`each` の指す配列がどれも空になる
THEN `review_files` は 3 回完了し、進行は `on_exhausted` の `exit` へ進んで、Sequence の Node は完了する

## B-071: Session か Command が始まると、回数は 0 に戻る

GIVEN 動かす子が 0 件の Fanout が、Session も Command も始まらないまま、待たずに 1,000 回完了している
WHEN 進行が Session か Command を 1 つ始め、その後に、動かす子が 0 件の Fanout が始まる
THEN その Fanout は完了し、進行は失敗しない

## B-072: 承認を待つ Fanout は回数に数えない

GIVEN 動かす子が 0 件の Fanout に `approval: true` を書いている
WHEN 進行がその Fanout を始める
THEN その Fanout は承認を待ち、人が承認すると完了する
AND この完了は、B-069 の回数に数えない

## B-011: 子の field を持たない map は文字列と同じ

GIVEN Fanout の children に、文字列 `lint` と書いた定義と、子の field を持たない map `lint: {}` と書いた定義がある
WHEN それぞれの定義の Fanout が動く
THEN どちらの Fanout でも、`lint` が 1 回動く

## B-012: each を書いた子は要素の数だけ動く

GIVEN Fanout の子 `review_one` に `each: files` と `inputs: { path: item }` を書いてある
AND Fanout の input `files` に、3 つの要素を持つ配列が配線されている
WHEN その Fanout が動く
THEN `review_one` が 3 回動く
AND 各回の `path` は、配列のその回の要素である

## B-013: each を書いた子と書かない子を混ぜる

GIVEN Fanout の children に、`each` を書かない `lint` と、`each: files` を書いた `review_one` がある
AND `files` の配列の要素は 2 つである
WHEN その Fanout が動く
THEN `lint` が 1 回、`review_one` が 2 回動く

## B-014: Fanout の Artifact を子の名前と要素の番号で引く

GIVEN B-013 の Fanout `checks` が完了している
WHEN 後続の Node の配線が `checks.lint.ok`、`checks.review_one.0.approved`、`checks.review_one.1.approved` を指す
THEN `checks.lint.ok` は `lint` の Artifact の `ok` の値になる
AND `checks.review_one.0.approved` は、配列の先頭の要素で動いた回の Artifact の `approved` の値になる
AND `checks.review_one.1.approved` は、配列の 2 番目の要素で動いた回の Artifact の `approved` の値になる

## B-015: Lua の each と r.item

GIVEN Lua の定義で、Fanout の子を `r.child{ node = review_one, each = files, inputs = { path = r.item } }` と書いてある
AND Fanout の input `files` に、3 つの要素を持つ配列が配線されている
WHEN その Fanout が動く
THEN `review_one` が 3 回動く
AND 各回の `path` は、配列のその回の要素である

## B-016: approval が true の Node は承認を待つ

GIVEN `approval: true` を書いた Session、Command、Sequence、Fanout のどれかがある
WHEN その Node が本来の完了条件を満たす
THEN その Node は承認待ちになり、完了しない

## B-055: 承認待ちの Node は人の承認で完了する

GIVEN `approval: true` を書いた Node が承認待ちである
WHEN 人がその Node を承認する
THEN その Node は完了する

## B-017: approval を省略するか false にした Node は承認を待たない

GIVEN `approval` を省略したか、`approval: false` を書いた Node がある
WHEN その Node が本来の完了条件を満たす
THEN その Node は、承認を待たずに完了する

## B-018: isolated が true の Node は新しい worktree で動く

GIVEN `isolated: true` を書いた Session、Command、Sequence、Fanout のどれかがある
WHEN その Node が動く
THEN その Node は、親の worktree の HEAD から作った新しい worktree で動く
AND その Node の Artifact は、`worktree` の下に `branch` と `path` を持つ

## B-058: 隔離した Fanout の Artifact は worktree と子の名前を同じ階層に持つ

GIVEN `isolated: true` を書いた Fanout `checks` があり、children に `lint` がある
WHEN `checks` が完了する
THEN `checks` の Artifact は、同じ階層にキー `lint` と `worktree` を持つ

## B-019: isolated を省略するか false にした Node は親の worktree で動く

GIVEN `isolated` を省略したか、`isolated: false` を書いた Node がある
WHEN その Node が動く
THEN その Node は、親の worktree で動く

## B-020: Command を kind block の run と env で書く

GIVEN `command:` の中に `run: 'printf "%s" "$DOC"'` と `env: { DOC: doc }` を書き、その外に `input: [doc]` を書いた Command がある
WHEN その Command が動く
THEN `run` の文字列が shell で実行される
AND 環境変数 `DOC` の値は、input `doc` の値である

## B-021: Lua と YAML を同じ名前で書く

GIVEN Lua の定義が、`r.child` の `next` と `loop_guard`、`r.command` の `run`、`r.session` の `provider = "claude"`、Node の `approval = true` と `isolated = true` を使っている
AND 同じ名前の field に同じ値を書いた YAML の定義がある
WHEN サーバが 2 つの定義を、それぞれ同じ入力で実行する
THEN 2 つの実行は、同じ順で同じ Node が動く
AND 2 つの実行は、同じコマンドの文字列を実行し、同じ provider で Session を起動する
AND 2 つの実行は、同じ Node で承認を待ち、同じ Node が新しい worktree で動く

## B-022: 規則に合う property 名をどこからも同じ書き方で引く

GIVEN Contract の property 名が、先頭が ASCII 英数字、以降が ASCII 英数字、`-`、`_` の名前である
WHEN 定義が、その property を配線、`env`、`each`、`check`、`match` から `<名前>.<property 名>` の形で指す
THEN どの場所の参照も、Error の Diagnostic なしに解決される

## B-023: Command の run の中の {{ }} は置き換わらない

GIVEN `run` に `echo '{{ spec }}'` を書き、input `spec` を宣言した Command がある
WHEN その Command が動く
THEN shell が実行する文字列は `echo '{{ spec }}'` である

## B-024: prompts のファイルの本文の {{ }} は置き換わらない

GIVEN Session の `prompts` に書いたファイルの本文に `{{ task }}` がある
AND その Session は input `task` を宣言している
WHEN Session が起動する
THEN provider に届く本文の `{{ task }}` は、書いたとおりの文字列である
AND input `task` の値は、指示の input の値の部分に入っている

## B-025: system のファイルは書いた順で provider に渡る

GIVEN Session の `prompts` の `system` に、ファイル `a.md`、`b.md` の順でパスを書いてある
AND その Session の `prompts` に `user` は書いていない
WHEN `provider` が `claude` の Session と、`codex` の Session が、それぞれ新しい会話で起動する
THEN サーバは、`a.md` の本文、`b.md` の本文をこの順でつないだ文言を、Claude には system prompt の末尾に足す文言として、Codex には developer の役割のメッセージの文言として渡す
AND どちらの Session でも、最初の指示は、input の値と提出の手順だけである

## B-026: 会話を引き継いだ Session でも system のファイルが入る

GIVEN `prompts` の `system` にファイルを書いた、`lifetime: singleton` の Session がある
AND その Session は 1 回呼ばれて完了し、provider のプロセスは止まっている
WHEN その Session が再び呼ばれ、サーバが会話を引き継いで provider を起動し直す
THEN サーバは、最初の起動と同じ文言を、B-025 と同じ渡し方で provider に渡す

## B-027: user のファイルは最初の指示の本文に書いた順で入る

GIVEN Session の `prompts` の `user` に、ファイル `k.md`、`i.md` の順でパスを書いてある
WHEN Session が新しい会話で起動する
THEN 最初の指示は、`k.md` の本文、`i.md` の本文、input の値、提出の手順の順である

## B-028: 会話を引き継いだ 2 回目以降の指示に user のファイルは入らない

GIVEN `prompts` の `user` にファイルを書いた、`lifetime: singleton` の Session がある
AND その Session は 1 回呼ばれて完了している
WHEN その Session が再び呼ばれ、会話を引き継ぐ
THEN 2 回目の指示は、input の値と提出の手順だけである

## B-029: prompts の無い Session

GIVEN `prompts` を書かない Session を持つ定義がある
WHEN サーバがその定義を診断する
THEN その Session について Error の Diagnostic は無い

## B-056: prompts の無い Session の最初の指示

GIVEN `prompts` を書かない Session がある
WHEN その Session が新しい会話で起動する
THEN 最初の指示は、input の値と提出の手順だけである

## B-030: Lua の prompts

GIVEN Lua の定義で、`r.session` に `prompts = { system = { "a.md" }, user = { "k.md" } }` を書いてある
WHEN その Session が新しい会話で起動する
THEN サーバは、`a.md` の本文を、B-025 と同じ渡し方で provider に渡す
AND 最初の指示は、`k.md` の本文、input の値、提出の手順の順である

## B-031: Diagnostic、proto、CLI の出力、画面に facet の語が無い

GIVEN 変更後のサーバ、CLI、macOS のアプリがある
WHEN 確認者が、Diagnostic の code と文言の全部、proto の message と field の名前、`releash workflow diagnostics` の出力、Settings の Workflows の画面を調べる
THEN `prompts` に書いたパスの中のフォルダの名前と、利用者が定義に書いた field の名前を写した Diagnostic の文言を除き、どこにも、facet の語と、code の `FAC` は無い

## B-032: Settings の画面の Prompts の一覧

GIVEN `prompts` の `system` と `user` にファイルを書いた定義がある
WHEN 利用者が Settings の Workflows の画面で、「表示」を「Prompts」に切り替える
THEN 種類の切り替えに `system` と `user` が出る
AND 選んだ種類で参照されたファイルの一覧が出る

## B-057: Prompts のファイルの詳細

GIVEN Settings の Workflows の画面に、「Prompts」のファイルの一覧が出ている
WHEN 利用者が一覧の行を開く
THEN そのファイルのパス、種類、層、本文、Diagnostic、参照元が出る

## B-052: 「外部エディタで開く」はリポジトリの層と利用者の層のファイルに出る

GIVEN `prompts` に、利用者の層にあるファイルと、builtin の層にだけあるファイルを書いた定義がある
WHEN 利用者が Settings の Workflows の画面の「Prompts」の一覧から、それぞれのファイルの行を開く
THEN 利用者の層のファイルの詳細に「外部エディタで開く」が出る
AND builtin の層のファイルの詳細に「外部エディタで開く」は出ない

## B-033: 定義の詳細の Session の行

GIVEN `prompts` の `system` と `user` にファイルを書いた Session を持つ定義がある
WHEN 利用者が Settings の Workflows の画面で、その定義の詳細を開く
THEN Session の行に、`system: <パス>` と `user: <パス>` が出る

## B-034: releash workflow diagnostics の出力

GIVEN `prompts` の `system` に、builtin の層にあるファイルのパスを書いた定義がある
AND 同じパスのファイルは、リポジトリの層にも利用者の層にも無い
WHEN 利用者が `releash workflow diagnostics` を実行する
THEN そのファイルの行は `prompt system builtin:<パス>` である
AND builtin のファイルを知らせる Info の Diagnostic の対象に `prompt=system/<パス>` が出る

## B-053: どの層にも無いファイルは Diagnostic の対象にだけ出る

GIVEN `prompts` の `system` に、書き方の合うパス（例: `notes/missing.md`）を書いた定義がある
AND そのパスのファイルは、どの層にも無い
WHEN 利用者が `releash workflow diagnostics` を実行する
THEN `prompt system` で始まる、そのパスの行は出ない
AND 参照の解決の誤りの Diagnostic が Error で出て、その対象に `prompt=system/<パス>` が出る

## B-054: prompts のパスの書き方の誤り

GIVEN `prompts` に、空の文字列、`./` か `../` で始まるパス、`/` で区切った要素のどれかが `..` であるパス（例: `sub/../a.md`）、絶対パスのどれか 1 つを書いた定義がある
WHEN サーバがその定義を診断する
THEN 値の形の誤りの Diagnostic が Error で出る

## B-035: 削った field を書くと未知の field になる

GIVEN 次のどれか 1 つを書いた定義がある。Sequence の `entry`、children の中の Node の定義、`rules`、Fanout の子の `next`、Fanout の子の `loop_guard`、Fanout の kind block の `items`、Sequence の子の `each`、`completion`、`worktree`、YAML の Command の kind block の外の `env`、Lua の `r.command` の `command`、Sequence の `artifact`、Fanout の `artifact`、`facets`
WHEN サーバがその定義を診断する
THEN 未知の field の Diagnostic が Error で出る
AND その定義は起動できない

## B-036: next と default を書かないと必須の field が無い誤りになる

GIVEN `next` を書かない Sequence の子か、`default` を書かない enum の分岐を持つ定義がある
WHEN サーバがその定義を診断する
THEN 必須の field が無い Diagnostic が Error で出る

## B-037: 網羅した enum の分岐でも default は必須

GIVEN `cases` が enum の値を全部書いていて、`default` を書かない enum の分岐を持つ定義がある
WHEN サーバがその定義を診断する
THEN 必須の field が無い Diagnostic が Error で出る

## B-038: 値の形が違う誤り

GIVEN 次のどれか 1 つを書いた定義がある。`check` に `and` か `or` の map、`each` に配列そのもの、`approval` に boolean 以外、`isolated` に boolean 以外、YAML の Command の `command` に文字列、`provider` に `claude` でも `codex` でもない値
WHEN サーバがその定義を診断する
THEN 値の形が違う Diagnostic が Error で出る

## B-039: 解決できない参照

GIVEN 次のどれか 1 つを書いた定義がある。`check` か `match` に、その子の Node 以外の Node の Artifact を指す参照。`each` に、Fanout 自身の input ではない名前。`each` を書いていない子の `inputs` に `item`。行き先に、`nodes` に無い名前。行き先に、別の Sequence か Fanout の子の Node
WHEN サーバがその定義を診断する
THEN 解決できない参照の Diagnostic が Error で出る

## B-059: 指す先の型が合わない参照

GIVEN 次のどれか 1 つを書いた定義がある。`check` に、その子の Node の Artifact の、boolean でない field を指す参照。`match` に、その子の Node の Artifact の、enum でない field を指す参照。`cases` に、`match` の指す enum の値に無いキー。`each` に、Fanout 自身の input の、Contract が配列でない型に決める値を指す参照
WHEN サーバがその定義を診断する
THEN 解決できない参照の Diagnostic が Error で出る

## B-040: 配線の無い input

GIVEN 子の Node が input `path` を宣言していて、children の要素の `inputs` に `path` が無い定義がある
WHEN サーバがその定義を診断する
THEN 配線の無い input の Diagnostic が Error で出る

## B-041: each を書いた子の配線の無い input

GIVEN Fanout の子が `each` を書き、input を 1 つだけ宣言していて、`inputs` を書いていない定義がある
WHEN サーバがその定義を診断する
THEN 配線の無い input の Diagnostic が Error で出る

## B-065: 子でない行き先の Node の input

GIVEN Sequence の子の `next` に、どの Sequence と Fanout の子でもない Node `cleanup` を書いてある
AND `cleanup` は input を 1 つ宣言している
WHEN サーバがその定義を診断する
THEN `cleanup` について、配線の無い input の Diagnostic が Error で出る

## B-042: 識別子の規則に合わない名前

GIVEN Contract 名、Contract の property 名、配線・`env`・`each`・`check`・`match` の field path の段のどれか 1 つに、空白を含む名前を書いた定義がある
WHEN サーバがその定義を診断する
THEN どの場所の名前でも、識別子の規則に合わない Diagnostic が Error で出る

## B-043: 予約語を使った名前

GIVEN Node 名を `next`、`each`、`approval`、`isolated`、`exit`、`request`、`worktree` のどれかにした定義か、input の名前を `request` か `item` にした定義がある
WHEN サーバがその定義を診断する
THEN 予約語を使った Diagnostic が Error で出る

## B-060: kind block と next の中にだけ書く field の名前は Node 名に使える

GIVEN Node 名を `run`、`env`、`check`、`default`、`system` のどれかにした定義がある
WHEN サーバがその定義を診断する
THEN その Node 名について、予約語を使った Diagnostic は出ない

## B-044: 同じ種類の誤りは同じ code になる

GIVEN B-035 から B-043 と B-059 の誤りを 1 つずつ書いた定義がある
WHEN サーバがそれぞれの定義を診断する
THEN 同じ Behavior に挙げた誤りは、書いた構文が違っても、同じ code の Diagnostic になる
AND `completion`、`rules`、`switch`、`items`、`facets` の構文だけを対象にする code と文言の Diagnostic は出ない

## B-045: 今ある検査が残る

GIVEN 次のどれか 1 つを持つ定義がある。`main` から children と行き先を辿って到達できない Node、1 未満の `max_iterations`、同じ Sequence に 2 回置いた Node、2 つの Sequence の子にした Node、子にした `main`、children を通じて自分自身を含む Sequence
WHEN サーバがその定義を診断する
THEN Error の Diagnostic が出て、その定義は起動できない
AND 到達できない Node、2 つの Sequence の子にした Node、子にした `main`、自分自身を含む Sequence は、参照の解決の誤りである
AND 1 未満の `max_iterations` は、値の形の誤りである
AND 同じ Sequence に 2 回置いた Node は、名前の規則の誤りである

## B-046: 削った Lua の API

GIVEN Lua の定義が、`r.all`、`r.any`、`r.next`、`r.when`、`r.switch`、`r.loop_guard`、`r.items`、`r.completion`、`r.worktree`、`r.provider` のどれか 1 つを使っている
WHEN サーバがその定義を診断する
THEN Lua の評価の誤りの Diagnostic が Error で出る
AND その定義は起動できない

## B-047: YAML と Lua の同じ誤りは同じ Diagnostic になる

GIVEN `default` を書かない enum の分岐を持つ YAML の定義と、同じ内容の Lua の定義がある
WHEN サーバが 2 つの定義を診断する
THEN 2 つの Diagnostic は、`code`、`stage`、`message` が同じである

## B-048: 旧い書き方は別名として読まれない

GIVEN `completion: { require: approval }`、`worktree: isolated`、Session の `facets`、`when` と `switch` を持つ `rules` を書いた、変更前の構文の定義がある
WHEN サーバがその定義を診断する
THEN その定義は Error の Diagnostic を持ち、起動できない
AND サーバは、その定義を変更後の書き方に読み替えない

## B-061: 変更前に開いた単独 Session を変更後も続けられる

GIVEN 変更前のサーバで開いた、終わっていない単独 Session がある
WHEN 利用者がサーバを変更後のものに更新し、その worktree の Node の表を開く
THEN その Session は、読み込めない実行の行ではなく、Session の行として出る
AND 利用者がその行から Terminal を開くと、変更前と同じ会話が続く

## B-049: builtin の定義と正本の例に Error が無い

GIVEN 変更後のリポジトリの builtin の定義と `workflows/examples/full-cycle-development.yml` がある
WHEN 確認者が、それらを対象に `releash workflow diagnostics` を実行する
THEN Error の Diagnostic は 0 件である
AND どの定義にも、B-035 に挙げた書き方は無い

## B-050: builtin の定義の prompts とファイルの本文

GIVEN 変更前の builtin の定義と正本の例で、Session が `policy`、`knowledge`、`instruction` に書いていたファイルがある
WHEN 確認者が、変更後の同じ Session の `prompts` と、参照されたファイルの本文を読む
THEN `policy` にあったファイルは `system` にある
AND `knowledge` にあったファイルと `instruction` にあったファイルは、この順で `user` にある
AND 参照されたファイルの本文に `{{ }}` は無い

## B-051: 文書が変更後の構文と語だけを説明する

GIVEN 変更後の `docs/glossary/WORKFLOW.md`、`docs/guide/workflow/`、`docs/glossary/DOMAIN.md` がある
WHEN 確認者が、これらの文書を読む
THEN B-035 に挙げた書き方、`{{ }}` のテンプレート、facet の語を、今の構文や語として説明する記述は無い
AND 文書の定義の例は、変更後の構文で書かれている

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-003, B-006, B-008 |
| R-003 | B-003, B-004, B-005, B-039, B-062, B-063 |
| R-004 | B-006, B-007 |
| R-005 | B-008, B-009, B-037 |
| R-006 | B-006, B-008, B-039, B-059 |
| R-007 | B-010, B-064 |
| R-008 | B-011 |
| R-009 | B-012 |
| R-010 | B-012, B-015 |
| R-011 | B-011, B-013 |
| R-012 | B-014, B-058 |
| R-013 | B-040, B-041 |
| R-014 | B-016, B-017, B-055 |
| R-015 | B-018, B-019, B-058 |
| R-016 | B-020 |
| R-017 | B-015, B-021, B-030 |
| R-018 | B-021 |
| R-019 | B-022 |
| R-020 | B-043, B-060 |
| R-021 | B-023, B-024 |
| R-022 | B-029, B-030, B-056 |
| R-023 | B-025, B-026, B-030 |
| R-024 | B-025, B-027, B-028, B-030 |
| R-025 | B-031 |
| R-026 | B-032, B-033, B-052, B-057 |
| R-027 | B-034, B-053 |
| R-028 | B-035 |
| R-029 | B-036, B-037 |
| R-030 | B-038 |
| R-031 | B-039, B-059 |
| R-032 | B-040, B-041, B-065 |
| R-033 | B-042, B-043 |
| R-034 | B-035, B-044, B-046 |
| R-035 | B-034, B-045, B-053, B-054, B-064, B-066 |
| R-036 | B-046 |
| R-037 | B-047 |
| R-038 | B-048 |
| R-039 | B-049 |
| R-040 | B-050 |
| R-041 | B-051 |
| R-042 | B-062, B-067, B-068 |
| R-043 | B-061 |
| R-044 | B-069, B-070, B-071, B-072 |
