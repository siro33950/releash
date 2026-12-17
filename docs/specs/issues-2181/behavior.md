## B-001: `singleton` の Session のプロセスは Node の完了で止まる

GIVEN `lifetime: singleton` の Session P が動いている
AND P の後に実行される Node が残っている
WHEN P が提出して応答を終え、P の Node が完了する
THEN P のプロセスが止まる

## B-002: 実行木のアーカイブで `singleton` の Session のプロセスが止まる

GIVEN `lifetime: singleton` の Session P の呼び出しが実行中で、P のプロセスが居る
WHEN 利用者が、その実行木をアーカイブする
THEN P のプロセスが止まる

## B-003: 利用者が起こした `singleton` の Session のプロセスは実行木の完了で止まらない

GIVEN `lifetime: singleton` の Session P の Node が完了していて、P のプロセスが止まっている
AND 利用者が、P の行の Terminal を開いて、P のプロセスを起こしている
WHEN 実行木が完了する
THEN P のプロセスは止まらない

## B-004: プロセスが止まった `singleton` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
WHEN 辺が P を指して、P が再び呼ばれる
THEN 利用者が操作しなくても、P のプロセスが起動する
AND P の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る
AND facet の指示は、2 回目には届かない

## B-005: 親の Sequence が再び実行されたときの、プロセスが止まった `singleton` の Session

GIVEN Sequence の辺で、Sequence S に戻る workflow 定義がある
AND S の children に、`lifetime: singleton` の Session P がある
AND S の 1 回目の実行が完了していて、P のプロセスが止まっている
WHEN 辺が S を指して S が再び実行され、P が呼ばれる
THEN 利用者が操作しなくても、P の Terminal には、S の 1 回目の実行でのやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る

## B-006: 完了した直後に再び呼ばれる `singleton` の Session

GIVEN Sequence の辺で、`lifetime: singleton` の Session P から P 自身に戻る workflow 定義がある
AND P の 1 回目の呼び出しが実行中である
WHEN P が提出して応答を終え、P の Node が完了し、辺が P を指して、P が再び呼ばれる
THEN P の Terminal には、1 回目のやり取りに続けて、今回の入力の値と、今回の呼び出しへの提出の手順が出る
AND P のプロセスは 1 つである

## B-007: プロセスが止まった `isolated` の `singleton` の Session の作業場所

GIVEN Sequence の辺で、`lifetime: singleton` と `worktree: isolated` を持つ Session P に戻る workflow 定義がある
AND P が、1 回目の呼び出しで、自分の worktree にファイルを作っている
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目の呼び出しと同じ worktree で動く
AND P は、1 回目に作ったファイルを読める

## B-008: プロセスが止まった `singleton` の Session が再び呼ばれたときの model と権限

GIVEN `lifetime: singleton`、`model: M`、`permission: bypass` を持つ Session P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
WHEN 辺が P を指して、P が再び呼ばれる
THEN P の provider は、model M で動く
AND P の provider は、確認を求めずにツールを使う

## B-009: 利用者が起こしたプロセスが居る `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND 利用者が、P の行の Terminal を開いて、P のプロセスを起こしている
WHEN 辺が P を指して、P が再び呼ばれる
THEN 今回の入力の値と、今回の呼び出しへの提出の手順は、居るプロセスに届く
AND P のプロセスは 1 つのままである

## B-010: `lifetime` を書かない Session のプロセスの停止

GIVEN `lifetime` を書かない Session P が動いている
WHEN P が提出し、P の Node が完了する
THEN P のプロセスが止まる

## B-011: `transient` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: transient` の Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目のやり取りを含まない新しい会話で始まる
AND その会話に、facet の指示、入力の値、提出の手順が届く

## 要件IDとBehavior IDの対応表
| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-003 |
| R-003 | B-004, B-005, B-006 |
| R-004 | B-007, B-008, B-009 |
| R-005 | B-010, B-011 |
