## B-001: 再起動で戻って表示されたタブに Terminal が出る

GIVEN 同じ会話で再開できる、止まった Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN その Session が同じ会話で再開し、タブに Terminal が出る
AND Terminal に、前のやり取りが出る
AND 開発者は、その Terminal に入力できる

## B-002: タブを切り替えると Terminal が出る

GIVEN 同じ会話で再開できる、止まった Session のタブが、pane の選択中でないタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブに切り替える
THEN そのタブに Terminal が出る
AND Terminal に、前のやり取りが出る

## B-003: worktree を選んで出たタブに Terminal が出る

GIVEN 開発者が選んでいない worktree のタブ配置に、同じ会話で再開できる、止まった Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者がその worktree を選び、そのタブが表示される
THEN その Session が同じ会話で再開し、タブに Terminal が出る

## B-005: 同じ会話で再開できない Session に、新しい attempt ができる

GIVEN workflow の実行木の、止まった Session があり、開発者が Node 面でその Session を選ぶと新しい attempt ができる状態である
AND たとえば、その Session に provider の会話が記録されておらず、実行木が進んでいて、その Node が完了しておらず、その Session が動く worktree が在る
AND その Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN 開発者が Node 面でその Session を選んだときと同じく、新しい attempt ができ、Session は新しい会話で始まる
AND その Session に、facet の指示、入力の値、提出の手順が届く
AND 同じ pane に、新しい attempt の Session のタブが表示され、そのタブに Terminal が出て、開発者は入力できる
AND 新しい attempt の Session のタブが Terminal が出るまでに出す表示は、動いている Session のタブが Terminal が出るまでに出す表示と同じである
AND 元の Session のタブは、新しい attempt の Session のタブが表示されたときに閉じ、それより前には閉じない

## B-006: 止まった Session のタブの表示は、動いている Session のタブと同じである

GIVEN 同じ会話で再開できる、止まった Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN そのタブが Terminal が出るまでに出す表示は、動いている Session のタブが、表示されてから Terminal が出るまでに出す表示と同じである
AND そのタブは「Sessionは停止しています」と表示しない
AND そのタブに Terminal が出る

## B-007: Node 面で選んだときの表示も、動いている Session と同じである

GIVEN 同じ会話で再開できる、止まった Session があり、その Session のタブは開いていない
WHEN 開発者が Node 面でその Session を選ぶ
THEN 開いたタブが Terminal が出るまでに出す表示は、動いている Session を Node 面で選んで開いたタブが Terminal が出るまでに出す表示と同じである
AND タブは「Sessionは停止しています」と表示しない
AND タブに Terminal が出る

## B-008: 再開が受け付けられないとき、タブが問題と理由を表示する

GIVEN workflow の実行木の、止まった Session があり、開発者が Node 面でその Session を選ぶと、worktree が無いことを理由に再開が受け付けられない状態である
AND たとえば、その Session が `worktree` を書かず、親か実行木の worktree で動いていて、その worktree が無くなっている
WHEN その Session のタブが表示される
THEN 新しい attempt はできない
AND タブは「Sessionを開けませんでした」と、会話を再開できないという理由を表示する
AND タブは「Sessionは停止しています」と表示しない
AND タブは、Terminal が出るまでの表示を出し続けない

## B-010: アーカイブされた Session のタブは再開しない

GIVEN アーカイブされた Session のタブがある
WHEN そのタブが表示される
THEN タブは「SessionはArchiveされています」と表示する
AND タブが表示されたことでは、その Session は再開しない

## B-011: Session を開けるかを判定できないとき、タブが問題と理由を表示する

GIVEN 開けるかを判定できない Session のタブがある
WHEN そのタブが表示される
THEN タブは「Sessionを開けませんでした」と、「Sessionを開けるか判定できません」という理由を表示する
AND タブは「開き直す」の操作を出す
AND タブが表示されたことでは、その Session は再開しない

## B-013: プロセスを起こせないとき、タブが問題と理由を表示する

GIVEN 同じ会話で再開できる、止まった Session があり、provider CLI を起動できない状態である
WHEN その Session のタブが表示される
THEN タブは「Sessionを開けませんでした」と、起動できなかった理由を表示する
AND タブは「Sessionは停止しています」と表示しない
AND タブは、Terminal が出るまでの表示を出し続けない

