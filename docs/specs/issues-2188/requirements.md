# Context

- 入力文書は [#2188「Swift.app: 止まった Session のタブを開いても再開せず、再開中も『Sessionは停止しています』と表示する」](https://github.com/siro33950/releash/issues/2188) である。
- プロセスが居ない Session を再開する規則は、[#1916](https://github.com/siro33950/releash/issues/1916) の R-015 から R-019 にある。#1916 は main に入っている。要求は `docs/specs/issues-1916/requirements.md` にある。この文書で「#1916 の R-016」のように書いた項目は、その文書の項目を指す。
- Session のタブが閉じる時機は、[#2119](https://github.com/siro33950/releash/issues/2119) の要求にある。#2119 は main に入っている。要求は `docs/specs/issues-2119/requirements.md` にある。
- アーカイブした実行木を復元したときに Session のタブを開く処理は、[#2085](https://github.com/siro33950/releash/pull/2085) で入った。#2119 の要求は、この処理に触れていない。
- この文書の「プロセス」は、provider CLI のプロセスを指す。
- この文書の「止まった Session」は、アーカイブされておらず、プロセスが居ない Session を指す。「動いている Session」は、プロセスが居る Session を指す。
- この文書の「再開」は、止まった Session のプロセスが起きて、Session が動いている Session になることを指す。
- この文書の「タブが表示される」は、Session のタブが、開発者が選んでいる worktree のタブ配置の中で、pane の選択中のタブになることを指す。pane を分割しているときは、pane ごとに 1 つのタブが表示される。
- この文書の「Node 面で Session を選ぶ」は、開発者が Node 面の行から、その Session のタブを開くことを指す。

# Outcome

対象者は、Swift.app で Session を動かす開発者である。

今は、止まった Session のタブが表示されても、Terminal は出ない。
タブは「Sessionは停止しています」と表示し、開発者が取れる操作を出さない。
Terminal を出すには、開発者が Node 面でその Session を選び直す。
#2188 は、Node 面で選んだ後も、Terminal が出るまで、タブが「Sessionは停止しています」と表示すると報告している。
コードで確かめたのは、タブが、止まっているという状態を受け取っているあいだ、再開を求めた後でも、この表示を出すことである。
この表示が出ているあいだ、開発者は、待てばよいのか、問題が起きたのかを、タブから見分けられない。
また今は、アーカイブした実行木を復元すると、Node が完了して止まった Session のタブも開く。

変更後は、Session のタブが表示されると、Session が止まっていても、タブに Terminal が出る。
開発者から見た体験は、動いている Session のタブが表示されたときと同じである。
開発者は、Session が止まっていたかどうかを知らなくても、表示されたタブで作業に戻れる。
Terminal を出せない問題が起きたときは、タブが、起きた問題と、開発者が取れる操作を表示する。
アーカイブした実行木を復元したときに開くのは、完了していない Node の Session のタブだけである。

# Current Behavior

2026-12-20 に、`798cc1522`（release: v0.5.14）のコードを読んで確かめた。
アプリを起動して画面を見ることはしていない。
この節に書いた挙動は、コードから読み取ったものである。

## タブが表示されたときの挙動

- Session のタブは、サーバが配信する Session の状態を受け取り、その値で表示を切り替える。状態を受け取るまでは、読み込み中の印を表示する。動いている Session のタブも、止まった Session のタブも同じである。状態を受け取ると、プロセスが居れば Terminal を、止まっていれば「Sessionは停止しています」を、アーカイブされていれば「SessionはArchiveされています」を、プロセスが居るかを確かめられなければ「Sessionを開けるか判定できません」を表示する（`clients/macos/Sources/SessionTabPane.swift:17-28`）。
- Session のタブは、表示されても、サーバに再開を求めない。タブがサーバに対して行うのは、状態の購読だけである（`clients/macos/Sources/SessionTabPane.swift:30-44`）。
- Swift.app がサーバに再開を求めるのは、次の 2 つのときだけである。
  - 開発者が Node 面で Session を選んだとき（`clients/macos/Sources/AppModel.swift:812-822`）。
  - Session の起動を待っているタブに、起動した Session が届いたとき（`clients/macos/Sources/NodePane.swift:38-46`）。
- Session のタブの中に、Resume の操作は無い（`clients/macos/Sources/SessionTabPane.swift:12-53`）。#1916 の R-015 のとおりである。
- 中央のカラムは、選択していないタブの中身も作ったまま保つ（`clients/macos/Sources/PaneWorkspace.swift:37-41`）。保存されたタブ配置は、Session のタブを Session と結び付けたまま戻す（`clients/macos/Sources/PaneLayout.swift:50-62`）。

## 止まった Session のタブが残る場合

- サーバは、Session のプロセスの終了を記録したときに、その Session のタブを閉じる。Session の再開を記録したときに、その Session のタブを開く。Session に起きたことの記録のうち、タブ配置を変えるのは、この 2 つだけである（`server/src/domain/workspace_state/entities/workspace_state.rs:40-58`、`114-120`）。
- サーバは、このほかに、実行木をアーカイブしたときに、その実行木の Session のタブを閉じる。実行木を復元したときに、その実行木の Session のタブを開く（`server/src/domain/workspace_state/entities/workspace_state.rs:67-86`）。
- サーバは、Session を取り除いたときにも、その Session のタブを閉じる。タブを閉じるのに失敗したときは、警告を記録するだけで、Session は取り除かれたままになり、タブは残る（`server/src/usecase/agent_session/usecase.rs:343-360`、`424-432`、`server/src/usecase/workspace_state/session_tabs.rs:51-57`）。
- タブが閉じた後でも、開発者が Node 面でその Session を選ぶと、その Session のタブがもう一度開く（`clients/macos/Sources/AppModel.swift:812-822`）。このとき再開が受け付けられなければ、タブは開いたまま残る。
- サーバは、Session に起きたことの記録を保存した後で、タブ配置を変える。タブ配置を変えるのに失敗しても、警告を記録するだけで、Session の操作は失敗にしない（`server/src/usecase/agent_session/usecase.rs:391-421`）。
- サーバは、実行木を復元したとき、プロセスが居るかを見ずに、その実行木の行がいま使っている Session のタブを足す。過去の attempt の行は、対象から外す（`server/src/usecase/workflow/execution_archive.rs:143-155`、`server/src/usecase/workspace_state/session_tabs.rs:77-90`、`server/src/domain/workspace_state/entities/workspace_state.rs:67-77`）。
- コードからは、止まった Session のタブがタブ配置に在る経路が、次の 4 つ読める。どの経路で実際にタブが残るかを、アプリを動かして確かめることはしていない。#2188 は、Swift.app の再起動で戻ったタブが「Sessionは停止しています」のまま残ると報告している。この報告の事例が、どの経路に当たるかは、確かめていない。
  - プロセスの終了が記録されないままプロセスが居なくなり、Session が取り除かれず、実行木がアーカイブもされていないとき。タブを閉じるのがプロセスの終了の記録であること（上の `workspace_state.rs:40-58`、`114-120`）から、こう判断した。
  - プロセスの終了は記録されたが、タブ配置を変えるのに失敗したとき。
  - 実行木を復元して、止まった Session のタブが足されたとき。
  - タブが閉じた後に、開発者が Node 面でその Session を選んでタブを開き直し、再開できなかったとき。

## サーバが再開を求められたときの挙動

- サーバは、再開を求められると、プロセスが居るかを確かめた結果から、することを決める。プロセスが居れば、そのまま使う。止まった Session は、プロセスを起こす。アーカイブされた Session と、プロセスが居るかを確かめられない Session には、何もしない。provider の会話が記録されていない単独の Session は、取り除く（`server/src/domain/agent_session/aggregates/agent_session.rs:801-835`。呼び出し元は `server/src/usecase/agent_session/agent_session_lifecycle.rs:109-140`、`177-217`）。
- 取り除くのは、次の 4 つがそろった Session だけである。プロセスが居ないことを確かめられた。workflow が起こした Session でない。プロセスの終了もアーカイブも記録されていない。provider の会話が記録されていない（`server/src/domain/agent_session/aggregates/agent_session.rs:1126-1143`）。
- 止まった Session をだれが起こすかは、実行木が決める。読み込めた実行木は、自分で起こす。読み込めない実行木では、Session が自分で、同じ会話で起こす。このとき、新しい attempt はできない（`server/src/domain/workflow/entities/workflow_execution/mod.rs:2227-2240`。呼び出し元は `server/src/usecase/workflow/control_plane.rs:381-396`、`server/src/usecase/agent_session/agent_session_lifecycle.rs:121-135`、`142-170`）。
- 実行木は、自分で起こすとき、先に次の 4 つを確かめる。どれかが欠けると、再開の求めは失敗で返る（`server/src/domain/workflow/entities/workflow_execution/mod.rs:2227-2240`、`2249-2263`。呼び出し元は `server/src/usecase/workflow/control_plane.rs:385-401`）。
  - 実行木が見つかる。
  - その Session をいま使っている Node の実行が在る。
  - その Node の実行が Session のものであり、Session を接続している。
  - その Node の実行の作業場所が決まっている。
- 4 つがそろうと、実行木は次の順で決める（`server/src/domain/workflow/entities/workflow_execution/mod.rs:2293-2317`。呼び出し元は `server/src/usecase/workflow/control_plane.rs:402-428`）。
  - provider の会話の記録と作業場所があれば、同じ会話で起こす。
  - プロセスが居ないことを確かめられなければ、再開を受け付けない。
  - 作業場所が無く、その Session が自分の worktree を作り直さないなら、再開を受け付けない。親や実行木の worktree で動く Session が、これに当たる。
  - 実行木が進んでいて、その Node をやり直せるなら、新しい attempt にする。
  - どれにも当たらなければ、再開を受け付けない。
- 新しい attempt の Session のプロセスを起こせると、サーバは、その Session のタブを足す。足す先の pane を指定しないので、同じ Node の Session 未確定のタブが無ければ、タブは先頭の pane に入る（`server/src/usecase/agent_session/agent_session_launch.rs:918-939`、`server/src/domain/workspace_state/value_objects/pane_layout.rs:58-85`）。元の Session のタブは、元の Session のプロセスの終了を記録したときに閉じる。2 つがどの順で起きるかは、確かめていない。
- 新しい Session のプロセスを起こせなかったとき、サーバは、その Session の後始末をする（`server/src/usecase/agent_session/agent_session_launch.rs:898-907`、`1144-1177`、`server/src/usecase/agent_session/usecase.rs:343-361`）。単独の Session は、取り除く。workflow が起こした Session は、取り除く条件に当たらないので取り除かれず、プロセスの居ない Session として残る（`server/src/domain/agent_session/aggregates/agent_session.rs:1126-1143`）。Node の実行との接続も残る。どちらでも、その Session のタブは無い。タブを足すのは、プロセスを起こせた後である（`server/src/usecase/agent_session/agent_session_launch.rs:918-939`）。
- Session を用意した後でプロセスを起こせなかった Node は、workflow の操作ではやり直せない。開発者が Node 面でその Session を選ぶと、サーバは、会話の記録か作業場所が無いときの規則で、再開の仕方を決める（`docs/glossary/WORKFLOW.md` の「Sequence」）。Session を用意できなかった Node は、Session を接続していないので、workflow の操作でやり直せる。
- Session の起動に失敗した Node を、サーバは、新しい attempt を作りながら、間をおいて自動で起動し直す（`docs/glossary/WORKFLOW.md` の「Sequence」、`server/src/usecase/workflow/execution_progress/node_start.rs:34-46`、`server/src/usecase/workflow/execution_progress/startup_retry.rs:129-187`）。
- 同じ会話で起こす経路でプロセスを起こせなかったとき、サーバは、再開の求めに失敗を返す（`server/src/usecase/workflow/control_plane.rs:423-427`、`server/src/usecase/agent_session/agent_session_lifecycle.rs:297-306`）。
- 再開の求めが失敗で返ると、Swift.app は、その失敗の文言を赤い字でタブに表示する。表示の位置は、Session の状態の表示の上である（`clients/macos/Sources/SessionTabPane.swift:14-16`、`78-95`）。

## 再開の途中の表示

- サーバが配信する Session の状態は、アーカイブされているかと、プロセスが居るかを確かめた結果だけで決まる。値は、プロセスが居る、止まっている、確かめられない、アーカイブされている、の 4 つである。再開の途中を表す値は無い（`server/src/domain/agent_session/aggregates/agent_session.rs:356-362`、`767-776`）。
- タブは、止まっているの値を受け取っているあいだ、再開を求めた後でも「Sessionは停止しています」と表示する。タブの表示は、再開を求めたかどうかを見ない（`clients/macos/Sources/SessionTabPane.swift:17-28`）。
- #2188 は、再開が始まってからプロセスが立ち上がるまで、タブが「Sessionは停止しています」と表示すると報告している。この間に、サーバがどの値をどの順で配信するかは、確かめていない。プロセスが居るかを確かめた結果が、確かめられないを経るかも、確かめていない。

# Scope / Non-goals

## Scope

- Swift.app で、止まった Session のタブが表示されたときの、Session の再開と、タブの表示。
- Session のタブが Terminal を出せないときの、タブの表示と操作。
- アーカイブした実行木を復元したときに開く Session のタブ。

## Non-goals

- 表示されていないタブの Session を、止まったままにすること。表示されていないタブの Session がいつ再開するかは、この文書では定めない。

# Requirements

- R-001: 止まった Session のタブが表示されると、その Session が再開する。開発者が Node 面でその Session を選び直す操作は要らない。Swift.app の再起動でタブが戻って表示されたとき、開発者が worktree を選んでそのタブ配置が出たとき、開発者がタブを切り替えたとき、タブが表示されているあいだに Swift.app がサーバにつなぎ直したときの、どれでも同じである。再開の結果は R-003 が定める。同じ会話で再開できる Session では、タブに Terminal が出て、開発者は入力できる。Terminal を出せないときの表示は R-005 が定める。
- R-003: タブが表示されて始まる再開の結果は、開発者が Node 面でその Session を選んだときと同じである。同じ会話で再開できる Session は、同じ会話で再開し、Terminal に前のやり取りが出る。できない Session は、Node 面で選んだときと同じく、新しい attempt ができるか、再開が受け付けられないか、取り除かれる。どれになるかの条件は、今までどおりである。#1916 の R-016 と R-019 が定める結果は、変わらない。#1916 の R-019 の文と、今 Node 面で選んだときの結果が食い違う Session では、Node 面で選んだときの結果を採る。取り除かれた Session のタブは、今までどおり閉じる。
- R-004: 止まった Session のタブが表示されてから Terminal が出るまでの表示は、動いている Session のタブが表示されてから Terminal が出るまでの表示と同じである。開発者は、タブの表示から、Session が止まっていたかどうかを区別できない。この表示は、Terminal が出るか、R-005 の表示に替わるか、R-003 と R-009 のとおりにタブが閉じるまで続く。再開が始まってから結果が出るまでのあいだに、Session を開けるかを判定できない状態を経ても、タブはこの表示を続ける。開発者が Node 面で止まった Session を選んでタブが開いたときも、同じである。
- R-005: Session のタブは「Sessionは停止しています」と表示しない。Session のタブが Terminal を出せない問題が起きると、タブは「Sessionを開けませんでした」と、その理由を表示する。問題が起きたときとは、再開が受け付けられなかったとき、Session のプロセスを起こせなかったとき、Session を開けるかを判定できなかったときである。判定できなかったときとは、再開の結果が、判定できないだったときである。このとき、今までどおり、Session は再開せず、理由は「Sessionを開けるか判定できません」である。この表示は、Session が動き出すか、R-008 のとおりにもう一度再開が始まるまで続く。この表示が出ているあいだに、workflow がその Session を止めたとき、または動いていたその Session のプロセスが終わったときは、今までどおり（#2119 の R-001）、タブは閉じる。この表示が出ているタブは、表示されたままのあいだ、R-008 が挙げるときのほかには、Session の再開を始めない。
- R-006: アーカイブされた Session のタブは、今までどおり「SessionはArchiveされています」と表示する。このタブが表示されても、Session は再開しない。このタブが表示されているあいだに、開発者がその Session の実行木を復元し、復元の後も Session が止まっているときは、タブは R-005 の表示を出す。理由は、タブが表示されたときに、Session がアーカイブされていたことである。開発者が「開き直す」を押すと、R-008 のとおり、その Session が再開する。復元は、Session の再開を始めない。タブが表示された直後に開発者が復元したときは、タブが表示されて始まった再開が、復元の後の Session を再開して、タブに Terminal が出ることがある。この再開を始めたのは、タブの表示であり、復元ではない。復元した実行木の workflow が実行を続けて、Node の Session を起動するのは、今までどおりである。
- R-008: R-005 の表示が出ているタブは、「開き直す」の操作を出す。開発者が「開き直す」を押すと、その Session がもう一度再開する。Swift.app がサーバにつなぎ直したときも、その Session がもう一度再開する。R-005 の表示が出ていたタブが、表示されなくなってから、もう一度表示されたときも、R-001 のとおり、その Session がもう一度再開する。開発者がタブか worktree を切り替えて、元のタブに戻ったときが、これに当たる。もう一度再開が始まると、タブは R-005 の表示をやめ、R-004 の表示を出す。その後の結果と表示は、初めてタブが表示されて始まった再開と同じく、R-003、R-004、R-005、R-009 のとおりである。
- R-009: 再開で新しい attempt ができると、開発者が見ていたタブのあった pane に、新しい attempt の Session のタブが表示され、そのタブに Terminal が出て、開発者は入力できる。元の Session のタブは、新しい attempt の Session のタブが表示されたときに閉じ、それより前には閉じない。新しい attempt の Session のタブが表示されるまで、元の Session のタブは、R-004 の表示を出す。サーバが新しい attempt の起動を自動でやり直しているあいだも、同じである。新しい attempt の Session を起動できなかったときは、元の Session のタブが、R-005 の表示を出し、閉じない。新しい attempt の Session が用意されなかったときも、プロセスを起こせなかったときも、同じである。このタブで開発者が「開き直す」を押したときの結果は、R-003 のとおり、開発者が Node 面で元の Session を選んだときと同じである。新しい attempt の起動をやり直すことは、この文書では定めない。元の Session のタブが R-005 の表示を出しているあいだに、同じ Node の新しい attempt の Session が起動すると、元の Session のタブは、その Session のタブに替わる。新しい attempt の Session が用意されなかった後で、開発者が workflow の操作でその Node をやり直したときが、これに当たる。新しい attempt の Session を用意した後でプロセスを起こせなかった Node は、今までどおり、workflow の操作ではやり直せない。このとき、開発者が Node 面で、プロセスを起こせなかった attempt の Session を選び、新しい attempt の Session が起動すると、選んで開いたタブがその Session のタブに替わり、元の Session のタブは閉じる。タブが表示されて始まった再開でも、開発者が Node 面で Session を選んで始まった再開でも、同じである。
- R-010: アーカイブした実行木を復元すると、完了していない Node の Session のタブだけが開く。完了した Node の Session のタブは、復元では開かない。

# Assumptions

なし

# Invariants

なし

# Risks

なし
