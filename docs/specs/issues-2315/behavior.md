## B-001: 同じ Node を 2 つの Sequence に書いた定義は Error にならない

GIVEN YAML の定義で、Session `implementer` を `nodes` に 1 回宣言してある
AND Sequence `implement` と Sequence `review` の `children` の両方に、`implementer` を書いてある
AND `implement` と `review` は、どちらも `main` の子である
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `implementer` の置き場所が 2 つあることについての Diagnostic は出ない

## B-002: 同じ Node はそれぞれの置き場所で動く

GIVEN B-001 の定義で、`main` は `implement`、`review` の順に進む
AND `implement` の要素は `implementer` の `next` に `implement_verify` を、`review` の要素は `review_verify` を書いてある
WHEN 利用者がその定義を起動し、実行が最後まで進む
THEN `implementer` は、`implement` の下で 1 回、`review` の下で 1 回動く
AND `implement` の下の呼び出しの後には `implement_verify` が、`review` の下の呼び出しの後には `review_verify` が動く

## B-003: 配線は置き場所ごとに決まる

GIVEN input `text` を宣言した Command `echo` を、Sequence `first` と Sequence `second` の両方に置いてある
AND `first` の要素は `text` に兄弟 `a` の Artifact を、`second` の要素は兄弟 `b` の Artifact を配線してある
WHEN 進行が、それぞれの置き場所の `echo` を始める
THEN `first` の下の呼び出しは `a` の Artifact を、`second` の下の呼び出しは `b` の Artifact を受け取る

## B-004: 同じ Node の Artifact は親ごとに別になる

GIVEN Artifact を宣言した Session `implementer` を、Sequence `implement` と Sequence `review` の両方に置いてある
WHEN `implement` の下の呼び出しと、`review` の下の呼び出しが、別々の Artifact を提出して完了する
THEN `implement` の Artifact のキー `implementer` の値は、`implement` の下の呼び出しが提出した Artifact である
AND `review` の Artifact のキー `implementer` の値は、`review` の下の呼び出しが提出した Artifact である
AND 参照 `implement.implementer.<field>` は、`implement` の下の呼び出しが提出した値を指す

## B-005: 1 つの children に同じ名前を 2 回書くと名前の重複になる

