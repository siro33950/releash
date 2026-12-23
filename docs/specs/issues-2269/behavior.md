## B-001: パスなしの開始通知だけが届いた Codex の Session

GIVEN provider が Codex の Session があり、その Session に会話 ID が紐付いていない
WHEN その Session に、パスなしの開始通知が届く
THEN その通知の会話 ID は Session に紐付かない
AND Session に会話 ID が紐付いていない状態が続く

## B-002: パスなしの開始通知の後に届く本来の会話の開始通知

GIVEN provider が Codex の Session があり、その Session に会話 ID が紐付いていない
AND その Session に、本来の会話とは別の会話 ID を持つ、パスなしの開始通知が届いている
WHEN その Session に、会話ファイルのパスを持つ、本来の会話の開始通知が届く
THEN Session に本来の会話の会話 ID が紐付く

## B-003: パスなしの開始通知が先に届いた Session の Node の完了

GIVEN provider が Codex の Session に、本来の会話とは別の会話 ID を持つ、パスなしの開始通知が届いている
AND その後で、その Session に、会話ファイルのパスを持つ、本来の会話の開始通知が届いている
AND その Session の Node は、承認を要求しない
WHEN agent が提出して、本来の会話の応答を終える
THEN その Session の Node が完了する

## B-004: パスなしの開始通知が先に届いた Session の Terminal を開く

GIVEN provider が Codex の Session に、本来の会話とは別の会話 ID を持つ、パスなしの開始通知が届いている
AND その後で、その Session に、会話ファイルのパスを持つ、本来の会話の開始通知が届いている
AND その Session のプロセスが止まっている
WHEN 利用者が、その Session の Terminal を開き、Releash が同じ会話でプロセスを起こす
THEN 起きたプロセスの会話は、本来の会話である

## B-005: 本来の会話が紐付いた後に届くパスなしの開始通知

GIVEN provider が Codex の Session に、本来の会話の会話 ID が紐付いている
WHEN その Session に、本来の会話とは別の会話 ID を持つ、パスなしの開始通知が届く
THEN Session に紐付いた会話 ID は、本来の会話の会話 ID のままである

## B-006: パスなしの開始通知が後から届いた Session の Node の完了

GIVEN provider が Codex の Session に、本来の会話の会話 ID が紐付いている
AND その後で、その Session に、本来の会話とは別の会話 ID を持つ、パスなしの開始通知が届いている
AND その Session の Node は、承認を要求しない
WHEN agent が提出して、本来の会話の応答を終える
THEN その Session の Node が完了する

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002 |
| R-003 | B-003 |
| R-004 | B-004 |
| R-005 | B-005 |
| R-006 | B-006 |