## B-014: 「開き直す」で、もう一度再開する

GIVEN 同じ会話で再開できる Session のタブが「Sessionを開けませんでした」と「開き直す」の操作を表示していて、その後、開発者が原因を取り除いている
WHEN 開発者が「開き直す」を押す
THEN タブは「Sessionを開けませんでした」の表示をやめ、Terminal が出るまで、動いている Session のタブが Terminal が出るまでに出す表示と同じ表示を出す
AND その Session がもう一度再開し、タブに Terminal が出る

## B-016: 問題を表示したタブは、自分からは再開をやり直さない

GIVEN タブが「Sessionを開けませんでした」と表示していて、そのタブが表示されたままである
WHEN 開発者が「開き直す」を押さず、Swift.app がサーバにつなぎ直すことも無いまま、時間が過ぎる
THEN タブは、Session の再開を始めない
AND Session が動き出すまで、タブは「Sessionを開けませんでした」の表示のままである

## B-017: 会話が記録されていない単独の Session は取り除かれる

GIVEN 開発者が Node 面で選ぶと取り除かれる、止まった単独の Session のタブがある
AND その Session は、provider の会話が記録されていない
WHEN そのタブが表示される
THEN 開発者が Node 面でその Session を選んだときと同じく、その Session は取り除かれ、Node 面から消える
AND その Session のタブは閉じる

## B-018: サーバにつなぎ直したとき、表示されているタブに Terminal が出る

GIVEN 同じ会話で再開できる Session のタブが表示されていて、Swift.app とサーバの接続が切れているあいだに、その Session が止まっている
WHEN Swift.app がサーバにつなぎ直す
THEN その Session が同じ会話で再開し、タブに Terminal が出る
AND タブは「Sessionは停止しています」と表示しない

## B-019: 問題を表示したタブは、サーバにつなぎ直すと、もう一度再開する

GIVEN 同じ会話で再開できる Session のタブが「Sessionを開けませんでした」と表示していて、その後、開発者が原因を取り除いている
WHEN Swift.app がサーバにつなぎ直す
THEN その Session がもう一度再開し、タブに Terminal が出る

## B-021: 「開き直す」でも再開できないとき、問題の表示がもう一度出る

GIVEN タブが「Sessionを開けませんでした」と「開き直す」の操作を表示していて、原因が残っている
WHEN 開発者が「開き直す」を押す
THEN タブは「Sessionを開けませんでした」と、その理由を、もう一度表示する

## B-022: 新しい attempt の Session のプロセスを起こせないとき、元の Session のタブが問題と理由を表示する

GIVEN workflow の実行木の、止まった Session があり、開発者が Node 面でその Session を選ぶと新しい attempt ができる状態である
AND たとえば、その Session に provider の会話が記録されておらず、実行木が進んでいて、その Node が完了しておらず、その Session が動く worktree が在る
AND 新しい attempt の Session のプロセスの起動が、サーバが自動でやり直しても失敗する状態である
AND その Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN 元の Session のタブは、サーバが起動をやり直しているあいだ、動いている Session のタブが Terminal が出るまでに出す表示を出す
AND 元の Session のタブは「Sessionを開けませんでした」と、起動できなかった理由と、「開き直す」の操作を表示する
AND 元の Session のタブは閉じない

## B-023: 再開の途中で判定できない状態を経ても、タブは Terminal が出るまでの表示を続ける

GIVEN 同じ会話で再開できる、止まった Session のタブが表示されて、再開が始まっている
WHEN 再開の結果が出る前に、Session を開けるかを判定できない状態を経る
THEN タブは「Sessionを開けませんでした」と表示せず、Terminal が出るまでの表示を続ける
AND 再開できると、タブに Terminal が出る

## B-024: 取り除かれる Session のタブは、閉じるまで Terminal が出るまでの表示を出す

GIVEN 開発者が Node 面で選ぶと取り除かれる、止まった単独の Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN タブが閉じるまでに出す表示は、動いている Session のタブが Terminal が出るまでに出す表示と同じである
AND タブは、閉じるまで、「Sessionは停止しています」とも「Sessionを開けませんでした」とも表示しない

