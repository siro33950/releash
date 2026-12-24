## B-001: 実行中に facet を編集する

GIVEN 同じ facet を参照する Session が 2 つ順に並ぶ workflow の実行が始まっている
AND 2 つ目の Session は、まだ 1 回も呼ばれていない
WHEN 利用者が、その facet のファイルの本文を書き換え、実行が 2 つ目の Session を新しい会話で起動する
THEN 2 つ目の Session に、開始時の本文から組み立てた facet の指示が届く

## B-002: 実行中に facet を改名、削除する

GIVEN facet を参照する Session が 2 つ順に並ぶ workflow の実行が始まっている
AND 2 つ目の Session は、まだ 1 回も呼ばれていない
WHEN 利用者が、その実行の定義が参照する facet のファイルを改名するか削除し、実行が 2 つ目の Session を新しい会話で起動する
THEN 2 つ目の Session が起動し、開始時の本文から組み立てた facet の指示が届く
AND 2 つ目の Session の Node は、起動の失敗にならない

## B-003: 実行中に builtin の facet が変わる

GIVEN builtin の facet を参照する workflow の実行が始まっている
AND まだ 1 回も呼ばれていない Session がある
WHEN builtin の facet の本文が変わり、実行がその Session を新しい会話で起動する
THEN その Session に、開始時の本文から組み立てた facet の指示が届く

## B-004: やり直した Session

GIVEN 実行が始まった後に、利用者が、その実行の定義が参照する facet の本文を書き換えた
WHEN その実行の Session の Node に新しい attempt ができ、Session が新しい会話で始まる
THEN その Session に、開始時の本文から組み立てた facet の指示が届く

## B-005: 新しい会話で始まり直す `singleton` の Session

GIVEN 実行の `singleton` の Session が 1 回呼ばれた後に、利用者が、その Session が参照する facet の本文を書き換えた
AND その Session に、再開できる会話が残っていない
WHEN その Session が再び呼ばれ、新しい会話で始まる
THEN その Session に、開始時の本文から組み立てた facet の指示が届く

## B-006: サーバの再起動の後

GIVEN 実行が始まった後に、利用者が、その実行の定義が参照する facet の本文を書き換えた
AND まだ 1 回も呼ばれていない Session がある
WHEN 利用者がサーバを再起動し、実行がその Session を新しい会話で起動する
THEN その Session に、開始時の本文から組み立てた facet の指示が届く

## B-007: アーカイブからの復元の後

GIVEN まだ 1 回も呼ばれていない Session がある、終わっていない実行がある
AND 利用者が、その実行をアーカイブした後に、その実行の定義が参照する facet の本文を書き換えた
WHEN 利用者がその実行を復元し、実行がその Session を新しい会話で起動する
THEN その Session に、開始時の本文から組み立てた facet の指示が届く

## B-008: 編集の後に始めた実行

GIVEN 実行 A が始まっていて、facet を参照する、まだ 1 回も呼ばれていない Session がある
AND 利用者が、その facet の本文を書き換えた
WHEN 利用者が同じ workflow で実行 B を始め、実行 A と実行 B が、それぞれ、その facet を参照する Session を新しい会話で起動する
THEN 実行 B の Session に、編集後の本文から組み立てた facet の指示が届く
AND 実行 A の Session に、編集の前の本文から組み立てた facet の指示が届く

## B-009: この変更の前に始めた、facet を参照する実行

GIVEN この変更の前に始めた、facet を参照する workflow の、終わっていない実行がある
WHEN 利用者が、今の版のサーバを起動し、その実行が属する worktree の Node の表を開く
THEN その実行は、読み込めない実行の行として、理由とともに出る
AND その実行の続きは進まない
AND 利用者は、その行からアーカイブを選べる

## B-010: 読み込めない実行木と並ぶ、ほかの実行

GIVEN この変更の前に始めた、facet を参照する workflow の、終わっていない実行がある
AND 同じ worktree に、今の版のサーバで始めた、終わっていない実行がある
WHEN 利用者が、今の版のサーバを再起動し、その worktree の Node の表を開く
THEN 今の版のサーバで始めた実行は、Node の表に出て、続きが進む

## B-011: この変更の前に始めた、facet を参照しない実行

GIVEN この変更の前に始めた単独の Session がある
AND この変更の前に始めた、Command だけの workflow の、終わっていない実行がある
WHEN 利用者が、今の版のサーバを起動し、それらが属する worktree の Node の表を開く
THEN どちらも、読み込めない実行の行にならず、この変更の前と同じに出る
AND Command だけの workflow の実行は、続きが進む

## B-012: 開始時の本文が大きすぎる実行

GIVEN 定義が参照する facet の本文の合計が 16 MiB を超えている
WHEN 利用者が、その workflow で実行を始める
THEN 実行は始まらず、利用者は容量の超過の失敗を受け取る
AND その実行の記録は残らない

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-004, B-005 |
| R-002 | B-001, B-002, B-003 |
| R-003 | B-006 |
| R-004 | B-007 |
| R-005 | B-008 |
| R-006 | B-009 |
| R-007 | B-010 |
| R-008 | B-011 |
| R-009 | B-012 |