GIVEN 1 つの Sequence の `children` に、同じ Node の名前を 2 回書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFN003` の Diagnostic が出る

## B-006: 名前で引く Artifact は置き場所によらず最も新しいものになる

GIVEN Artifact を宣言した Session `implementer` を、Sequence `implement` と Sequence `review` の両方に置いた実行がある
AND `implement` の下の呼び出しが Artifact を提出した後に、`review` の下の呼び出しが別の Artifact を提出している
WHEN 利用者が `releash workflow output get <実行の ID> --node implementer` を実行する
THEN `review` の下の呼び出しが提出した Artifact が返る

## B-007: 行き先には同じ children の Node と exit を書ける

GIVEN Sequence の要素の `next` に、同じ `children` に名前がある Node を書いてある
AND 同じ Sequence の別の要素の `next` に、`exit` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN その行き先についての Diagnostic は出ない

## B-008: どの子でもない Node を行き先にすると解決できない参照になる

GIVEN Node `finish` を `nodes` に宣言してあり、`finish` は、どの Sequence と Fanout の `children` にも書いていない
AND Sequence `main` の要素の `next` に `finish` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-009: Sequence 自身とそれを含む Sequence は行き先に書けない

GIVEN Sequence `inner` は Sequence `main` の子である
AND `inner` の要素の行き先に、`inner` か `main` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-010: 2 段の循環は解決できない参照になる

GIVEN Sequence `a` の `children` に Sequence `b` を、`b` の `children` に `a` を書いてある
AND `a` は `main` の子である
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-011: 子に自分自身を書くと解決できない参照になる

GIVEN Sequence `a` の `children` に `a` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-012: main から届く Node の子に main を書くと解決できない参照になる

GIVEN Sequence `a` は `main` の子である
AND `a` の `children` に `main` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-013: main から届かない Node だけの循環も解決できない参照になる

GIVEN Sequence `x` の `children` に Sequence `y` を、`y` の `children` に `x` を書いてある
AND `x` と `y` は、どちらも `main` から届かない
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-014: 循環にならなければ main を子に書いても循環の誤りにならない

GIVEN Sequence `unused` の `children` に `main` を書いてある
AND `unused` は `main` から届かない
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `main` を子に書いたことについての Diagnostic は出ない

## B-015: main から届かない宣言は誤りにならず実行されない

GIVEN YAML の定義で、Command `spare` を `nodes` に宣言してあり、`spare` は `main` から届かない
AND `spare` の宣言に、ほかの誤りは無い
WHEN 定義を書く人が `releash workflow diagnostics` を実行し、利用者がその定義を起動して、実行が最後まで進む
THEN `spare` が届かないことについての Diagnostic は出ない
AND 実行木に `spare` の行は現れない

## B-016: 届かない宣言の型の誤りは型の Diagnostic になる

GIVEN `main` から届かない Node の宣言に、未知の field を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 届く Node の宣言に同じ field を書いたときと同じ、`WFS002` の Diagnostic が出る

## B-017: 届かない宣言の解決できない参照は同じ Diagnostic になる

GIVEN `main` から届かない Sequence の `children` に、`nodes` に無い名前を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-018: 届かない Session の prompts のパスも確かめる

GIVEN `main` から届かない Session の `prompts` に、どの層にもファイルが無いパスを書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-019: Lua は main から行き着く Node だけを定義に含める

GIVEN Lua の定義で、`r.command` で作った Node の値を、どの `r.child` にも渡していない
WHEN サーバがその定義を読み込む
THEN 定義の詳細の Node の一覧に、その Node は現れない

## B-020: 要素に approval と isolated を書ける

GIVEN YAML の定義で、Sequence の子の要素に `approval: true` を、Fanout の子の要素に `isolated: true` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN その `approval` と `isolated` についての Diagnostic は出ない

## B-021: Lua は r.child に同じ名前と値で書く

GIVEN Lua の定義で、Sequence の子の `r.child` に `approval = true` と `isolated = true` を渡してある
WHEN 利用者がその定義を起動し、進行がその要素の Node を始める
THEN その呼び出しは、その呼び出しのために作られた新しい worktree で動く
AND その呼び出しは、本来の完了条件を満たした後に、承認待ちになる

## B-022: approval を書いた置き場所の呼び出しだけが承認を待つ

GIVEN Command `report` を、Sequence `first` と Sequence `second` の両方に置いてある
AND `first` の要素には `approval: true` を書き、`second` の要素には `approval` を書いていない
WHEN それぞれの置き場所で、`report` のプロセスが終了する
THEN `first` の下の呼び出しは、承認待ちになり、利用者が承認すると完了する
AND `second` の下の呼び出しは、承認を待たずに完了する

## B-023: Sequence を置いた要素の approval は終端に着いた後に承認を待つ

GIVEN Sequence `inner` を置いた要素に `approval: true` を書いてある
WHEN `inner` の中の進行が `exit` に着く
THEN `inner` は承認待ちになり、利用者が承認すると完了する

## B-024: isolated を書いた置き場所の呼び出しだけが新しい worktree で動く

GIVEN Command `build` を、Sequence `first` と Sequence `second` の両方に置いてある
AND `first` の要素には `isolated: true` を書き、`second` の要素には `isolated` を書いていない
WHEN 進行が、それぞれの置き場所の `build` を始める
THEN `first` の下の呼び出しは、その呼び出しのために作られた新しい worktree で動く
AND `second` の下の呼び出しは、`second` の実行の worktree で動く

## B-025: Sequence を置いた要素の isolated は中の子の全員に当たる

GIVEN `main` の子に Sequence `work` を置き、その要素に `isolated: true` を書いてある
AND `work` の子の要素には、`isolated` を書いていない
WHEN 進行が `work` を始め、`work` の子が順に動く
THEN `work` の子は全員、`work` のために作られた 1 つの worktree で動く

## B-026: worktree は isolated を書いた置き場所の Artifact にだけ入る

GIVEN B-024 の定義で、`first` と `second` の下の `build` が、どちらも完了している
WHEN 利用者が `first` と `second` の Artifact を見る
THEN `first` の Artifact のキー `build` の値は、`worktree` の `branch` と `path` を持つ
AND `second` の Artifact のキー `build` の値は、`worktree` を持たない

## B-027: worktree の参照は置き場所の isolated で解決が決まる

GIVEN B-024 の定義で、`first` の兄弟の配線に `build.worktree.path` を、`second` の兄弟の配線にも `build.worktree.path` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `first` の中の配線についての Diagnostic は出ない
AND `second` の中の配線に、`WFR001` の Diagnostic が出る

## B-028: artifact を宣言しない Session は isolated の置き場所でだけ Artifact を持つ

GIVEN `artifact` を宣言しない Session `worker` を、Sequence `first` と Sequence `second` の両方に置いてある
AND `first` の要素には `isolated: true` を書き、`second` の要素には書いていない
WHEN `first` と `second` が完了する
THEN `first` の Artifact は、キー `worker` を持ち、その値は `worktree` だけを持つ
AND `second` の Artifact は、キー `worker` を持たない

## B-029: Node の宣言に approval か isolated を書くと未知の field になる

GIVEN YAML の定義で、Node の宣言に `approval: true` か `isolated: true` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFS002` の Diagnostic が出る

