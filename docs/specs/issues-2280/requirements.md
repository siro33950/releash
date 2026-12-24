# Context

- 入力文書は [#2280「Worktree 作成の一覧で、GitHub Issue と Notion のタスクを全件から探して選べるようにする」](https://github.com/siro33950/releash/issues/2280) である。
- この開発の依頼文は空だった。作業ブランチの名前 `feat/issues/2280` から、入力文書を #2280 と判断した。
- #2280 の対応案のうち、一覧の操作は依頼者の追加指示に従い、「前へ」「次へ」でページを切り替える。
- Worktree 作成の画面と、Issue の検索、Label と Milestone の絞り込みは、[PR #2141](https://github.com/siro33950/releash/pull/2141) が作った。検索と絞り込みを変えても選択を保つことなど、#2280 が触れていない画面の挙動は、この PR の本文にある。
- Notion のタスクの一覧の届け方は、`docs/specs/issues-1977/requirements.md` が定めた。
- GitHub の検索は、並び順を指定しないと、作成日時の順に返さない。2026-12-24 に、このリポジトリで `gh` 2.103.3 を実行して確かめた。`gh issue list --state open --search "する in:title" --limit 12` は、#2257、#2263、#2231 の順に返した。検索語に `sort:created-desc` を足すと、#2281、#2280、#2263 の順に、番号の大きい順で返した。
- この文書の「Worktree 作成の画面」は、見出しが「新しいWorktree」のダイアログを指す。
- この文書の「作成元」は、Worktree 作成の画面で選ぶ Branch、GitHub Issue、Notion task の 3 つを指す。
- この文書の「一覧」は、作成元の下に並ぶ、Worktree を作る対象の行の並びを指す。
- この文書の「選択」は、利用者が一覧の行に付けたチェックを指す。
- 1 ページに表示するのは最大 100 件とする。

# Outcome

対象者は、Worktree 作成の画面で、GitHub Issue か Notion のタスクを選んで Worktree を作る開発者である。

今は、open の Issue が 100 件を超える Repository で、古い Issue が一覧に出ない。
出ない Issue は、タイトルや番号で検索しても、Label や Milestone で絞り込んでも見つからない。
出ない Issue にだけ付いた Label と Milestone は、絞り込みの選択肢にも出ない。
Notion のタスクも、一覧に出るのは先頭の 100 件までである。

変更後は、開発者が「前へ」「次へ」でページを切り替えて、最後の 1 件まで選べる。
Issue の検索と絞り込みは、一覧に表示済みかどうかにかかわらず、Repository の open の Issue 全体から探す。
Label と Milestone の選択肢は、一覧に表示済みの Issue に付いているかどうかにかかわらず出る。

# Current Behavior

2026-12-24 に、main の 18783b9c7 のコードを読み、このリポジトリ（`siro33950/releash`）の Issue に `gh` 2.103.3 を実行し、テストを実行して確かめた。
Notion のタスクが 100 件を超えるデータベースでの実行は、確かめていない。

## コードから読み取った挙動

### GitHub Issue

- サーバは、`gh issue list --state open --limit 100` で Issue を取得する（`server/src/adaptor/gateway/git_host/github.rs:122-143`）。取得した一覧を、Repository ごとに 30 秒保つ（`server/src/domain/git_host/value_objects/cache.rs:7`）。
- 検索と、Label と Milestone の絞り込みは、取得済みの一覧だけを対象にする（`server/src/usecase/git_host/git_host_usecase.rs:94-110`、`server/src/domain/git_host/value_objects/issue.rs:41-54`）。検索は、タイトルと `#番号` の文字列の部分一致で、大文字と小文字を区別しない（`issue.rs:51-53`、`server/src/domain/search_term.rs:13-15`）。
- Label と Milestone の選択肢は、取得済みの一覧に付いたものから作る（`issue.rs:64-84`、`git_host_usecase.rs:103`）。
- 画面に届く値は、Label と Milestone の選択肢、Issue の一覧、読み取りの失敗である。続きがあるかは含まない（`proto/client.proto:2104-2109`）。
- 画面は、Repository、Label、Milestone、検索語を指定して一覧を読む。件数は指定しない（`clients/macos/Sources/CreateWorktreeView.swift:313-318`）。

### Notion のタスク

- サーバは、検索語と絞り込みを Notion の API に渡し、指定された件数までタスクを取得する。続きがあるかを値に含めて画面に届ける（`server/src/usecase/notion/usecase.rs:234-268`、`proto/client.proto:1529-1532`）。
- 画面は、件数を 100 に固定して一覧を読む（`CreateWorktreeView.swift:319-327`）。届いたタスクを表示し、続きがあるかの値は読まない（`CreateWorktreeView.swift:236-238`）。`clients/macos/Sources` のうち、続きがあるかの値を読むのは `SessionHistoryView.swift:61` だけである。
- 絞り込みの選択肢は、タスクの一覧とは別に読む（`CreateWorktreeView.swift:123-138`）。

## `gh` を実行して確かめた挙動

- `gh issue list --state open --limit 1000 --json number,milestone,labels` は 141 件を返した。open の Issue は 141 件である。
- この 141 件を番号の大きい順に並べ、先頭の 100 件と残りの 41 件に分けた。Issue の番号は作成の順に付くので、先頭の 100 件は、`gh issue list --state open --limit 100` が返す新しい 100 件にあたる。残りの 41 件は、サーバが取得しない。
- 分けた 2 つの組で、付いている Milestone の集合と Label の集合を比べた。残りの 41 件にだけ付いた Milestone が 2 つ、Label が 1 つあった。Milestone は「05. workflow 定義の解決と検査を一本化し、delegate を会話の再利用に置き換える」と「07. 子プロセスの環境の組み立てを一本化する」、Label は `documentation` である。
- `gh api 'repos/{owner}/{repo}/milestones?state=all&per_page=100' --paginate` は 88 個の Milestone を返した。`state` が `open` のものが 13 個、`closed` のものが 75 個だった。`closed` のもののうち、`open_issues` が 1 以上のものは 0 個だった。`open_issues` は、open の Issue と open の Pull Request を合わせた数である。
- `gh label list --limit 1000 --json name` は 5 個の Label を返した。
- `gh issue list --state open --search "tmux in:title"` は 2 件を返し、`"tmu in:title"` は 0 件を返した。日本語でも、`"子プロセス in:title"` は 2 件を返し、`"子プロ in:title"` は 0 件を返した。
- `gh issue list --state open --search "2280 in:title"` は 0 件を返した。
- `gh issue list --state open --milestone "07. 子プロセスの環境の組み立てを一本化する"` は、返らない 41 件に含まれる #1846、#1773、#1772 を返した。
- `gh issue view 1977` は closed の Issue を返した。`gh issue view 2277` は Pull Request を返した。

## テストを実行して確かめた挙動

`server/tests/internal/adaptor_gateway_git_host_github.rs` に、テスト `test_issue一覧_openが100件を超えても最も古いissueが届く` を足して実行した。
このテストは、この文書を書いた時点でコミットしていない。

- テストは、`gh` の呼び出しを偽物に差し替える。偽物は、open の Issue が 101 件ある Repository として、新しい順に `--limit` の件数まで返す。
- テストは、今の Issue の取得を呼び、結果に最も古い #1 が含まれることを確かめる。
- 実行したコマンドは `cargo test -p releashd --test internal_integration issue一覧_openが100件を超えても` である。このテスト 1 本が走り、次の出力で失敗した。

```text
open の Issue 101 件のうち 100 件だけが届き、最も古い #1 が無い
```

# Scope / Non-goals

## Scope

- Worktree 作成の画面で、作成元が GitHub Issue のときの、一覧、検索、Label と Milestone の絞り込み、その選択肢。
- Worktree 作成の画面で、作成元が Notion task のときの、一覧の続きの表示。

## Non-goals

- Issue のタイトルの検索で、語の途中までの入力に一致させること。#2280 は、GitHub の検索に従うことで今の部分一致が失われる変化を受け入れた。

# Requirements

- R-001: 作成元が GitHub Issue のとき、利用者は「前へ」「次へ」でページを切り替える。利用者は、これを繰り返して、検索と絞り込みに合う open の Issue を、件数にかかわらず最後の 1 件まで表示して選択できる。
- R-002: 作成元が Notion task のとき、利用者は「前へ」「次へ」でページを切り替える。利用者は、これを繰り返して、検索と絞り込みに合うタスクを、件数にかかわらず最後の 1 件まで表示して選択できる。
- R-003: 移動先のページが届くまで、表示中の行と選択を残す。届いたら行を入れ替え、ほかのページの選択も保つ。検索条件や絞り込みを変えると先頭ページに戻る。作成元が GitHub Issue のときも、Notion task のときも同じである。
- R-004: 作成元が GitHub Issue のとき、一覧に出るのは open の Issue だけである。一覧は、検索と絞り込みの有無にかかわらず、作成日時の新しい順に並ぶ。
- R-005: Issue の検索欄に語を入力すると、Repository の open の Issue のうち、GitHub の検索でタイトルがその語に一致するものが一覧に出る。入力の前に一覧に表示していなかった Issue も出る。
- R-006: Label か Milestone の絞り込みを選ぶと、Repository の open の Issue のうち、選んだ Label が付いたもの、選んだ Milestone に属するものが一覧に出る。選ぶ前に一覧に表示していなかった Issue も出る。検索欄の入力、Label、Milestone のうち複数を指定したときは、指定したすべてに合う Issue が出る。
- R-007: Issue の検索欄の入力が、`#` に数字を続けたもの（例: `#1846`）か、数字だけ（例: `1846`）のとき、一覧には、その番号の open の Issue が出る。入力の前に一覧に表示していなかった Issue も出る。この入力では、タイトルの検索を行わない。その番号の open の Issue が無いとき、一覧は空になり、読み取りの失敗は表示されない。
- R-008: Label の選択肢には、Repository の Label がすべて出る。Milestone の選択肢には、Repository の open の Milestone がすべて出る。どちらも、一覧に表示済みの Issue に付いているかどうかにかかわらない。

# Assumptions

- Issue のタイトルの検索結果は、GitHub の検索に従う。語の途中までの入力（`tmux` に対する `tmu`）では、その Issue は一覧に出ない。#2280 がこの変化を受け入れた。

# Invariants

ページを移動するとき、画面は移動先の開始位置と件数を指定して購読する。サーバーはその位置から読み、指定したページだけを届ける。スクロールではページを切り替えない。

# Risks

- GitHub は、検索の回数を制限する。`gh api rate_limit` が返した上限は、検索が 1 分あたり 30 回、GraphQL と REST が 1 時間あたり 5000 だった。R-005 と R-006 の読み取りにどの上限が当たるか、利用者が検索欄に続けて入力したときに上限に収まるかは、確かめていない。上限を超えると、R-005 と R-006 の一覧が届かない。
- GitHub の検索が、作成や変更の直後の Issue を結果に含めるまでの時間は、確かめていない。含まれない間は、R-005 と R-006 の「すべて」を満たせない。
- Notion のタスクが 100 件を超えるデータベースで、101 件目以降が届くことは、確かめていない。サーバのコードを読んだだけである。
- ページを移動する間に検索結果が変わると、GitHub の検索結果でページの境界がずれることがある。
- GitHub の検索は、1 つの検索で返す結果を先頭の 1,000 件までに制限する。2026-12-24 に `gh api 'search/issues?q=repo:microsoft/vscode+is:issue+is:open&per_page=100&page=11'` を実行すると、HTTP 422 の `Only the first 1000 search results are available` が返った。1,001 件目以降は、作成日時の上限を指定した検索を重ねて取ることになる。GitHub の検索が返す作成日時は秒までである。2026-12-24 に `gh api 'search/issues?q=repo:microsoft/vscode+is:issue+is:open+created:<=2026-01-01T00:00:00Z&sort=created&order=desc&per_page=2'` を実行すると、`2025-12-31T18:02:11Z` と `2025-12-31T13:36:08Z` が返った。このため、検索と絞り込みに合う open の Issue のうち、同じ秒に作られたものが 1,000 件以上あり、その先にも合う Issue があるとき、先の Issue を取れず、R-001 の「最後の 1 件まで」を満たせない。同じ秒に作られた Issue が 1,000 件以上ある Repository があるかは、確かめていない。
