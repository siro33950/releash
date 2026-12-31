## B-001: Sequence の子の要素に lifetime を書ける

GIVEN YAML の定義で、Session を指す `main` の子の要素に `lifetime: transient`、`lifetime: scoped`、`lifetime: singleton` のどれかを書いてある
AND その定義に Fanout は無い
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN その `lifetime` についての Diagnostic は出ない

## B-002: Lua は r.child に同じ文字列で書く

GIVEN Lua の定義で、Session を指す Sequence の子の `r.child` に `lifetime = "scoped"` を渡してある
WHEN サーバがその定義を読み込む
THEN YAML で同じ要素に `lifetime: scoped` と書いた定義と、同じ範囲で会話を引き継ぐ

## B-003: transient は呼ぶたびに新しい会話で始まる

GIVEN Sequence の子の要素に `lifetime: transient` を書いた Session がある
AND その Session は、同じ Sequence の同じ実行の中で 1 回完了している
WHEN 進行が、その Session をもう一度始める
THEN その呼び出しは、新しい会話で始まる

## B-004: lifetime の省略は transient と同じ

GIVEN Sequence の子の要素に `lifetime` を書いていない Session がある
AND その Session は、同じ Sequence の同じ実行の中で 1 回完了している
WHEN 進行が、その Session をもう一度始める
THEN その呼び出しは、新しい会話で始まる

## B-005: scoped は同じ実行の中で会話を引き継ぐ

GIVEN Sequence `implement` の子の要素に `lifetime: scoped` を書いた Session `implementer` がある
AND `implementer` は、`implement` の今の実行の中で 1 回完了している
WHEN `implement` の同じ実行の中で、進行が `implementer` をもう一度始める
THEN その呼び出しは、前の呼び出しの会話を引き継ぐ

## B-006: scoped は Sequence の実行し直しで新しい会話になる

GIVEN Sequence `implement` の子の要素に `lifetime: scoped` を書いた Session `implementer` がある
AND `implement` の 1 回目の実行の中で、`implementer` が完了している
WHEN 親の Sequence が `implement` をもう一度始め、その実行の中で `implementer` が初めて始まる
THEN その呼び出しは、新しい会話で始まる
AND 1 回目の実行の会話は、1 回目の実行の最後の呼び出しの行が持ち続ける

## B-007: 行き先でもう一度始まった Sequence でも scoped は新しい会話になる

GIVEN Sequence の子の要素に `lifetime: scoped` を書いた Session がある
AND その Sequence の子が、その Sequence 自身を行き先にしている
AND その Session は、外側の実行の中で 1 回完了している
WHEN 進行がその行き先へ進み、中で始まった実行の中で、その Session が初めて始まる
THEN その呼び出しは、新しい会話で始まる

## B-008: singleton は親の Sequence の実行し直しをまたいで会話を引き継ぐ

GIVEN Sequence `implement` の子の要素に `lifetime: singleton` を書いた Session `implementer` がある
AND `implement` の 1 回目の実行の中で、`implementer` が完了している
WHEN 親の Sequence が `implement` をもう一度始め、その実行の中で `implementer` が始まる
THEN その呼び出しは、1 回目の実行の呼び出しの会話を引き継ぐ

## B-009: Fanout の子の Session は呼ぶたびに新しい会話で始まる

GIVEN Fanout の子に置いた Session がある
AND その Fanout は 1 回完了している
WHEN 親の Sequence がその Fanout をもう一度始め、その Session が始まる
THEN その呼び出しは、新しい会話で始まる

## B-010: 行き先の Session は呼ぶたびに新しい会話で始まる

GIVEN どの Sequence と Fanout の子でもない Session を、Sequence の子が行き先にしている
AND その Session は、同じ実行木の中で 1 回完了している
WHEN 進行が、その Session をもう一度始める
THEN その呼び出しは、新しい会話で始まる

## B-011: 会話を引き継ぐ Session のプロセスは Node の完了時に止まる

