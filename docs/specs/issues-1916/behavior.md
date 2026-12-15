## B-001: YAML の `lifetime` の読み込み

GIVEN `session:` のブロックの中に `lifetime: singleton` と書いた Session を持つ YAML の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN Error の Diagnostic が出ない

## B-002: Lua の `lifetime` の読み込み

GIVEN `r.session` の引数に `lifetime = "singleton"` と書いた Session を持つ Lua の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN Error の Diagnostic が出ない

## B-003: YAML の `lifetime` の不正な値

GIVEN `session:` のブロックの中に `lifetime: forever` と書いた Session を持つ YAML の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `lifetime` の値についての Error の Diagnostic が出る

## B-004: Lua の `lifetime` の不正な値

GIVEN `r.session` の引数に `lifetime = "forever"` と書いた Session を持つ Lua の workflow 定義がある
WHEN 利用者が、その workflow 定義を診断する
THEN `lifetime` の値についての Error の Diagnostic が出る

## B-005: `lifetime` を書かない Session に辺で戻る

GIVEN Sequence の辺で、`lifetime` を書かない Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目のやり取りを含まない新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## B-006: `transient` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: transient` の Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目のやり取りを含まない新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## B-007: `lifetime` を書かない Session のプロセスの停止

GIVEN `lifetime` を書かない Session P が動いている
WHEN P が提出し、P の Node が完了する
THEN P のプロセスが止まる

## B-008: `singleton` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る
AND facet の指示は、2 回目には届かない

## B-009: 親の Sequence が再び実行されたときの `singleton` の Session

GIVEN Sequence の辺で、Sequence S に戻る workflow 定義がある
AND S の children に、`lifetime: singleton` の Session P がある
AND S の 1 回目の実行が完了している
WHEN 辺が S を指して S が再び実行され、P が呼ばれる
THEN P の Terminal には、S の 1 回目の実行でのやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る

## B-010: `isolated` の `singleton` の Session の作業場所

GIVEN Sequence の辺で、`lifetime: singleton` と `worktree: isolated` を持つ Session P に戻る workflow 定義がある
AND P が、1 回目の呼び出しで、自分の worktree にファイルを作っている
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目の呼び出しと同じ worktree で動く
AND P は、1 回目に作ったファイルを読める

## B-011: `singleton` の Session のプロセスは Node の完了で止まらない

GIVEN `lifetime: singleton` の Session P が動いている
AND P の後に実行される Node が残っている
WHEN P が提出し、P の Node が完了する
THEN P のプロセスは止まらない

## B-012: 実行木の完了で `singleton` の Session のプロセスが止まる

GIVEN `lifetime: singleton` の Session P の Node が完了していて、P のプロセスが居る
WHEN 実行木が完了する
THEN P のプロセスが止まる

## B-013: 実行木のアーカイブで `singleton` の Session のプロセスが止まる

GIVEN `lifetime: singleton` の Session P の Node が完了していて、P のプロセスが居る
AND 実行木は完了していない
WHEN 利用者が、その実行木をアーカイブする
THEN P のプロセスが止まる

## B-014: プロセスが居る `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了していて、P のプロセスが居る
WHEN 辺が P を指して、P が再び呼ばれる
THEN 今回の入力の値と提出の手順は、居るプロセスに届く
AND P のプロセスは 1 つのままである

## B-015: プロセスが居ない `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND アプリの再起動により、P のプロセスが居ない
WHEN 辺が P を指して、P が再び呼ばれる
THEN 利用者が操作しなくても、P の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る

## B-016: provider の会話が記録されていない `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND P のプロセスが居らず、P の provider の会話が記録されていない
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、新しい会話で始まる
AND その会話に、facet の指示、入力の値、今回の呼び出しへの提出の手順が届く

## B-017: `singleton` の Session の起動のやり直し

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了していて、P の会話が残っている
AND P が再び呼ばれたときに、プロセスの起動が失敗する
WHEN サーバが、P の起動をやり直す
THEN P は、1 回目と同じ会話で起動する

## B-018: 2 回目の呼び出しでの提出