## B-030: main の宣言と Lua の builder の引数に書いても未知の field になる

GIVEN YAML の定義の `main` の宣言に `isolated: true` を書いてある
AND 別の Lua の定義で、`r.session` の引数に `approval = true` を渡してある
WHEN 定義を書く人が、それぞれの定義に `releash workflow diagnostics` を実行する
THEN どちらの定義にも、`WFS002` の Diagnostic が出る

## B-031: boolean でない approval と isolated は値の形の誤りになる

GIVEN 要素の `approval` か `isolated` に、boolean でない値を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFS004` の Diagnostic が出る

## B-032: singleton は置き場所をまたいで会話を引き継ぐ

GIVEN Session `implementer` を、Sequence `implement` と Sequence `review` の両方に置き、どちらの要素にも `lifetime: singleton` を書いてある
AND `main` は `implement`、`review` の順に進み、`implement` の下の `implementer` が完了している
WHEN 進行が、`review` の下の `implementer` を始める
THEN その呼び出しは、`implement` の下の呼び出しの会話を引き継ぐ

## B-033: transient の置き場所の会話は singleton に引き継がれない

GIVEN Session `implementer` を、Sequence `implement` と Sequence `review` の両方に置いてある
AND `implement` の要素には `lifetime: singleton` を、`review` の要素には `lifetime: transient` を書いてある
AND `implement` の下の呼び出し、`review` の下の呼び出しの順に、1 回ずつ完了している
WHEN 進行が、`implement` の下の `implementer` をもう一度始める
THEN その呼び出しは、`implement` の下の前の呼び出しの会話を引き継ぐ

## B-034: scoped は置き場所の Sequence の実行の中で会話を引き継ぐ

GIVEN Session `implementer` を、Sequence `implement` と Sequence `review` の両方に置き、どちらの要素にも `lifetime: scoped` を書いてある
AND `implement` の下の `implementer` が完了している
WHEN 進行が、`review` の下の `implementer` を初めて始める
THEN その呼び出しは、新しい会話で始まる

## B-035: 別々の Sequence の singleton が並列の枝にあると解決できない参照になる

GIVEN Sequence `left` と Sequence `right` は、同じ Fanout の異なる子である
AND `left` と `right` の `children` に、同じ Session を `lifetime: singleton` で書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-036: singleton の要素を持つ Sequence の置き場所の 1 つが each の下にあると解決できない参照になる

GIVEN Sequence `work` の要素に `lifetime: singleton` を書いてある
AND `work` を、`main` の子と、`each` を書いた Fanout の子の、両方に置いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN `WFR001` の Diagnostic が出る

## B-037: 動かす子が 0 件の Fanout が続くと進行は失敗する

GIVEN Sequence の中で、動かす子が 0 件の Fanout から、`loop_guard` の無い辺がその Fanout に戻る
AND その Fanout を置いた要素に `approval: true` を書いていない
AND Session も Command も始まらないまま、その Fanout が 1,000 回続けて完了している
WHEN その Fanout がもう 1 回完了しようとする
THEN 進行は失敗する

## B-038: approval を書いた要素の Fanout は回数に数えない

GIVEN 動かす子が 0 件の Fanout を置いた要素に `approval: true` を書いてある
AND Session も Command も始まらないまま、ほかの動かす子が 0 件の Fanout が 1,000 回続けて完了している
WHEN その Fanout が完了しようとする
THEN その Fanout は承認待ちになり、進行は失敗しない

## B-039: Error のある定義は起動できず YAML と Lua で同じ Diagnostic になる

GIVEN YAML の定義と Lua の定義に、R-004、R-007、R-008、R-016 から R-018、R-020、R-021 のうち同じ誤りを 1 つ書いてある
WHEN 定義を書く人が、それぞれの定義に `releash workflow diagnostics` を実行し、利用者がそれぞれの定義を起動しようとする
THEN どちらの定義にも、同じ `code`、`stage`、`message` の Error の Diagnostic が出る
AND どちらの定義も起動できない

## B-040: Lua で同じ Node の値を複数の親に書くと同じ内容の YAML と同じ結果になる

GIVEN Lua の定義で、同じ Node の値を、2 つの Sequence の `r.child` に 1 回ずつ渡してある
AND YAML の定義で、同じ内容を、その Node を `nodes` に 1 回宣言し、2 つの Sequence の `children` にその名前を書いて表してある
WHEN 定義を書く人が、それぞれの定義に `releash workflow diagnostics` を実行し、client が、それぞれの定義の詳細を購読する
THEN `releash workflow diagnostics` は、どちらの定義にも、その Node の置き場所が 2 つあることについての Diagnostic を出さない
AND どちらの定義の詳細でも、Node の一覧に、その Node は 1 回だけ現れる
AND どちらの定義の詳細でも、2 つの Sequence の子の一覧は、その Node の名前を持つ

## B-041: 名前を付け直された Node への参照はどの親を経由しても宣言を指す

GIVEN Lua の定義で、2 つの Node に同じ `name` を付けてあり、片方の宣言の名前が付け直される
AND 名前を付け直された Node の値を、2 つの Sequence の `r.child` に渡してある
AND それぞれの Sequence を経由して、その Node の Artifact の field を参照してある
WHEN 定義を書く人が `releash workflow diagnostics` を実行し、利用者がその定義を起動して、2 つの Sequence が完了する
THEN どちらの参照についても、解決できない参照の Diagnostic は出ない
AND それぞれの参照は、経由した Sequence の下の呼び出しが出した値を受け取る

## B-042: LuaLS の型定義は r.child に approval と isolated を示す

WHEN サーバが LuaLS の補完用の型定義を作る
THEN `r.child` の引数の型は、`approval` と `isolated` を持つ
AND `r.command`、`r.session`、`r.fanout`、`r.sequence` の引数の型は、`approval` と `isolated` を持たない

## B-043: 設定画面は子ごとに approval と isolated を示す

GIVEN Sequence `main` の子 `plan` の要素に `approval: true` を、子 `work` の要素に `isolated: true` を書いた定義がある
AND `main` の子 `report` の要素には、どちらも書いていない
WHEN 利用者が、設定画面の Workflows でその定義を開き、`main` の行を開く
THEN 子 `plan` には `approval` が、子 `work` には `isolated` が、`true` であると示される
AND 子 `report` には、`approval` も `isolated` も示されない
AND `plan`、`work`、`report` の Node の行を開いても、`approval` と `isolated` の行は出ない

## B-044: API は子の要素ごとに approval と isolated を返す

GIVEN B-043 の定義がある
WHEN client が、その定義の詳細を購読する
THEN `main` の子の要素 `plan` は `approval` が真で、`work` は `isolated` が真で届く
AND Node の定義は、`approval` と `isolated` を持たずに届く

## B-045: builtin の定義と正本の例は変更後の書き方で Error が無い

GIVEN builtin の定義と正本の例が、`approval: true` と `isolated: true` を、今それを宣言に書いている Node を置いた要素に書いてある
WHEN 定義を書く人が、builtin の定義と正本の例に `releash workflow diagnostics` を実行する
THEN Error の Diagnostic は報告されない
AND Node の宣言に `approval` と `isolated` を書いた定義は無い

## B-046: 文書は変更後の書き方だけを説明する

WHEN 定義を書く人が、`docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` を読む
THEN 置き場所、行き先、含む関係の循環、届かない宣言、承認と隔離の説明は、変更後の書き方だけである
AND Node の宣言に書く `approval` と `isolated`、どの Sequence と Fanout の子でもない Node を行き先にする書き方、1 つの Node を 1 か所にしか書けない規則、`main` から届かない Node の誤りの説明は無い
AND Lua のガイドは、同じ Node の値を複数の `r.child` に書けることを説明している

## B-047: 届かない Session の provider を起動できないと定義は起動できない

GIVEN `main` から届かない Session の宣言が、起動できない provider を指定している
AND `main` から届く Session は、どれも起動できる provider を指定している
WHEN 利用者がその定義を起動しようとする
THEN 起動は、届く Session の宣言が同じ provider を指定したときと同じ失敗になる
AND 実行木は始まらない

## B-048: each の下の呼び出しの Artifact は item ごとの名前で引く

GIVEN Artifact を宣言した Session `worker` を、Sequence `first` の子と、`each` を書いた Fanout `batch` の子の、両方に置いた実行がある
AND `first` の下の呼び出しが Artifact を提出した後に、`batch` の下の item 0 の呼び出しが別の Artifact を提出している
WHEN 利用者が `releash workflow output get <実行の ID>` を、`--node worker` と `--node worker#0` で 1 回ずつ実行する
THEN `--node worker` には、`first` の下の呼び出しが提出した Artifact が返る
AND `--node worker#0` には、`batch` の下の item 0 の呼び出しが提出した Artifact が返る

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-003 |
| R-003 | B-004 |
| R-004 | B-005 |
| R-005 | B-006, B-048 |
| R-006 | B-007 |
| R-007 | B-008, B-009 |
| R-008 | B-010, B-011, B-012, B-013 |
| R-009 | B-014 |
| R-010 | B-015 |
| R-011 | B-016, B-017, B-018 |
| R-012 | B-019 |
| R-013 | B-020, B-021 |
| R-014 | B-022, B-023 |
| R-015 | B-024, B-025 |
| R-016 | B-026, B-027, B-028 |
| R-017 | B-029, B-030 |
| R-018 | B-031 |
| R-019 | B-032, B-033, B-034 |
| R-020 | B-035 |
| R-021 | B-036 |
| R-022 | B-037, B-038 |
| R-023 | B-039 |
| R-024 | B-040 |
| R-025 | B-041 |
| R-026 | B-042 |
| R-027 | B-043 |
| R-028 | B-044 |
| R-029 | B-045 |
| R-030 | B-046 |
| R-031 | B-047 |