GIVEN `lifetime: scoped` か `lifetime: singleton` の要素の Session が動いている
WHEN その Session の Node が完了する
THEN サーバは、その Session のプロセスを止める

## B-012: プロセスが居なければ同じ会話で起こす

GIVEN `lifetime: scoped` か `lifetime: singleton` の要素の Session が 1 回完了し、プロセスが止まっている
WHEN 進行が、その会話を引き継ぐ呼び出しを始める
THEN サーバは、前の呼び出しと同じ会話でプロセスを起こす

## B-013: 会話を引き継いだ呼び出しの指示

GIVEN `prompts` の `user` にファイルを書いた Session を、`lifetime: scoped` か `lifetime: singleton` の要素が呼んでいる
WHEN 進行が、会話を引き継ぐ呼び出しを始める
THEN その Session に、今回の input の値と提出の手順が届く
AND `user` のファイルの本文は届かない

## B-014: 会話の Terminal を持つ行

GIVEN `lifetime: scoped` か `lifetime: singleton` の要素の Session が 2 回呼ばれ、2 回目が 1 回目の会話を引き継いでいる
WHEN 利用者が Node の表を見る
THEN 会話の Terminal、Session が出す色、利用者が Session に付けた名前を持つのは、2 回目の呼び出しの行である
AND 1 回目の呼び出しの行は、そのどれも持たない

## B-015: isolated: true の Claude の Session は会話を引き継いでも新しい worktree で動く

GIVEN `isolated: true` の、provider が `claude` の Session を、`lifetime: scoped` か `lifetime: singleton` の要素が呼んでいる
AND その Session は 1 回完了している
WHEN 進行が、会話を引き継ぐ呼び出しを始める
THEN その呼び出しは、前の呼び出しの会話を引き継ぐ
AND その呼び出しのために作られた新しい worktree で動く
AND 前の呼び出しのために作られた worktree では動かない

## B-016: isolated でない Session は会話を引き継いでも親の worktree で動く

GIVEN `isolated: true` を書いていない Session を、`lifetime: scoped` か `lifetime: singleton` の要素が呼んでいる
AND その Session は 1 回完了している
WHEN 進行が、会話を引き継ぐ呼び出しを始める
THEN その呼び出しは、その呼び出しの親の実行の worktree で動く

## B-017: isolated: true の Sequence を実行し直すと、Claude の Session は新しい worktree で動く

GIVEN `isolated: true` の Sequence の子の要素に `lifetime: singleton` を書いた、provider が `claude` の Session がある
AND その Session に `isolated: true` は書いていない
AND その Sequence の 1 回目の実行の中で、その Session が完了している
WHEN 親の Sequence がその Sequence をもう一度始め、その実行の中でその Session が始まる
THEN その呼び出しは、1 回目の実行の呼び出しの会話を引き継ぐ
AND 2 回目の実行のために作られた worktree で動く
AND 1 回目の実行のために作られた worktree では動かない

## B-018: isolated: true の Sequence を実行し直すと、Codex の Session は新しい worktree で動く

GIVEN `isolated: true` の Sequence の子の要素に `lifetime: singleton` を書いた、provider が `codex` の Session がある
AND その Session に `isolated: true` は書いていない
AND その Sequence の 1 回目の実行の中で、その Session が完了している
WHEN 親の Sequence がその Sequence をもう一度始め、その実行の中でその Session が始まる
THEN その呼び出しは、1 回目の実行の呼び出しの会話を引き継ぐ
AND 2 回目の実行のために作られた worktree で動く
AND 1 回目の実行のために作られた worktree では動かない

## B-019: 作業場所が違う呼び出しでは、居るプロセスが止まり、今回の作業場所で起き直す

GIVEN `isolated: true` の Sequence の子の要素に `lifetime: singleton` を書いた Session がある
AND その Session に `isolated: true` は書いていない
AND その Sequence の 1 回目の実行の中で、その Session が完了している
AND 完了の後に利用者がその Session の Terminal を開き、1 回目の実行の worktree でプロセスが居る
WHEN 親の Sequence がその Sequence をもう一度始め、その実行の中でその Session が始まる
THEN 1 回目の実行の worktree で動いているプロセスは止まる
AND 今回の指示は、2 回目の実行のために作られた worktree で起きた、同じ会話のプロセスに届く
AND 利用者が開いていた Terminal は、起き直したプロセスを出す