GIVEN `lifetime: singleton` の Session P が、1 回目の呼び出しで Artifact を提出している
AND P が再び呼ばれて、2 回目の呼び出しが実行中である
WHEN P が、2 回目の呼び出しへの提出の手順どおりに、別の Artifact を提出する
THEN 2 回目の呼び出しの Node が完了し、実行木が次の Node へ進む
AND 1 回目の呼び出しの Artifact は、1 回目に提出されたもののままである

## B-019: 2 回目の呼び出しで提出せずに応答を終える

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND P が再び呼ばれて、2 回目の呼び出しが実行中である
WHEN P が、提出せずに応答を終える
THEN 2 回目の呼び出しの行が、介入待ちとして出る

## B-020: 呼び出しごとの行と Terminal

GIVEN `lifetime: singleton` の Session P が 2 回呼ばれている
WHEN 利用者が、Node の表で、1 回目の呼び出しの行の Terminal と、2 回目の呼び出しの行の Terminal を順に開く
THEN Node の表に、P の行が呼び出しごとに 2 つ出ている
AND どちらの Terminal にも、1 回目と 2 回目のやり取りを含む同じ会話が出る

## B-021: プロセスが居ないときに、前の呼び出しの行の Terminal を開く

GIVEN `lifetime: singleton` の Session P が 2 回呼ばれていて、2 回目の呼び出しが実行中である
AND アプリの再起動により、P のプロセスが居ない
WHEN 利用者が、1 回目の呼び出しの行の Terminal を開く
THEN Terminal に、1 回目と 2 回目のやり取りを含む会話が出る
AND P のプロセスが 1 つ起動する
AND 利用者が、続けて 2 回目の呼び出しの行の Terminal を開いても、P のプロセスは 1 つのままである

## B-022: サーバが再開する `singleton` の Session の model と権限

GIVEN `lifetime: singleton`、`model: M`、`permission: bypass` を持つ Session P の 1 回目の呼び出しが完了している
AND P のプロセスが居ない
WHEN 辺が P を指して、P が再び呼ばれる
THEN P の provider は、model M で動く
AND P の provider は、確認を求めずにツールを使う

## B-023: 利用者が Terminal を開いた `singleton` の Session の model と権限

GIVEN `lifetime: singleton`、`model: M`、`permission: bypass` を持つ Session P の呼び出しが実行中である
AND P のプロセスが居ない
WHEN 利用者が、P の行の Terminal を開く
THEN P の provider は、model M で動く
AND P の provider は、確認を求めずにツールを使う

## B-024: 利用者が Terminal を開いた `lifetime` を書かない Session の model と権限

GIVEN `lifetime` を書かず、`model: M`、`permission: bypass` を持つ Session P の呼び出しが実行中である
AND P のプロセスが居らず、P の会話と作業場所が残っている
WHEN 利用者が、P の行の Terminal を開く
THEN P は、同じ会話で再開する
AND P の provider は、model M で動く
AND P の provider は、確認を求めずにツールを使う

## B-025: `items` のある Fanout の下の `singleton` の Session

GIVEN `items` に 2 件の要素を持つ Fanout F と、その child の `lifetime: singleton` の Session C がある
WHEN F が実行される
THEN item ごとの C は、互いに別の会話で動く

## B-026: 再び実行された Fanout の下の `singleton` の Session

GIVEN Sequence の辺で、`items` のある Fanout F に戻る workflow 定義がある
AND F の child が、`lifetime: singleton` の Session C である
AND F の 1 回目の実行が完了している
WHEN 辺が F を指して、F が再び実行される
THEN 2 回目の実行の下の C は、item ごとに、1 回目のやり取りを含まない新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## B-027: delegate を使う workflow 定義

GIVEN `completion` に delegate を持ち、`lifetime` を書かない Session P の workflow 定義がある
WHEN P の提出が delegate の条件に当たり、child が実行されて完了する
THEN child の結果が、P の同じ会話に届く
AND P が、delegate の条件に当たらない提出をすると、P の Node が完了する

## B-028: Resume の操作が出ない

GIVEN プロセスが居ない Session P がある
WHEN 利用者が、Node の表の P の行と、P の Session のタブを見る
THEN どちらにも、Resume の操作が出ない

