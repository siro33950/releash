## B-001: 完了していない workflow がある worktree での workflow の開始

GIVEN worktree X に、完了していない workflow の実行木 T がある
WHEN 利用者が、X で別の workflow を開始する
THEN workflow が開始される
AND X の Node の表と、Workspace の一覧の X の行の下に、T の行と、開始した実行木 U の行が並ぶ

## B-002: 同じ worktree の複数の workflow の進行

GIVEN worktree X に、完了していない workflow の実行木 T と U がある
AND T と U のそれぞれで、Session の Node が実行中である
WHEN T の Session が提出し、その後に U の Session が提出する
THEN T は、T の定義が定める次の Node へ進む
AND U は、U の定義が定める次の Node へ進む

## B-003: 完了していない実行木のアーカイブ

GIVEN worktree X に、Session の Node が実行中で、その Session のプロセスが居る実行木 T がある
WHEN 利用者が、T のアーカイブを選び、確認で進める
THEN その Session のプロセスが止まる
AND T の行が、X の Node の表と、Workspace の一覧の X の行の下から消える
AND X の Archive 済みの一覧（History）に、T の行が出る

## B-004: プロセスが居る実行木のアーカイブの確認

GIVEN Session の Node が実行中で、その Session のプロセスが居る実行木 T が、一覧に出ている
WHEN 利用者が、T のアーカイブを選ぶ
THEN 画面は、プロセスを止めてアーカイブしてよいかを確認する
AND 確認の文とボタンに、Abort の語が無い

## B-005: 完了した実行木のアーカイブ

GIVEN 完了した実行木 T が、一覧に出ている
WHEN 利用者が、T のアーカイブを選ぶ
THEN 画面は確認を出さない

## B-006: アーカイブされた実行木への提出

GIVEN 利用者が、Session の Node N が実行中の実行木 T をアーカイブしている
WHEN N への提出が届く
THEN T の次の Node は始まらない

## B-007: 完了していない実行木の復元

GIVEN 利用者が、Session の Node N が実行中の実行木 T をアーカイブしている
AND T が、worktree X の Archive 済みの一覧（History）に出ている
WHEN 利用者が、T を復元する
THEN T の行が、X の Node の表と、Workspace の一覧の X の行の下に戻る
AND `releash workflow status` は、T の状態を実行中と出す
AND N の Session は、プロセスが居ない状態で出る

## B-008: 復元した実行木の続き

GIVEN 利用者が、Session の Node N が実行中のときにアーカイブした実行木 T を復元している
AND N の Session のプロセスが居ない
WHEN 利用者が、N の Session を Resume し、その Session が提出する
THEN T は、定義が定める次の Node へ進む

## B-009: 完了した実行木のアーカイブと復元

GIVEN 完了した実行木 T がある
WHEN 利用者が、T をアーカイブし、Archive 済みの一覧（History）から T を復元する
THEN T の行が、一覧に戻る
AND `releash workflow status` は、T の状態を完了と出す

## B-010: 画面の Abort の操作

GIVEN 実行中の実行木 T が、一覧に出ている
WHEN 利用者が、T の Node の詳細を開き、T の行のメニューを開く
THEN Node の詳細にも、行のメニューにも、Abort の操作が無い

## B-011: proto の Abort の操作

GIVEN 今の版の proto がある
WHEN クライアントの開発者が、proto が定める呼び出しを調べる
THEN 実行木を Abort する呼び出しが無い

## B-012: 実行木の状態の表示

GIVEN 利用者が途中でアーカイブして復元した、完了していない実行木 T と、完了した実行木 U がある
WHEN 利用者が、`releash workflow status` で T と U を表示する
THEN `releash workflow status` は、T の状態を実行中と出す
AND `releash workflow status` は、U の状態を完了と出す

## B-013: Archive 済みの一覧の workflow の行の表示

GIVEN 利用者が、workflow の実行木のうち、完了した T と、完了していない U をアーカイブしている
WHEN 利用者が、Archive 済みの一覧（History）を表示する
THEN T の行は、完了していると出る
AND U の行は、完了していないと出る
AND どちらの行にも、「中止」は出ない

## B-014: Node の状態の表示

GIVEN 実行木 T に、実行中の Node、承認待ちの Node、完了した Node がある
WHEN 利用者が、`releash workflow status --json` で T を表示する
THEN 3 つの Node の状態は、順に `running`、`waiting_approval`、`completed` と出る

## B-015: 新しい attempt に置き換えられた古い実行

GIVEN 実行木 T の Session の Node N に、実行 A がある
WHEN 利用者の Resume によって、N の実行が、新しい attempt の実行 B に置き換えられる
THEN A のプロセスは居ない
AND A は、B の行の過去の attempt として出る
AND A の行に、置き換えられたことを理由とする失敗の印は出ない
AND A は、介入待ちに数えられない

## B-016: 古い実行への提出

GIVEN 実行木 T の Node N の実行 A が、新しい attempt の実行 B に置き換えられている
WHEN A への提出が届く
THEN サーバは、その提出を受け付けない
AND T の次の Node は始まらない

## B-017: 完了した Node の Session のプロセス

GIVEN 実行木 T の Session の Node N が実行中で、その Session のプロセスが居る
WHEN N が完了する
THEN その Session のプロセスが止まる

## B-018: 完了していない実行木がある worktree の削除

GIVEN main でない worktree X に、Session の Node が実行中で、その Session のプロセスが居る実行木 T がある
WHEN 利用者が、Workspace の一覧で X を削除し、同じ場所に X を作り直して、X を選ぶ
THEN T の Session のプロセスは居ない
AND X の Node の表に、T の行は出ない

## B-019: worktree が削除された、完了していない実行木の GC

GIVEN worktree X に、Session の Node が実行中の実行木 T がある
AND X が、アプリの外で削除されている
AND X が削除された後に、アプリデータの GC が走り終えている
WHEN 利用者が、同じ場所に X を作り直し、Workspace の一覧で X を選ぶ
THEN X の Node の表に、T の行は出ない

## B-020: Abort の記録を持つ過去の実行木

GIVEN worktree X に、Abort の記録を持つ、アーカイブされていない過去の実行木 T がある
WHEN 利用者が、Workspace の一覧で X を選ぶ
THEN X の Node の表と、Workspace の一覧の X の行の下に、T の読み込めない実行の行が出る

## B-021: プロセスが居ない、完了していない実行木のアーカイブ

GIVEN 利用者が、Session の Node N が実行中のときにアーカイブした実行木 T を復元している
AND N の Session のプロセスが居ない
WHEN 利用者が、T のアーカイブを選ぶ
THEN 画面は確認を出さない
AND T の行が、一覧から消える

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002 |
| R-002 | B-003 |
| R-003 | B-002, B-006 |
| R-004 | B-007, B-008 |
| R-005 | B-009 |
| R-006 | B-010, B-011 |
| R-007 | B-004, B-005, B-021 |
| R-008 | B-012, B-013 |
| R-009 | B-014, B-015 |
| R-010 | B-015, B-016 |
| R-011 | B-003, B-015, B-017 |
| R-012 | B-018, B-019 |
| R-013 | B-020 |