## B-020: Session の宣言の lifetime は未知の field になる

GIVEN YAML の定義で、`session:` の中に `lifetime: singleton` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 未知の field の Error の Diagnostic が出る
AND その定義は起動できない

## B-021: Lua の r.session の lifetime は未知の field になる

GIVEN Lua の定義で、`r.session` に `lifetime = "singleton"` を渡してある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN B-020 の YAML の定義と同じ `code`、`stage`、`message` の Diagnostic が出る

## B-022: Fanout の子の要素の lifetime は未知の field になる

GIVEN Fanout の子の要素に `lifetime: scoped` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 未知の field の Error の Diagnostic が出る

## B-023: Session でない子の要素の lifetime は型の誤りになる

GIVEN Command、Sequence、Fanout のどれかを指す Sequence の子の要素に `lifetime: scoped` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 型の Error の Diagnostic が出る

## B-024: Session でない子の要素では transient も誤りになる

GIVEN Command を指す Sequence の子の要素に `lifetime: transient` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 型の Error の Diagnostic が出る

## B-025: 候補に無い lifetime の値は値の形の誤りになる

GIVEN Session を指す Sequence の子の要素に `lifetime: forever` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 値の形が違う Error の Diagnostic が出る

## B-026: each を書いた子の下の singleton は誤りになる

GIVEN Fanout の、`each` を書いた子が Sequence である
AND その Sequence の、Session を指す子の要素に `lifetime: singleton` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 解決できない参照の Error の Diagnostic が出る
AND その定義は起動できない

## B-027: each を書いた子より深い所の singleton も誤りになる

GIVEN Fanout の、`each` を書いた子が Sequence である
AND その Sequence の子の Sequence の、Session を指す子の要素に `lifetime: singleton` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 解決できない参照の Error の Diagnostic が出る

## B-028: Fanout の異なる子で分かれる経路の singleton は誤りになる

GIVEN Fanout の 2 つの子 `a` と `b` が、どちらも Sequence である
AND `a` の子と `b` の子が、どの Sequence と Fanout の子でもない Sequence `shared` を行き先にしている
AND `shared` の、Session を指す子の要素に `lifetime: singleton` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN 解決できない参照の Error の Diagnostic が出る
AND その定義は起動できない

## B-029: 分岐で呼ばない枝があっても誤りになる

GIVEN B-028 の定義で、`a` の子は、boolean の分岐の `fail` でだけ `shared` へ進む
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN B-028 と同じ Diagnostic が出る

## B-030: each の配列が 1 つでも誤りになる

GIVEN B-026 の定義がある
WHEN 定義を書く人が、`each` の指す配列の要素が 1 つになる依頼でその定義を起動しようとする
THEN その定義は起動できない

## B-031: scoped と transient は each の下でも誤りにならない

GIVEN Fanout の、`each` を書いた子が Sequence である
AND その Sequence の、Session を指す子の要素に `lifetime: scoped` か `lifetime: transient` を書いてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN B-026 の、解決できない参照の Diagnostic は出ない

## B-032: scoped は Fanout の異なる子で分かれる経路でも誤りにならない

GIVEN B-028 の定義で、`shared` の子の要素の `lifetime` を `scoped` か `transient` に書き換えてある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN B-028 の、解決できない参照の Diagnostic は出ない

## B-033: YAML と Lua で同じ誤りは同じ Diagnostic になる

GIVEN B-022 から B-028 のどれかの誤りを、YAML と Lua の両方で書いてある
WHEN 定義を書く人が、それぞれに `releash workflow diagnostics` を実行する
THEN 2 つの定義に、同じ `code`、`stage`、`message` の Diagnostic が出る