## B-029: サーバがプロセスを止めた Session の Terminal を開く

GIVEN `lifetime` を書かない Session P の Node が完了していて、P のプロセスが止まっている
WHEN 利用者が、P の行の Terminal を開く
THEN P の Terminal に、前のやり取りが出る
AND 利用者は、P に入力できる

## B-030: プロセスが終了した単独の Session の Terminal を開く

GIVEN 単独の Session Q で、利用者が Terminal から provider を終了している
WHEN 利用者が、Q の行の Terminal を開く
THEN Q の Terminal に、前のやり取りが出る
AND 利用者は、Q に入力できる

## B-031: サーバは、起動したときにプロセスを起こさない

GIVEN Session P の呼び出しが実行中である
WHEN 利用者が、アプリを再起動し、P の Terminal を開かない
THEN P のプロセスは起動しない

## B-032: プロセスが居ない Session に、delegate の child の結果を返す

GIVEN `completion` に delegate を持つ Session P が提出して応答を終え、child が実行中である
AND P のプロセスが終了している
WHEN child が完了する
THEN 利用者が操作しなくても、P の Terminal には、前のやり取りに続けて、child の結果が出る

## B-033: 動作中だった Session のプロセスが居なくなる

GIVEN Session P が応答の途中で、P の行が青である
WHEN アプリの再起動により、P のプロセスが居なくなる
THEN P の行は、黄になる
AND 利用者が P の Terminal を開いても、P が次に動くまで、P の行は黄のままである

## B-034: 動作中だった単独の Session のプロセスが居なくなる

GIVEN 単独の Session Q が応答の途中で、Q の行が青である
WHEN アプリの再起動により、Q のプロセスが居なくなる
THEN Q の行は、黄になる

## B-035: 止まっていた Session のプロセスが居なくなる

GIVEN 単独の Session Q が応答を終えていて、Q の行が緑である
WHEN アプリの再起動により、Q のプロセスが居なくなる
THEN Q の行は、緑のままである

## B-036: 回答を待っていた Session のプロセスが居なくなる

GIVEN Session P が利用者に問い合わせていて、P の行が黄である
WHEN アプリの再起動により、P のプロセスが居なくなる
THEN P の行は、黄のままである

## B-037: 同じ会話で再開できない Session の Terminal を開く

GIVEN `lifetime` を書かず、`worktree: isolated` を持つ Session P の呼び出しが実行中である
AND P のプロセスが居らず、P の worktree が無くなっている
WHEN 利用者が、P の行の Terminal を開く
THEN P の新しい attempt ができ、P は新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## B-038: 同じ会話で再開できない、完了した Session の Terminal を開く

GIVEN Session P の Node が完了している
AND P のプロセスが居らず、P の worktree が無くなっている
WHEN 利用者が、P の行の Terminal を開く
THEN P の Terminal に、会話を再開できないことが出る
AND P の新しい attempt はできない

## B-039: 今回の入力を受け付ける前にサーバが止まる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND 辺が P を指して P が再び呼ばれ、サーバが今回の入力を受け付ける前に、サーバが止まった
WHEN サーバが起動する
THEN 利用者が操作しなくても、P の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る

## B-040: worktree が無くなっている `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` と `worktree: isolated` を持つ Session P の 1 回目の呼び出しが完了している
AND P のプロセスが居らず、P の worktree が無くなっている
WHEN 辺が P を指して、P が再び呼ばれる
THEN P の今回の呼び出しの Node は完了せず、実行木は次の Node へ進まない
WHEN 利用者が、P の今回の呼び出しの行の Terminal を開く
THEN P の新しい attempt ができ、P は新しい worktree と新しい会話で始まる
AND その会話に、facet の指示、入力の値、今回の呼び出しへの提出の手順が届く

## B-041: 新しい会話で始まった後に、前の呼び出しの行の Terminal を開く

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND P の provider の会話が記録されておらず、P が再び呼ばれて、新しい会話で始まっている
WHEN 利用者が、1 回目の呼び出しの行の Terminal を開く
THEN Terminal に、2 回目の呼び出しの行と同じ、新しい会話が出る
AND P のプロセスは 1 つのままである

