# Context

- 入力文書は [#2281「[01] Thread にキーと値のメタ情報を持たせ、一覧で絞り込めるようにする」](https://github.com/siro33950/releash/issues/2281) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2281` から、入力文書を #2281 と判断した。
- #2281 は、マイルストーン [「06. Thread にメタ情報を持たせ、一覧で絞り込めるようにする」](https://github.com/siro33950/releash/milestone/101) の 1 件目である。
- 同じ目的の ISSUE に、closed の [#2135](https://github.com/siro33950/releash/issues/2135) と [#2136](https://github.com/siro33950/releash/issues/2136) がある。この 2 件は、Comment に追記していくタグとして設計していた。#2281 は、Thread が今の状態として持つキーと値に設計を変えた。
- Thread と Comment の定義は `docs/glossary/DOMAIN.md` にある。CLI の `review` コマンドの今の仕様は `docs/guide/cli.md` にある。
- この文書の「メタ情報」は、Thread が持つキーと値の組の集まりを指す。
- この文書の「一覧」は `releash review list`、「詳細」は `releash review get`、「履歴」は `releash review history`、「作成」は `releash review create`、「追記」は `releash review comment` を指す。
- この文書の「今ある絞り込み」は、一覧の file、状態、作成者、未読、Thread の ID の 5 つの条件を指す。
- #2281 は、値に書ける整数の範囲を定めていない。この開発で、範囲を符号付き 64 bit に決めた。Thread が値を型ごと保ち、一覧が値の一致で絞り込むには、整数を 1 つの型で表す必要があるためである。
- #2281 は、メタ情報の大きさの上限を定めていない。この開発で、1 回の作成または追記で書けるメタ情報の上限を 65,536 bytes に決めた。作成と追記の本文の上限と同じ値である（`server/src/domain/comment/mod.rs:14`、`docs/guide/cli.md:242`）。上限が無いと、Session は、本文の上限を超える大きさの情報を、1 回の書き込みで Thread に持たせられる。その Thread は、一覧、詳細、履歴の JSON にメタ情報の全部が出るため、読む側が受け取れない大きさになりうる。

# Outcome

対象者は、workflow を書く開発者と、workflow の中で Thread を読み書きする Session である。

今は、Thread に意味ごとの情報（直す担当、分類、指摘を出した検証など）を持たせる場所が無い。
書く Session は、この情報を Comment の本文の決まった書き方で表す。
読む側は、全部の Thread の Comment を取り、本文から読み分けて、対象の Thread を選ぶ。
#2281 が挙げる実行では、Thread が 182 件あり、直す担当が conductor のものは 14 件だった。conductor は、14 件を選ぶために 182 件を読んだ。

変更後は、書く Session が、作成と追記のときに Thread のメタ情報を書く。
読む側は、workflow の Command から一覧をメタ情報で絞り込み、対象の Thread だけを取り出す。開発者は、その結果を入力にして Session を起動する workflow を書ける。
指示文から本文を読み分ける手順が消え、Session が読む Thread は対象のものだけになる。

# Current Behavior

2026-12-25 に、`feat/issues/2281` の b29da0280 のコードと文書を読んで確かめた。コマンドは実行していない。

## Thread が持つ情報

- Thread が持つのは、ID、worktree、対象の位置、状態、Comment の並び、resolve の記録、作成と更新の時刻、version、resolve できるかである（`server/src/domain/comment/entites.rs:5-16`）。メタ情報は無い。
- Comment が持つのは、ID、Thread の ID、書き手、本文、時刻である（`server/src/domain/comment/entites.rs:117-123`）。
- Thread の記録は、作成、Comment の追記、resolve の 3 種である。どれもメタ情報を持たない（`server/src/domain/comment/mod.rs:53-79`）。保存する形も同じ 3 種である（`server/src/adaptor/gateway/comment/mod.rs:148-174`）。

## 一覧の絞り込み

- 絞り込みの条件は、file、状態、作成者が自分か他者か、未読、Thread の ID の 5 つである（`server/src/domain/comment/mod.rs:38-50`）。
- 複数の条件を指定すると、すべてを満たす Thread を返す（`server/src/domain/comment/mod.rs:457-503`）。

## CLI

- 一覧の引数は `--session-id`、`--file`、`--state`、`--author`、`--unread`、`--thread-id`、`--json` である（`clients/cli/src/review.rs:5-19`）。
- 作成の引数は `--session-id`、`--content`、`--file`、`--line`、`--end-line`、`--json` である（`clients/cli/src/review.rs:30-43`）。
- 追記の引数は Thread の ID、`--session-id`、`--content`、`--json` である（`clients/cli/src/review.rs:45-53`）。
- 作成と追記の書き手は、`--session-id` の Session の Agent である（`docs/guide/cli.md:308`、`docs/guide/cli.md:316`）。
- 一覧、詳細、作成、追記、resolve の JSON は同じ形で、メタ情報にあたるキーは無い（`docs/guide/cli.md:349-409`、`proto/client.proto:188-200`）。
- 履歴の JSON は、作成、Comment の追記、resolve の記録を並べる。どの記録にもメタ情報にあたるキーは無い（`docs/guide/cli.md:339-345`、`proto/client.proto:2573-2585`）。

## 画面

- 人が画面から Thread を立てる要求と Comment を追記する要求は、メタ情報を持たない（`proto/client.proto:182-186`、`proto/client.proto:313-321`）。
- `clients/macos/Sources/ThreadPanelView.swift` を `metadata`、`meta`、`tag`、`タグ` で検索し、一致は 0 件だった。Thread の面に、メタ情報の表示と入力は無い。

## 利用者の workflow

- 利用者の workflow `development-v7` は、直す担当などを Comment の本文の書き方で表し、指示文でその読み分けを Session に求めている。`~/Library/Application Support/releash/workflows/instructions/v7_conductor.md` の 19 行目、20 行目、44 行目に、`[判定]`、`[差し戻し]`、`[検証: qa_tester]`、「直す担当が `conductor` の Thread」の記述がある。
- #2281 が挙げる Thread の件数（182 件のうち 14 件）は、#2281 の記述である。この開発では確かめていない。

# Scope / Non-goals

## Scope

- CLI の作成と追記で、Session が Thread のメタ情報を書くこと。
- CLI の一覧を、メタ情報で絞り込むこと。
- CLI の一覧、詳細、履歴の JSON に、メタ情報を含めること。
- `docs/guide/cli.md` の `review` コマンドの説明と、`docs/glossary/DOMAIN.md` の Thread の説明。

## Non-goals

#2281 が範囲の外とした次の 4 件である。

- Thread をフォローする仕組みと、更新を Session に知らせる仕組み。読む側は、Command で Thread を取ってから Session を起動する。
- Thread の開閉を、辺や完了の条件に書くこと。
- workflow 定義でキーと値を宣言し、サーバが検査すること。
- 利用者の workflow の書き換え。

# Requirements

- R-001: Session は、CLI の作成で、立てる Thread のメタ情報を書ける。メタ情報は、キーと値の組を 0 個以上持ち、1 つのキーが持つ値は 1 つである。キーと値は、事前の宣言なしで書ける。
- R-002: Session は、CLI の追記で、その Thread のメタ情報を書ける。Thread に無いキーは足され、すでにあるキーの値は書いた値に置き換わり、書かなかったキーの値は変わらない。
- R-003: 値に書けるのは、文字列、真偽値、整数である。Thread は、書いた値を型ごと保つ。整数の 3 と文字列の `"3"` は、別の値である。整数に書けるのは、-9223372036854775808 から 9223372036854775807 までである。
- R-004: 値が入れ子のオブジェクト、配列、小数、null、R-003 の範囲に収まらない整数のどれかであるメタ情報を書こうとすると、その作成と追記は拒否されて失敗する。拒否された作成では Thread が立たない。拒否された追記では、Comment が追記されず、Thread のメタ情報も変わらない。
- R-005: CLI の一覧は、キーと値の指定で絞り込める。一覧は、指定したキーを持ち、その値の型と値が指定と一致する Thread だけを返す。キーを複数指定すると、指定した全部に一致する Thread だけを返す。
- R-006: メタ情報の絞り込みと今ある絞り込みを同時に指定すると、一覧は、すべてを満たす Thread だけを返す。
- R-007: 一覧と詳細の JSON は、各 Thread の今のメタ情報を、キーと値の組として含む。値は、書いたときの型で出る。メタ情報を持たない Thread では、組が 0 個のメタ情報として出る。
- R-008: 履歴の JSON は、作成の記録と Comment の追記の記録のそれぞれに、その操作で書いたメタ情報を含む。読む側は、いつ、誰が、どのキーをどの値にしたかを、履歴から読める。
- R-009: この変更の前に記録された Thread は、メタ情報を持たない Thread として、一覧と詳細で読める。その JSON は、メタ情報のほかは変更前と同じ内容である。メタ情報の絞り込みを指定しない一覧は、変更前と同じ Thread を返す。
- R-010: 1 回の作成または追記で書けるメタ情報の大きさは、65,536 bytes までである。大きさは、全部の組の、キーのバイト数と文字列の値のバイト数の合計である。真偽値と整数の値は数えない。上限を超えるメタ情報を書こうとすると、その作成と追記は拒否されて失敗する。拒否された作成では Thread が立たない。拒否された追記では、Comment が追記されず、Thread のメタ情報も変わらない。

# Assumptions

- キーの名前と値の意味は検査されない。値が正しいかは、書く側が守る。#2281 がこの前提を置いた。
- Thread は worktree に付き、人や別の workflow も同じ Thread に書く。このため、ある workflow の宣言を Thread に当てることはしない。#2281 がこの前提を置いた。

# Invariants

- メタ情報を書く操作は、Thread の作成と Comment の追記の 2 つだけである。範囲は、メタ情報を変える操作の全部である。理由は、いつ誰がどの値に変えたかを、Thread の履歴から読めるようにするためである。#2281 が決めた。

# Risks

なし