## B-034: builtin の定義は Error を出さない

GIVEN builtin の定義と正本の例がある
WHEN 定義を書く人が `releash workflow diagnostics` を実行する
THEN どの定義にも Error の Diagnostic は出ない

## B-035: builtin の定義と正本の例が要素に書く値

GIVEN builtin の定義と正本の例がある
WHEN 定義を書く人が、それらのファイルを読む
THEN 変更前に Session の宣言に `lifetime: singleton` を書いていた builtin の 10 個の Session は、それを呼ぶ `main` の子の要素が `lifetime: scoped` を持つ
AND 正本の例の `implement_task` を呼ぶ要素は、`lifetime: scoped` を持つ
AND Session の宣言に `lifetime` を書いた定義は無い

## B-036: 文書は変更後の書き方だけを説明する

GIVEN `docs/glossary/WORKFLOW.md`、`docs/glossary/DOMAIN.md`、`docs/guide/workflow/` がある
WHEN 定義を書く人が、それらの文書を読む
THEN `lifetime` を Sequence の子の要素に書くことと、`transient`、`scoped`、`singleton` の範囲が書いてある
AND 会話を引き継ぐ呼び出しが、その呼び出しの作業場所で動くことが書いてある
AND `main` の子の Session の会話を実行木の最後まで続ける例は、要素に `lifetime: scoped` を書いている
AND Session の宣言に `lifetime` を書く説明と、会話を引き継ぐ呼び出しが前の呼び出しの worktree を使う説明は無い

## B-037: isolated: true の Codex の Session は会話を引き継いでも新しい worktree で動く

GIVEN `isolated: true` の、provider が `codex` の Session を、`lifetime: scoped` か `lifetime: singleton` の要素が呼んでいる
AND その Session は 1 回完了している
WHEN 進行が、会話を引き継ぐ呼び出しを始める
THEN その呼び出しは、前の呼び出しの会話を引き継ぐ
AND その呼び出しのために作られた新しい worktree で動く
AND 前の呼び出しのために作られた worktree では動かない

## B-038: 作業場所が同じ呼び出しでは、居るプロセスに指示が届く

GIVEN `main` の子の要素に `lifetime: scoped` を書いた Session がある
AND その Session にも `main` にも `isolated: true` は書いていない
AND その Session は 1 回完了している
AND 完了の後に利用者がその Session の Terminal を開き、プロセスが居る
WHEN 進行が、会話を引き継ぐ呼び出しを始める
THEN 居るプロセスは止まらない
AND 今回の指示は、そのプロセスに届く

## B-039: 前の worktree が失われていても、会話を引き継いで進む

GIVEN `isolated: true` の Sequence の子の要素に `lifetime: singleton` を書いた Session がある
AND その Session に `isolated: true` は書いていない
AND その Sequence の 1 回目の実行の中で、その Session が完了している
AND 1 回目の実行のために作られた worktree のフォルダが無くなっている
WHEN 親の Sequence がその Sequence をもう一度始め、その実行の中でその Session が始まる
THEN その呼び出しは、1 回目の実行の呼び出しの会話を引き継ぐ
AND 2 回目の実行のために作られた worktree で動く

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003, B-004 |
| R-003 | B-005 |
| R-004 | B-006, B-007 |
| R-005 | B-008 |
| R-006 | B-009, B-010 |
| R-007 | B-011, B-012 |
| R-008 | B-013 |
| R-009 | B-014 |
| R-010 | B-015, B-016, B-037 |
| R-011 | B-017, B-018 |
| R-012 | B-019, B-038 |
| R-013 | B-020, B-021 |
| R-014 | B-022 |
| R-015 | B-023, B-024 |
| R-016 | B-025 |
| R-017 | B-026, B-027 |
| R-018 | B-028 |
| R-019 | B-029, B-030 |
| R-020 | B-031, B-032 |
| R-021 | B-020, B-026, B-028, B-033 |
| R-022 | B-034, B-035 |
| R-023 | B-036 |
| R-024 | B-039 |