## B-042: 提出せずに応答を終えた後で提出する

GIVEN `lifetime: singleton` の Session P の呼び出しが実行中である
AND P が、提出せずに応答を終えて、その呼び出しの行が介入待ちとして出ている
WHEN P が、次の応答の途中で、提出の手順どおりに提出する
THEN P がその応答を終えるまで、その呼び出しの Node は完了しない
AND P がその応答を終えると、その呼び出しの Node が完了し、実行木が次の Node へ進む

## B-043: Session の起動に成功していない Node を Retry する

GIVEN Session P の Node が実行中である
AND P の Session の起動が一度も成功しておらず、P の行に Session が無い
WHEN 利用者が、P の行を Retry する
THEN P の新しい attempt ができる
AND 新しい attempt の Session は、新しい会話で始まり、facet の指示、入力の値、提出の手順が届く

## B-044: Session がある Node は Retry できない

GIVEN Session P の Node が実行中で、P の行に、サーバが今回の呼び出しのために用意したか引き継いだ Session がある
AND P のプロセスが居ない
WHEN 利用者が、Node の表の P の行を選ぶ
THEN Node の詳細に出る P の Retry は、押せない

## B-045: 前の呼び出しの Session が出ている行を Retry する

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了している
AND P の provider の会話が記録されておらず、P が再び呼ばれている
AND 2 回目の呼び出しの Session の起動が成功しておらず、2 回目の呼び出しの行の Terminal に、1 回目の呼び出しの Session が出ている
WHEN 利用者が、2 回目の呼び出しの行を Retry する
THEN 2 回目の呼び出しの新しい attempt ができる
AND 新しい attempt の Session は、新しい会話で始まり、facet の指示、入力の値、提出の手順が届く

## B-046: 親の worktree が無くなっている Session の Terminal を開く

GIVEN `worktree: isolated` の Sequence の中に、`worktree` を書かない Session P があり、P の呼び出しが実行中である
AND P の provider の会話が記録されている
AND P のプロセスが居らず、Sequence の worktree が無くなっている
WHEN 利用者が、P の行の Terminal を開く
THEN P の新しい attempt はできない
AND P の Terminal に、会話を再開できないことが出る
WHEN 利用者が、Sequence の worktree を戻してから、P の行の Terminal を開く
THEN P は、同じ会話で再開する

## B-047: 親の worktree が無くなっている Session を Retry する

GIVEN `worktree: isolated` の Sequence の中に、`worktree` を書かない Session P があり、P の Node が実行中である
AND P の Session の起動が一度も成功しておらず、Sequence の worktree が無くなっている
WHEN 利用者が、P の行を Retry する
THEN サーバは Retry を受け付けず、P の新しい attempt はできない

## B-048: Session を用意した後で起動に失敗した Node の Terminal を開く

GIVEN Session P の Node が実行中である
AND サーバが P の Session を用意した後で、プロセスの起動に失敗し、P の行に、その Session がある
WHEN 利用者が、Node の表の P の行を選ぶ
THEN Node の詳細に出る P の Retry は、押せない
WHEN 利用者が、P の行の Terminal を開く
THEN P の新しい attempt ができ、P は新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## 要件IDとBehavior IDの対応表
| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003, B-004 |
| R-003 | B-005, B-006, B-007 |
| R-004 | B-008, B-009 |
| R-005 | B-010, B-040 |
| R-006 | B-008 |
| R-007 | B-011, B-012, B-013 |
| R-008 | B-014, B-015 |
| R-009 | B-016, B-017 |
| R-010 | B-018, B-019 |
| R-011 | B-020, B-021, B-041 |
| R-012 | B-022, B-023, B-024 |
| R-013 | B-025, B-026 |
| R-014 | B-027 |
| R-015 | B-028 |
| R-016 | B-021, B-029, B-030 |
| R-017 | B-015, B-031, B-032 |
| R-018 | B-033, B-034, B-035, B-036 |
| R-019 | B-037, B-038, B-046, B-048 |
| R-020 | B-039 |
| R-021 | B-042 |
| R-022 | B-043, B-044, B-045, B-047, B-048 |
