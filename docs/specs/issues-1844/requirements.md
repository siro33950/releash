# Context

- `goal` は空だった。worktree のブランチが `feat/issues/1844` なので、入力文書を #1844 とした。
- 入力文書は [#1844「[08] 実行を始める時点で、その実行が使う facet を固定する」](https://github.com/siro33950/releash/issues/1844) である。
- #1844 は、[マイルストーン #91](https://github.com/siro33950/releash/milestone/91) の方針 11 を実現する。
- #1844 は、#1843（[07]）の後に入れる。#1843 は main に入っている（8bb8a7936）。
- #1844 は、#1686（[09]）の前に入れる。#1686 は、facet を探す場所を変える。
- マイルストーン #91 の方針 20 は、過去の記録との互換を持たないと定めている。
- 読み込めない実行木の表示と操作は、`docs/specs/issues-1914/requirements.md` が定めている。この文書の「読み込めない実行木」と「読み込めない実行の行」は、その文書の語である。
- この文書の「実行」は、利用者が workflow を名前で選んで始めた実行木を指す。利用者が workflow を使わずに起動した Session は、「単独の Session」と呼ぶ。
- この文書の「facet の本文」は、facet のファイルの中身を指す。
- この文書の「開始時の本文」は、利用者が実行を始めたときに、サーバがその実行の定義の参照先として読んだ facet の本文を指す。
- この文書の「facet の指示」は、Releash が Session に送る指示のうち、定義の `facets` に書いた facet から組み立てた部分を指す。
- この文書の「新しい会話で始まる Session」は、前の呼び出しの会話を引き継がずに起動する Session を指す。`transient` の Session の呼び出し、`singleton` の Session の最初の呼び出し、再開できる会話が残っていない `singleton` の Session の呼び直しが、これに当たる。
- Releash は、新しい会話で始まる Session に facet の指示を送る。前の呼び出しの会話を引き継ぐ Session には、今回の入力と提出の手順だけを送る（`docs/glossary/DOMAIN.md` 126 行）。
- この文書の「この変更の前に始めた実行」は、facet の本文を記録しない版のサーバで始めた実行を指す。

# Outcome

対象者は、workflow の実行中に facet を編集する利用者と、実行中にアプリを更新する利用者である。

現在は、実行中に facet のファイルを編集すると、その実行が次に起動する Session から、編集後の本文が届く。
同じ実行の中で、先に起動した Session と後から起動した Session が、違う本文で動く。
facet を改名するか削除すると、その facet を参照していない Session の起動も失敗する。
builtin の facet はアプリに同梱したファイルから読むので、アプリの更新でも同じことが起こりうる。

変更後は、実行は、開始時の本文で最後まで進む。
利用者は、実行中でも facet を編集、改名、削除できる。
その変更は、次に始める実行から反映される。

# Current Behavior

2026-12-24 に、main の 18783b9c7 のコードと文書を読んで確認した。
サーバを起動して再現することはしていない。

この節は、`server/src` の下の file を、`server/src` からの相対パスで書く。ほかの file はリポジトリの直下からのパスで書く。

## 実行の開始

- 利用者が実行を始めると、サーバは、選ばれた定義と、その定義が参照する facet をすべて読み、本文を検査する（`usecase/workflow/command/start_execution.rs` 82 行から 93 行）。検査に通らないと、何も記録せずに失敗する。
- 開始の事実が持つのは、worktree、依頼文、workflow の名前、定義などである（`domain/workflow/value_objects/node_fact.rs` 346 行から 358 行）。定義の Session が facet について持つのは、パスだけである（`domain/workflow/value_objects/definition.rs` 374 行から 378 行）。
- サーバは、開始のときに読んだ本文を記録しない（`usecase/workflow/command/start_execution.rs` 106 行から 120 行）。
- 単独の Session の実行木は、開始の事実に、facet を参照しない 1 Node の定義を持つ（`domain/workflow/value_objects/node_fact.rs` 432 行から 443 行）。
- 開始の事実が実行木の完了の事実を含まないとき、サーバは、開始の事実を 1 行ずつ追記する（`adaptor/gateway/workflow/runtime_command_gateway.rs` 77 行から 92 行、`adaptor/gateway/workflow/fact_log.rs` 222 行から 250 行）。このとき、1 回の追記に適用する上限（4096 件、16 MiB）は、開始の事実の合計には適用されない。Fanout の `items` が多く、開始の事実が 4096 件を超える定義でも、実行を始められる。
- 開始の事実の追記が途中で失敗すると、サーバは実行を始める操作の失敗を返す。それまでに追記した事実は残る（`adaptor/gateway/workflow/fact_log.rs` 243 行から 248 行）。開始の事実が実行木の完了の事実を含むとき（root の定義が、`items` が空の Fanout である場合など）は、サーバは全部を 1 回の追記で記録し、失敗すると何も残らない（同じ file の 229 行から 242 行）。この追記には、上限（4096 件、16 MiB）が適用される（`adaptor/gateway/local_event_store/store.rs` 919 行から 934 行）。開始の事実の合計が上限を超えると、サーバは、何も記録せずに、容量の超過の失敗を返す。
- 開始の事実の一部が残った実行木は、サーバの再起動の後に、起動時の実行木の続きの対象になる（`usecase/workflow/startup.rs` 31 行から 61 行、`usecase/workflow/execution_progress/tree.rs` 31 行から 47 行）。続きの事実は 1 回の追記にまとめて記録するので、上限（4096 件、16 MiB）を超える続きは記録できず、その実行木は進まない。
- 実行を進めるときの事実は、1 回の追記にまとめて記録し、この上限を適用する（`adaptor/gateway/workflow/runtime_command_gateway.rs` 151 行から 170 行、`adaptor/gateway/local_event_store/store.rs` 926 行から 934 行）。

## Session の起動

- サーバは、新しい会話で始まる Session を起動する処理のたびに、facet をファイルから読む（`usecase/workflow/execution_progress/node_start.rs` 136 行から 148 行、`usecase/workflow/facet.rs` 55 行から 63 行）。前に読んだ内容は使わない（`usecase/workflow/facet.rs` 18 行から 34 行、`adaptor/gateway/workflow/facet_repository.rs` 46 行から 69 行）。
- 新しい会話で始まる Session を起動する処理は、次の 4 つの場面で、同じ経路を通る。
  - 事実を追記した後の、Node の起動（`usecase/workflow/execution_progress/after_commit.rs` 59 行から 61 行）。
  - 起動に失敗した Node の、起動の再試行（`usecase/workflow/execution_progress/startup_retry.rs` 50 行から 57 行）。
  - サーバの起動時の、実行木の続き（`usecase/workflow/startup.rs` 59 行から 61 行、`usecase/workflow/execution_progress/tree.rs` 31 行から 47 行）。
  - アーカイブした実行木の復元の後の、実行木の続き（`usecase/workflow/execution_archive.rs` 151 行から 156 行）。
- `singleton` の Session が再び呼ばれ、再開できる会話が残っていないときも、Session は新しい会話で始まり、同じ経路で facet を読む（`domain/workflow/entities/workflow_execution/progress.rs` 818 行から 823 行、`usecase/workflow/execution_progress/node_start.rs` 123 行から 125 行）。
- 前の呼び出しの会話を引き継ぐ Session に渡す指示は、facet の本文を使わない（`domain/workflow/entities/workflow_execution/progress.rs` 830 行から 854 行）。
- 読む対象は、定義のすべての Session が参照する facet である（`domain/workflow/services/facet_loading.rs` 58 行から 69 行）。サーバは、読んだ本文を、参照する Node の入力と照らして検査する（同じ file の 340 行から 378 行）。
- facet を 1 つでも読めないか、本文が 1 つでも検査に通らないと、起動の処理が失敗を返す（`usecase/workflow/execution_progress/node_start.rs` 139 行から 144 行）。同じ処理で起動するはずだった Session と Command は、どれも起動しない。Session の準備は 164 行から、Command の起動は 243 行からで、どちらも失敗を返す行より後にある。
- 事実を追記した後の起動でこの失敗が起きると、サーバは、進んでいる NodeExecution のうち最後に始まったものの失敗として記録する（`usecase/workflow/execution_progress/after_commit.rs` 59 行から 78 行、`domain/workflow/entities/workflow_execution/runtime_failure.rs` 24 行から 39 行）。
- サーバの起動時の続きでこの失敗が起きると、サーバは、失敗を `workflow_recovery` の key で記録して再試行する（`usecase/workflow/startup.rs` 31 行から 49 行、`usecase/retry.rs` 31 行から 45 行）。実行木には事実を追記しない。
- facet のファイルは、利用者の定義ディレクトリ、builtin の順に探す（`docs/glossary/WORKFLOW.md` 35 行）。アプリの中のサーバは、builtin を、アプリに同梱した `Contents/Resources/workflows` から読む（`AGENTS.md` の「構成で押さえる点」）。

## 読み込めない実行木

- 終わっていない実行木は、開始の事実の定義を今の版で読めないと、読み込めない実行木になる（`adaptor/gateway/workflow/fact_log.rs` 446 行から 454 行、`domain/workflow/value_objects/unreadable_reason.rs` 10 行から 12 行）。
- 完了した実行木は、開始の事実の定義を今の版で読めなくても、定義を除いて復元される（`adaptor/gateway/workflow/fact_log.rs` 437 行から 444 行、`adaptor/gateway/workflow/stored_definition.rs` 126 行から 149 行）。

## 文書

- `docs/glossary/WORKFLOW.md` の「facet の参照」（31 行から 38 行）は、facet を探す順を定めている。実行がどの時点の本文を使うかは、書いていない。
- `docs/glossary/DOMAIN.md` の 126 行は、会話を引き継ぐ Session に、初回だけ facet の指示を送ると定めている。どの時点の本文を使うかは、書いていない。

## 確認していないこと

- サーバを起動し、実行中に facet を編集して、次の Session に届く指示を見ること。
- アプリの更新で builtin の facet の本文が変わること。`AGENTS.md` の記述から、起こりうると読んだ。
- Workspace の一覧などの読み取りが、開始の事実の定義をどこまで読むか。

# Scope / Non-goals

## Scope

- 実行が起動する Session に届く facet の指示が、どの時点の本文から組み立てられるか。
- 実行中に facet のファイルが変わったときの、その実行の進行。
- この変更の前に始めた実行の、表示と進行。
- 開始時の本文が大きすぎて記録できない workflow の、開始の失敗。
- `docs/glossary/WORKFLOW.md` と `docs/glossary/DOMAIN.md` への、この規則の追加。

## Non-goals

- この変更の前に始めた、facet を参照する workflow の実行を、続行できるようにすること。
- facet を探す場所の変更。#1686 が扱う。
- 開始の事実の追記が途中で失敗した実行木の扱いを変えること。追記した事実は残り、その実行木は、サーバの再起動の後に、起動時の実行木の続きの対象になる。変わる点は「Risks」に書く。

# Requirements

- R-001: 実行が起動する、新しい会話で始まる Session には、開始時の本文から組み立てた facet の指示が届く。Session が新しい会話で始まるきっかけが、Node の最初の呼び出し、起動の再試行、利用者の Retry、利用者が Terminal を開いてできた新しい attempt、再開できる会話が残っていない `singleton` の Session の呼び直しのどれであっても、同じである。
- R-002: 利用者が実行を始めた後に facet のファイルを編集、改名、削除しても、その実行は、そのことで失敗しない。その実行がその後に起動する、新しい会話で始まる Session には、開始時の本文から組み立てた facet の指示が届く。利用者の定義ディレクトリの facet でも、builtin の facet でも同じである。
- R-003: サーバを再起動した後も、その実行が起動する、新しい会話で始まる Session には、開始時の本文から組み立てた facet の指示が届く。
- R-004: アーカイブした実行を復元した後も、その実行が起動する、新しい会話で始まる Session には、開始時の本文から組み立てた facet の指示が届く。
- R-005: 利用者が facet を編集した後に始めた実行は、編集後の本文を使う。編集の前に始めて進んでいる実行は、編集の前の本文を使い続ける。
- R-006: この変更の前に始めた、facet を参照する workflow の実行のうち、終わっていないものは、今の版のサーバで、読み込めない実行木になる。サーバは、その実行の続きを進めない。その実行は、`docs/specs/issues-1914/requirements.md` が定めるとおり、読み込めない実行の行として理由とともに出て、利用者はその行からアーカイブを選べる。
- R-007: R-006 の読み込めない実行木があっても、ほかの実行の表示と進行は止まらない。
- R-008: この変更の前に始めた単独の Session と、この変更の前に始めた、facet を参照しない workflow の実行は、今の版のサーバで、読み込めない実行木にならない。この変更の前と同じに表示され、進む。
- R-009: 開始時の本文と、開始の事実の最初の 1 件（定義と依頼文を持つ、実行木の開始の事実）を合わせた大きさが、サーバの 1 回の書き込みの上限（16 MiB）を超えるとき、サーバは実行を始めない。サーバは、何も記録せずに、容量の超過の失敗（`RESOURCE_EXHAUSTED`）を返す。残りの開始の事実（Fanout が展開する子の開始など）は、この大きさに数えない。

# Assumptions

なし

# Invariants

- サーバが実行の記録に入れる facet の本文は、その実行の定義が参照する facet のものだけである。範囲は、実行を始める操作である。理由は、実行に要らない内容を保存しないためである（#1844 の「対応案」、`AGENTS.md` の「状態の所有者を明確にする」）。
- 開始時に記録する事実が多い workflow（Fanout の `items` が多い定義など）も、この変更の前と同じに始められる。開始の事実が実行木の完了の事実を含まないとき、サーバは、開始の事実の合計が 1 回の追記の上限（4096 件、16 MiB）を超えることを理由に、開始を拒否しない。完了の事実を含むとき（開始と同時に完了する実行木）は、この変更の前と同じに、1 回の追記の上限が適用される。数える対象は、最初の 1 件を除いた、残りの開始の事実である。範囲は、実行を始める操作である。実行を進めるときの追記の上限は変えない。サーバは、残りの開始の事実を、この変更の前と同じ規則で追記する。理由は、#1844 が、始められる workflow の範囲を変えることを求めていないためである（「Current Behavior」の「実行の開始」）。
- Workspace の一覧のように、facet の本文を使わない読み取りは、facet の本文を読まない。範囲は、サーバが実行木を読む処理である。理由は、要らない内容を読み取りのたびに運ばないためである（#1844 の「対応案」、`AGENTS.md` の「状態の所有者を明確にする」）。

# Risks

- 開始と同時に完了する実行木（root の定義が、`items` が空の Fanout である場合など）で、残る記録が変わる。サーバは、開始の事実の最初の 1 件と開始時の本文を先に記録する。残りの事実の記録に失敗すると、その 1 件と本文が残る。残りの事実が 1 回の追記の上限を超えて、容量の超過で失敗したときも同じである。この変更の前は、何も残らなかった。残った実行木は、サーバの再起動の後に、起動時の実行木の続きの対象になる。
