## B-001: 辺で戻った `singleton` の Session は、Node の実行ごとに行が出る

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の 1 回目の Node の実行が完了している
WHEN 辺が P を指して、P が再び実行される
THEN Node の表に、P の行が 2 つ出る
AND 2 つの行は、同じ親の行の中に出る

## B-002: 親の Sequence が再び実行されたときの `singleton` の Session の行

GIVEN Sequence の辺で、Sequence S に戻る workflow 定義がある
AND S の children に、`lifetime: singleton` の Session P がある
AND S の 1 回目の実行が完了している
WHEN 辺が S を指して S が再び実行され、P が再び実行される
THEN Node の表に、S の行が 2 つ出る
AND P の行は、S の行それぞれの中に 1 つずつ出る

## B-003: 前の Node の実行の行からは Terminal が開かない

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN 利用者が、1 回目の P の行を開く
THEN Terminal は開かない

## B-004: 会話を持つ行から Terminal が開く

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN 利用者が、2 回目の P の行の Terminal を開く
THEN Terminal に、1 回目のやり取りに続けて、2 回目のやり取りが出る

## B-005: 完了した後も、会話を持つ行から Terminal が開く

GIVEN `lifetime: singleton` の Session P の Node の実行が 2 つあり、どちらも完了している
AND P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所が残っている
WHEN 利用者が、2 回目の P の行の Terminal を開く
THEN サーバが、同じ会話で P のプロセスを起こす
AND Terminal に、前のやり取りが出て、利用者は入力できる

## B-006: 実行木が完了した後も、会話を持つ行から Terminal が開く

GIVEN `lifetime: singleton` の Session P の Node の実行が 2 つある
AND 実行木が完了している
AND P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所が残っている
WHEN 利用者が、2 回目の P の行の Terminal を開く
THEN サーバが、同じ会話で P のプロセスを起こす

## B-007: 引き継ぐと、会話を持つ行が替わる

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND 利用者が、1 回目の P の行の Terminal を開ける
WHEN P が再び実行されて、2 回目の Node の実行が会話を引き継ぐ
THEN 利用者が 2 回目の P の行の Terminal を開くと、1 回目のやり取りを含む会話が出る
AND 1 回目の P の行を開いても、Terminal は開かない

## B-008: 引き継ぐ前は、前の Node の実行の行が会話を持つ

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P の 2 回目の Node の実行が始まっていて、会話をまだ引き継いでいない
AND P の provider の会話が記録されていて、P の作業場所が残っている
WHEN 利用者が、1 回目の P の行の Terminal を開く
THEN Terminal に、1 回目のやり取りが出る
AND 2 回目の P の行は、Session がまだ無い Session の行と同じに出る

## B-009: Session が利用者の答えを待つとき、黄になるのは会話を持つ行だけである

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN P が、利用者への質問で止まる
THEN 2 回目の P の行は、黄である
AND 1 回目の P の行は、緑である

## B-010: Session が動いているとき、青になるのは会話を持つ行だけである

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN P が、2 回目の入力で作業している
THEN 2 回目の P の行は、青である
AND 1 回目の P の行は、緑である

## B-011: 前の Node の実行の行は、子の行の色を受け取る

GIVEN `lifetime: singleton` と delegate を持つ Session P の 1 回目の Node の実行が完了している
AND 1 回目の P の行の中に、child の行がある
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN 1 回目の P の行の中の child の行が、黄になる
THEN 1 回目の P の行は、黄である

## B-012: Session の名前は、会話を持つ行にだけ出る

GIVEN `lifetime: singleton` の Session `plan` の 1 回目の Node の実行が完了している
AND `plan` が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN 利用者が、`plan` の Session に名前「計画」を付ける
THEN 2 回目の行は、「計画」の名前で出る
AND 1 回目の行は、`plan` の名前で出る

## B-013: 新しい会話で始まったとき、前の会話は前の行が持ち続ける

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P の provider の会話が記録されていない
WHEN P が再び実行されて、2 回目の Node の実行が新しい会話で始まる
THEN 2 回目の P の行の Terminal には、新しい会話が出る
AND 1 回目の P の行の Terminal には、新しい会話は出ない

## B-014: 前の Node の実行の行は、その実行の Artifact を出す

GIVEN `lifetime: singleton` の Session P が、1 回目の Node の実行で Artifact A1 を提出している
AND P が再び実行されて、2 回目の Node の実行で Artifact A2 を提出している
WHEN 利用者が、1 回目の P の行を選ぶ
THEN Node の詳細に、A1 が出る

## B-015: `transient` の Session の行は、それぞれの会話を持つ

GIVEN Sequence の辺で、`lifetime: transient` の Session P に戻る workflow 定義がある
AND P の 1 回目の Node の実行が完了している
AND 辺が P を指して、P が再び実行されている
WHEN 利用者が、1 回目の P の行の Terminal を開く
THEN Terminal に、1 回目の会話が出る
AND 2 回目のやり取りは出ない

## B-016: `lifetime` を書かない Session の行は、それぞれの会話を持つ

GIVEN Sequence の辺で、`lifetime` を書かない Session P に戻る workflow 定義がある
AND P の 1 回目の Node の実行が完了している
AND 辺が P を指して、P が再び実行されている
WHEN 利用者が、1 回目の P の行の Terminal を開く
THEN Terminal に、1 回目の会話が出る
AND 2 回目のやり取りは出ない

## B-017: Command の行は、今までどおり実行ごとに出る

GIVEN Sequence の辺で、Command C に戻る workflow 定義がある
AND C の 1 回目の Node の実行が完了している
WHEN 辺が C を指して、C が再び実行される
THEN Node の表に、C の行が 2 つ出る

## B-018: 再び実行された `singleton` の Session に、同じ会話で入力が届く

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所が残っている
WHEN 辺が P を指して、P が再び実行される
THEN 利用者が操作しなくても、P のプロセスが起動する
AND 2 回目の P の行の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る

## B-019: Session がまだ無い、再び実行された Node の実行は Retry できる

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P の 2 回目の Node の実行が始まっていて、Session もプロセスも無い
AND P が使う作業場所が残っている
WHEN 利用者が、2 回目の P の行を Retry する
THEN 新しい attempt ができる

## B-020: 会話を持つ行を開くと、Session のタブに名前を付ける操作が出る

GIVEN `lifetime: singleton` の Session P の 1 回目の Node の実行が完了している
AND P が再び実行されて、2 回目の Node の実行が会話を引き継いでいる
WHEN 利用者が、Node の表で 2 回目の P の行を開く
THEN 開いた Session のタブのメニューに、名前を付ける操作が出る
AND 1 回目の P の行を開いても、Session のタブは開かず、名前を付ける操作は出ない

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
|---|---|
| R-001 | B-001, B-002 |
| R-002 | B-003, B-004 |
| R-003 | B-005, B-006 |
| R-004 | B-007, B-008 |
| R-005 | B-009, B-010, B-011 |
| R-006 | B-012, B-020 |
| R-007 | B-013 |
| R-008 | B-014 |
| R-009 | B-015, B-016, B-017 |
| R-010 | B-018, B-019 |
