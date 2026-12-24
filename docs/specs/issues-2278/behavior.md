## B-001: 会話が始まる前に異常終了した Session の Node の起動し直し

GIVEN 実行中の実行木に、未完了の Session Node がある
AND その Node の Session のプロセスが起動していて、Session に会話 ID が紐付いていない
WHEN そのプロセスが終了コード 1 で終わる
AND その後、実行木がアーカイブされず、利用者の操作でその Node に新しい attempt ができることもなく、起動し直しを待っているあいだにサーバが止まることもない
THEN 利用者が操作しなくても、その Node に新しい attempt ができる
AND 新しい attempt の Session のプロセスが起動する
AND 新しい attempt の Session に、Node の最初の指示が一度だけ届く

## B-002: 起動し直した Session が続けて異常終了したときの起動し直し

GIVEN 実行中の実行木の未完了の Session Node が、会話が始まる前の異常終了で、サーバに 1 回から 3 回、続けて起動し直されている
AND 最後に起動し直した attempt の Session に、会話 ID が紐付いていない
WHEN その Session のプロセスが、終了コード 1 で終わる
AND その後、実行木がアーカイブされず、利用者の操作でその Node に新しい attempt ができることもなく、起動し直しを待っているあいだにサーバが止まることもない
THEN 利用者が操作しなくても、その Node にもう一度新しい attempt ができ、その Session のプロセスが起動する

## B-003: アーカイブで止まった Session の Node

GIVEN 実行中の実行木に、未完了の Session Node がある
AND その Node の Session のプロセスが起動していて、Session に会話 ID が紐付いていない
WHEN 利用者が実行木をアーカイブし、Session のプロセスが止まる
THEN その Node に新しい attempt はできない

## B-004: 起動し直しを待っているあいだのアーカイブ

GIVEN 実行中の実行木の未完了の Session Node で、会話が始まる前の異常終了が起き、サーバが起動し直しを待っている
WHEN 利用者が実行木をアーカイブする
THEN 待機が終わる時刻を過ぎても、その Node に新しい attempt はできない

## B-005: 起動し直しを待っているあいだに利用者が開く Terminal

GIVEN 実行中の実行木の未完了の Session Node で、会話が始まる前の異常終了が起き、サーバが起動し直しを待っている
WHEN 利用者が、異常終了した Session の Terminal を開き、その Node に新しい attempt ができる
THEN 待機が終わる時刻を過ぎても、その Node に、それとは別の新しい attempt はできない
AND Node の最初の指示が届く Session は、利用者が Terminal を開いてできた attempt の Session だけである

## B-006: 会話 ID が紐付いた Session の異常終了

GIVEN 実行中の実行木に、未完了の Session Node がある
AND その Node の Session に、会話 ID が紐付いている
WHEN その Session のプロセスが終了コード 1 で終わる
THEN その Node に新しい attempt はできない

## B-007: 会話が始まる前に終了コード 0 で終わった Session

GIVEN 実行中の実行木に、未完了の Session Node がある
AND その Node の Session のプロセスが起動していて、Session に会話 ID が紐付いていない
WHEN そのプロセスが終了コード 0 で終わる
THEN その Node に新しい attempt はできない

## B-008: 異常終了が続いたときの起動し直しまでの待機

GIVEN 実行中の実行木の未完了の Session Node で、会話が始まる前の異常終了が続いている
WHEN 続いた回数が n 回になる、会話が始まる前の異常終了が起きる。n は 1 から 4 のどれかである
AND その後、実行木がアーカイブされず、利用者の操作でその Node に新しい attempt ができることもなく、起動し直しを待っているあいだにサーバが止まることもない
THEN サーバは、n が 1 なら 1 秒、2 なら 2 秒、3 なら 4 秒、4 なら 8 秒が過ぎるまで、その Node を起動し直さない
AND その待機が過ぎた後で、サーバがその Node を起動し直し、その Node に新しい attempt ができる

## B-009: 4 回起動し直した後の異常終了

GIVEN 実行中の実行木の未完了の Session Node が、会話が始まる前の異常終了で、サーバに 4 回続けて起動し直されている
AND 4 回目に起動し直した attempt の Session に、会話 ID が紐付いていない
WHEN その Session のプロセスが、終了コード 1 で終わる
THEN サーバは、その Node を起動し直さず、利用者が操作しないかぎり、その Node に新しい attempt はできない
AND その Node は、未完了のまま、プロセスが居ない状態で残る

## B-010: 4 回を使い切った Node の Terminal を開く

GIVEN 実行中の実行木の未完了の Session Node が、サーバに 4 回続けて起動し直された後、会話が始まる前の異常終了で止まっている
AND 最後の attempt の Session が使う worktree が残っている
WHEN 利用者が、最後の attempt の Session の Terminal を開く
THEN その Node に新しい attempt ができ、その Session に Node の最初の指示が届く

## B-011: 利用者の操作でできた attempt の異常終了

GIVEN 実行中の実行木の未完了の Session Node が、サーバに 4 回続けて起動し直された後、会話が始まる前の異常終了で止まっている
AND 利用者が Terminal を開いて、その Node に新しい attempt ができ、その Session に会話 ID が紐付いていない
WHEN その Session のプロセスが、終了コード 1 で終わる
AND その後、実行木がアーカイブされず、利用者の操作でその Node に新しい attempt ができることもなく、起動し直しを待っているあいだにサーバが止まることもない
THEN サーバは、1 秒が過ぎるまで、その Node を起動し直さない
AND 1 秒が過ぎた後で、利用者が操作しなくても、サーバがその Node を起動し直し、その Node に新しい attempt ができる

## B-012: 4 回を使い切った Node の、worktree が失われた Session の Terminal を開く

GIVEN 実行中の実行木の未完了の Session Node が、サーバに 4 回続けて起動し直された後、会話が始まる前の異常終了で止まっている
AND 最後の attempt の Session が、親や実行木の worktree を使い、その worktree が失われている
WHEN 利用者が、最後の attempt の Session の Terminal を開く
THEN その Node に新しい attempt はできない
AND Session のタブが、Session を開けなかったことと、その理由を表示する

## B-013: 起動し直しを待っているあいだのサーバの停止

GIVEN 実行中の実行木の未完了の Session Node で、会話が始まる前の異常終了が起き、サーバが起動し直しを待っている
WHEN 待機が終わる前にサーバが止まり、その後でサーバが起動する
THEN 利用者が操作しないかぎり、その Node に新しい attempt はできない
AND その Node は、未完了のまま、プロセスが居ない状態で残る

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-008 |
| R-003 | B-003, B-004 |
| R-004 | B-005 |
| R-005 | B-006, B-007 |
| R-006 | B-009, B-010, B-011, B-012 |
| R-007 | B-013 |
