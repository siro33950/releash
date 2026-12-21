## B-001: プロセスが止まった claude の `singleton` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の provider は claude である
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN 辺が P を指して、P が再び呼ばれ、P のプロセスが、1 回目の呼び出しの会話を保ったまま起動する
THEN 利用者が操作しなくても、続きの指示が P の会話に入力される
AND provider が、続きの指示への応答を始める
AND P の入力欄に、続きの指示は下書きとして残らない

## B-002: プロセスが止まった codex の `singleton` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の provider は codex である
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN 辺が P を指して、P が再び呼ばれ、P のプロセスが、1 回目の呼び出しの会話を保ったまま起動する
THEN 利用者が操作しなくても、続きの指示が P の会話に入力される
AND provider が、続きの指示への応答を始める
AND P の入力欄に、続きの指示は下書きとして残らない

## B-003: 完了した直後に再び呼ばれる `singleton` の Session

GIVEN Sequence の辺で、`lifetime: singleton` の Session P から P 自身に戻る workflow 定義がある
AND P の 1 回目の呼び出しが実行中である
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN P が提出して応答を終え、P の Node が完了して P のプロセスが止まり、続けて辺が P を指して、P が再び呼ばれ、P のプロセスが、1 回目の呼び出しの会話を保ったまま起動する
THEN 利用者が操作しなくても、続きの指示が P の会話に入力される
AND provider が、続きの指示への応答を始める
AND P の入力欄に、続きの指示は下書きとして残らない

## B-004: 続きの指示は 1 回だけ入力される

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN 辺が P を指して、P が再び呼ばれ、P のプロセスが、1 回目の呼び出しの会話を保ったまま起動する
THEN 今回の呼び出しの続きの指示が、P の会話に 1 回だけ入力される

## B-005: 続きの指示の中身と会話

GIVEN Sequence の辺で、`lifetime: singleton` の Session P に戻る workflow 定義がある
AND P の定義は `facets` を持ち、P の呼び出しには入力の値が渡る
AND P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN 辺が P を指して、P が再び呼ばれ、P のプロセスが、1 回目の呼び出しの会話を保ったまま起動する
THEN 今回の入力の値と、今回の呼び出しへの提出の手順が、1 回目の呼び出しと同じ会話に、1 回目のやり取りに続けて入力される
AND facet の指示は、2 回目には入力されない

## B-006: プロセスが居る `singleton` の Session が再び呼ばれる

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
AND 利用者が、P の行の Terminal を開いて、P のプロセスを、1 回目の呼び出しの会話を保ったまま起こしている
AND P の画面は、入力を待っている
WHEN 辺が P を指して、P が再び呼ばれる
THEN 利用者が操作しなくても、続きの指示が、居るプロセスの会話に入力される
AND provider が、続きの指示への応答を始める
AND P の入力欄に、続きの指示は下書きとして残らない
AND P のプロセスは 1 つのままである

## B-007: Session の最初の呼び出し

GIVEN `lifetime: singleton` の Session P を持つ workflow 定義がある
AND P の定義は `facets` を持ち、P の呼び出しには入力の値が渡る
WHEN P が初めて呼ばれる
THEN P は新しい会話で始まる
AND 利用者が操作しなくても、facet の指示、入力の値、提出の手順が、その会話に入力される

## B-008: `transient` の Session に辺で戻る

GIVEN Sequence の辺で、`lifetime: transient` の Session P に戻る workflow 定義がある
AND P の定義は `facets` を持ち、P の呼び出しには入力の値が渡る
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目のやり取りを含まない新しい会話で始まる
AND 利用者が操作しなくても、facet の指示、入力の値、提出の手順が、その会話に入力される

## B-009: `lifetime` を書かない Session に辺で戻る

GIVEN Sequence の辺で、`lifetime` を書かない Session P に戻る workflow 定義がある
AND P の定義は `facets` を持ち、P の呼び出しには入力の値が渡る
AND P の 1 回目の呼び出しが完了している
WHEN 辺が P を指して、P が再び呼ばれる
THEN P は、1 回目のやり取りを含まない新しい会話で始まる
AND 利用者が操作しなくても、facet の指示、入力の値、提出の手順が、その会話に入力される

## B-010: 利用者がプロセスを起こした直後に再び呼ばれる `singleton` の Session

GIVEN `lifetime: singleton` の Session P の 1 回目の呼び出しが完了していて、P のプロセスが止まっている
AND P の provider の会話が記録されていて、P の作業場所がある
WHEN 利用者が、P の行の Terminal を開いて、P のプロセスを、1 回目の呼び出しの会話を保ったまま起こし、P の画面が入力を待つ前に、辺が P を指して、P が再び呼ばれる
THEN 利用者が操作しなくても、続きの指示が、居るプロセスの会話に入力される
AND provider が、続きの指示への応答を始める
AND P の入力欄に、続きの指示は下書きとして残らない
AND P のプロセスは 1 つのままである

## B-011: 利用者がプロセスを起こした直後に送る Thread

GIVEN Session P のプロセスが止まっていて、P の provider の会話が記録されている
WHEN 利用者が、P の行の Terminal を開いて、P のプロセスを起こし、P の画面が入力を待つ前に、Thread を P に送る
THEN 送信は成功する
AND 利用者がそれ以上操作しなくても、送った Thread のプロンプトが、P の会話に 1 回だけ入力される
AND P の入力欄に、送った Thread のプロンプトは下書きとして残らない

## 要件IDとBehavior IDの対応表
| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001, B-002, B-003, B-006, B-010 |
| R-002 | B-004 |
| R-003 | B-005 |
| R-005 | B-007, B-008, B-009 |
| R-006 | B-011 |
