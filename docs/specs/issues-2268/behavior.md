## B-001: パスなしで紐付いた Session の再開後の開始の通知

GIVEN Session S が、会話ファイルのパスを持たない開始の通知で、会話 C に紐付いている
AND S のプロセスは止まっている
WHEN S が再開され、C の会話 ID と会話ファイルのパスを持つ開始の通知が Releash に届く
THEN Releash は、その通知を受け付けた結果を返す

## B-002: パスなしで紐付いた Session の再開後の応答終了の通知

GIVEN Session S が、会話ファイルのパスを持たない開始の通知で、会話 C に紐付いている
AND S が再開され、Releash が、C の会話 ID と会話ファイルのパス P を持つ開始の通知を受け付けている
WHEN C の会話 ID と P を持つ応答終了の通知が Releash に届く
THEN Releash は、その通知を受け付けた結果を返す

## B-003: 提出済みの Session Node が再開後に完了する

GIVEN 実行中の実行木に Session Node N があり、N の Session S が、会話ファイルのパスを持たない開始の通知で、会話 C に紐付いている
AND N の定義は、完了に承認を要求しない（`completion` に `require: approval` を書いていない）
AND S は N の今回の呼び出しに提出済みで、N は完了していない
AND 開発者が S の Terminal を開いて S が再開され、Releash が、C の会話 ID と会話ファイルのパス P を持つ開始の通知を受け付けている
WHEN S が応答を終え、Releash が、C の会話 ID と P を持つ応答終了の通知を受け付ける
THEN 開発者がほかに操作しなくても、N が完了する
AND 実行木は、N の次へ進む

## B-004: 再開後の応答終了の通知が会話ファイルのパスを持たない

GIVEN Session S が、会話ファイルのパスを持たない開始の通知で、会話 C に紐付いている
AND S が再開され、Releash が、C の会話 ID と会話ファイルのパスを持つ開始の通知を受け付けている
WHEN C の会話 ID を持ち、会話ファイルのパスを持たない応答終了の通知が Releash に届く
THEN Releash は、その通知を受け付けた結果を返す

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001 |
| R-002 | B-002, B-004 |
| R-003 | B-003 |
