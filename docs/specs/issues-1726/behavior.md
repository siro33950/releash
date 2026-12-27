## B-001: 承認の画面を出している間は黄

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が承認の画面を出し、会話の状態として `blocked` を知らせる
THEN 行は黄になる

## B-002: 待っている間に hook の通知が届いても黄のまま

GIVEN Codex が会話の状態として `blocked` を知らせていて、行は黄である
WHEN Codex の `PostToolUse` hook の通知が届く
THEN 行は黄のままである

## B-003: 起動時の確認画面を出している間は黄

GIVEN 単独の Codex の Session があり、会話の状態は `idle` で、行は緑である
WHEN Codex が確認画面の状態として `blocked` を知らせる
THEN 行は黄になる

## B-004: 承認に答えると、tool の実行の終わりを待たずに青

GIVEN Node が完了しておらず、提出していない Codex の Session があり、Codex が会話の状態として `blocked` を知らせていて、`blocked` の状態はほかに無く、行は黄である
WHEN 利用者が承認の画面に答え、承認した tool の `PostToolUse` hook の通知が届く前に、Codex が会話の状態として `working` を知らせる
THEN 行は青になる

## B-005: 確認画面が閉じると会話の状態の色に戻る

GIVEN 単独の Codex の Session があり、会話の状態は `idle` で、Codex が確認画面の状態として `blocked` を知らせていて、行は黄である
WHEN Codex が確認画面の状態を取り消す
THEN 行は緑になる

## B-006: 応答が始まると青

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `idle` で、行は黄である
WHEN Codex が会話の状態として `working` を知らせる
THEN 行は青になる

## B-007: 自動の審査の間は青のまま

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex の `PermissionRequest` hook の通知が届き、Codex は `blocked` を知らせない
THEN 行は青のままである

## B-008: エラーで応答を終えると指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態として `error` を知らせる
THEN 行は黄になる

## B-009: 応答を中断すると指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN 利用者が応答を中断し、Codex が会話の状態として `idle` を知らせる
THEN 行は黄になる

## B-010: 単独の Session が応答を終えると緑

GIVEN 単独の Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態として `done` を知らせる
THEN 行は緑になる

## B-011: 指示待ちの間に hook の通知が届いても変わらない

GIVEN Node が完了しておらず、提出していない Codex の Session があり、Codex が会話の状態として `idle` を知らせていて、行は黄である
WHEN Codex の `PostToolUse` hook の通知が届く
THEN 行は黄のままである

## B-012: Swift.app がつないでいない間に知らせた状態が行の色に出る

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、Swift.app はサーバにつないでいない
WHEN Codex が会話の状態として `error` を知らせ、その後で Swift.app がサーバにつなぎ、利用者はその Session のタブを開かない
THEN Swift.app の Node 面で、その Session の行は黄である

## B-013: 提出済みの Codex の Session がエラーで応答を終えると黄

GIVEN 提出済みの Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態として `error` を知らせる
THEN 行は黄になる
AND Node は完了していない

## B-014: 提出済みの Claude の Session が応答に失敗すると黄

GIVEN 提出済みの Claude の Session があり、活動は作業中で、行は青である
WHEN Claude の `StopFailure` hook の通知が届く
THEN 行は黄になる
AND Node は完了していない

## B-015: Claude が許可を求めると黄

GIVEN Node が完了しておらず、提出していない Claude の Session があり、活動は作業中で、行は青である
WHEN Claude の `PermissionRequest` hook の通知が届く
THEN 行は黄になる

## B-016: `blocked` の状態が残っている間は黄のまま

GIVEN Codex の Session があり、Codex が会話の状態と確認画面の状態の両方として `blocked` を知らせていて、行は黄である
WHEN Codex が会話の状態として `working` を知らせる
THEN 行は黄のままである

## B-017: 会話の状態が無いときに確認画面が閉じると指示待ちの色

GIVEN 単独の Codex の Session があり、Codex は会話の状態を知らせておらず、確認画面の状態として `blocked` を知らせていて、行は黄である
WHEN Codex が確認画面の状態を取り消す
THEN 行は緑になる

## B-018: 会話の状態を取り消すと指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態を取り消す
THEN 行は黄になる

## B-019: Stop が届くと指示待ちの色

GIVEN Node が完了しておらず、提出していない Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が `done` を知らせる前に、Stop が届く
THEN 行は黄になる

## B-020: 状態を知らせた直後にプロセスが終わっても行の色に出る

GIVEN 単独の Codex の Session があり、会話の状態は `working` で、行は青である
WHEN Codex が会話の状態として `done` を知らせ、その直後に Codex のプロセスが正常に終わる
THEN 行は緑になる

## 要件IDとBehavior IDの対応表

| Requirement ID | Behavior ID |
| --- | --- |
| R-001 | B-001、B-002、B-003、B-016 |
| R-002 | B-004、B-005、B-017 |
| R-003 | B-006 |
| R-004 | B-007 |
| R-005 | B-008、B-009、B-010、B-011、B-018、B-020 |
| R-006 | B-012 |
| R-007 | B-013、B-014 |
| R-008 | B-015 |
| R-009 | B-019 |