## B-025: 新しい attempt の Session が用意されないとき、元の Session のタブが問題と理由を表示する

GIVEN workflow の実行木の、止まった Session があり、開発者が Node 面でその Session を選ぶと新しい attempt ができる状態である
AND たとえば、その Session に provider の会話が記録されておらず、実行木が進んでいて、その Node が完了しておらず、その Session が動く worktree が在る
AND 新しい attempt の Session の用意に失敗する状態である
AND その Session のタブが、pane の選択中のタブとして保存されている
WHEN 開発者が Swift.app を再起動し、そのタブが表示される
THEN 元の Session のタブは「Sessionを開けませんでした」と、その理由と、「開き直す」の操作を表示する
AND 元の Session のタブは閉じない

## B-026: 復元では、完了していない Node の Session のタブだけが開く

GIVEN アーカイブした workflow の実行木があり、完了した Session の Node と、完了していない Session の Node を持つ
WHEN 開発者がその実行木を復元する
THEN 完了していない Node の Session のタブが開く
AND 完了した Node の Session のタブは開かない

## B-027: 問題を表示した元の Session のタブは、同じ Node の新しい attempt の Session が起動すると、その Session のタブに替わる

GIVEN B-025 の結果として、元の Session のタブが「Sessionを開けませんでした」と表示している
AND 新しい attempt の Session の用意を妨げていた原因が、無くなっている
WHEN 開発者が workflow の操作でその Node をやり直す
THEN 元の Session のタブがあった pane に、やり直しでできた attempt の Session のタブが表示され、そのタブに Terminal が出て、開発者は入力できる
AND 元の Session のタブは、やり直しでできた attempt の Session のタブが表示されたときに閉じる

## B-028: 問題を表示したタブは、表示し直されると、もう一度再開する

GIVEN 同じ会話で再開できる Session のタブが「Sessionを開けませんでした」と表示していて、その後、開発者が原因を取り除いている
WHEN 開発者が、別のタブか別の worktree に切り替えてから、元のタブに戻る
THEN タブは「Sessionを開けませんでした」の表示をやめ、Terminal が出るまで、動いている Session のタブが Terminal が出るまでに出す表示と同じ表示を出す
AND その Session がもう一度再開し、タブに Terminal が出る

## B-029: プロセスを起こせなかった attempt の Session を Node 面で選ぶと、開いたタブが新しい attempt の Session のタブに替わる

GIVEN B-022 の結果として、元の Session のタブが「Sessionを開けませんでした」と表示している
AND 新しい attempt の Session のプロセスの起動を妨げていた原因が、無くなっている
WHEN 開発者が Node 面で、プロセスを起こせなかった attempt の Session を選ぶ
THEN その Session のタブが開き、動いている Session のタブが Terminal が出るまでに出す表示と同じ表示を出す
AND 新しい attempt ができ、選んで開いたタブがあった pane に、その attempt の Session のタブが表示され、そのタブに Terminal が出て、開発者は入力できる
AND 選んで開いたタブと、元の Session のタブは、新しい attempt の Session のタブが表示されたときに閉じる

## B-030: アーカイブされた Session のタブは、実行木が復元されると、問題と「開き直す」を表示する

GIVEN 同じ会話で再開できる、アーカイブされた Session のタブが「SessionはArchiveされています」と表示している
WHEN 開発者が、そのタブを表示したまま、その Session の実行木を復元し、復元の後も Session が止まっている
THEN タブは「Sessionを開けませんでした」と、タブが表示されたときに Session がアーカイブされていたという理由と、「開き直す」の操作を表示する
AND タブは、Terminal が出るまでの表示を出し続けない
AND 復元したことでは、その Session は再開しない
WHEN 開発者が「開き直す」を押す
THEN その Session が同じ会話で再開し、タブに Terminal が出る

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002, B-003, B-018 |
| R-003 | B-001, B-005, B-008, B-017 |
| R-004 | B-005, B-006, B-007, B-014, B-023, B-024 |
| R-005 | B-008, B-011, B-013, B-016 |
| R-006 | B-010, B-030 |
| R-008 | B-011, B-014, B-019, B-021, B-028 |
| R-009 | B-005, B-022, B-025, B-027, B-029 |
| R-010 | B-026 |
